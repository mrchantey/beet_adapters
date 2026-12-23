//! The books of a [`XeroOrganization`], by
//! [invoices](https://developer.xero.com/documentation/api/accounting/invoices)
//! and [payments](https://developer.xero.com/documentation/api/accounting/payments).
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl XeroOrganization {
	/// How many a page holds, Xero's own default.
	pub(crate) const PAGE: &'static str = "100";

	/// The invoice as a draft, which nobody owes until it is approved.
	pub async fn draft_invoice(
		&self,
		invoice: NewInvoice,
		token: CallToken,
	) -> Result<Invoice> {
		invoice.check()?;
		self.enter_invoice(invoice, "DRAFT", token).await
	}

	/// Enter a draft in the books, owed from the moment this answers. One
	/// already there is left as it is.
	pub async fn approve_invoice(
		&self,
		invoice: InvoiceRef,
	) -> Result<Invoice> {
		let action = "approve invoice";
		let held = self.wire_invoice(action, &invoice).await?;
		match held.status() {
			InvoiceStatus::Unposted => {}
			InvoiceStatus::Voided => {
				return Err(Self::failure(
					action,
					ApiFailureKind::Conflict,
					"the draft was deleted",
				));
			}
			_ => return self.whole_invoice(held).await,
		}
		// its accounts are named before the write, after which no other call may
		// fail in its place
		let dated = held.date.day();
		let accounts = self
			.name_accounts(vec![held])
			.await?
			.into_iter()
			.flat_map(|held| held.line_items)
			.map(|line| line.account_id)
			.collect::<Vec<_>>();
		self.set_status(action, &invoice, "AUTHORISED", dated)
			.await?
			.with_accounts(accounts)
			.whole()
	}

	/// Read one of either status, an error where there is none.
	async fn wire_invoice(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
	) -> Result<WireInvoice> {
		self.find_wire_invoice(action, invoice)
			.await?
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no invoice `{invoice}`"),
				)
			})
	}

	async fn find_wire_invoice(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
	) -> Result<Option<WireInvoice>> {
		let request = Request::get(format!("Invoices/{}", invoice.id))
			.with_param("unitdp", "4");
		match self.api.send(action, request, Resend::Safe).await {
			Ok(response) => WireReply::<WireInvoice>::one(action, &response)?
				.xsome()
				.filter(|held| {
					held.kind == WireInvoice::kind(invoice.direction)
				})
				.xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The invoice `held` is, asking for its accounts where it names them by
	/// code alone.
	async fn whole_invoice(&self, held: WireInvoice) -> Result<Invoice> {
		self.name_accounts(vec![held])
			.await?
			.into_iter()
			.next()
			.ok_or_else(|| bevyhow!("one invoice was named"))?
			.whole()
	}

	/// Give each line naming its account by code alone the id of it, asking for
	/// the accounts only where one does.
	async fn name_accounts(
		&self,
		mut invoices: Vec<WireInvoice>,
	) -> Result<Vec<WireInvoice>> {
		let has_code = invoices
			.iter()
			.flat_map(|invoice| &invoice.line_items)
			.any(|line| line.bare_code().is_some());
		if !has_code {
			return invoices.xok();
		}
		let ids = self
			.wire_accounts()
			.await?
			.into_iter()
			.filter_map(|account| {
				Some((account.code?, SmolStr::from(account.account_id)))
			})
			.collect::<HashMap<_, _>>();
		for line in invoices
			.iter_mut()
			.flat_map(|invoice| &mut invoice.line_items)
		{
			if let Some(code) = line.bare_code() {
				line.account_id = ids.get(code).cloned();
			}
		}
		invoices.xok()
	}

	async fn wire_accounts(&self) -> Result<Vec<WireAccount>> {
		let request = Request::get("Accounts");
		let response = self
			.api
			.send("list accounts", request, Resend::Safe)
			.await?;
		WireReply::read(&response)?.records.xok()
	}

	/// Create an invoice as `status`.
	async fn enter_invoice(
		&self,
		invoice: NewInvoice,
		status: &str,
		token: CallToken,
	) -> Result<Invoice> {
		let action = "create invoice";
		let dated = invoice.dated;
		invoice.lines.iter().try_for_each(Self::check_line)?;
		let codes = self.account_codes(&invoice.lines).await?;
		let body = Self::write_invoice(&invoice, status, &codes)?;
		// `PUT` only ever creates, where `POST` overwrites one of its number
		let request = Request::put("Invoices").with_param("unitdp", "4");
		let answer = self.write(action, request, &body, &token).await;
		let response = self.explain_lock(answer, dated).await?;
		let created = WireReply::<WireInvoice>::one(action, &response);
		// the accounts are those just sent, so no other call may fail in place
		// of the write
		let accounts =
			invoice.lines.into_iter().map(|line| match line.booking {
				LineBooking::Account(id) => Some(id.as_str().into()),
				LineBooking::Item(_) => None,
			});
		self.explain_lock(created, dated)
			.await?
			.with_accounts(accounts)
			.whole()
	}

	/// Refuse a line finer than Xero keeps, which it would round.
	fn check_line(line: &NewInvoiceLine) -> Result {
		// a hundred millionths, the fourth place
		const FINEST: i128 = 100;
		for (what, amount) in [
			("price", line.unit_price.amount),
			("quantity", line.quantity),
		] {
			if amount.millionths() % FINEST != 0 {
				bevybail!(
					"the {what} {amount} of `{}` is finer than the four places \
					 Xero keeps, so nothing was sent",
					line.description
				);
			}
		}
		OK
	}

	/// The code of each account `lines` are booked to, since a line is written
	/// by its account's code and read back with its id.
	async fn account_codes(
		&self,
		lines: &[NewInvoiceLine],
	) -> Result<HashMap<LedgerAccountId, SmolStr>> {
		let ids = lines
			.iter()
			.filter_map(|line| match &line.booking {
				LineBooking::Account(id) => Some(id),
				LineBooking::Item(_) => None,
			})
			.collect::<Vec<_>>();
		if ids.is_empty() {
			return HashMap::default().xok();
		}
		let accounts = self.wire_accounts().await?;
		ids.into_iter()
			.map(|id| {
				let code = accounts
					.iter()
					.find(|account| account.account_id == id.as_str())
					.ok_or_else(|| {
						bevyhow!(
							"there is no account `{id}`, so nothing was sent"
						)
					})?
					.code
					.clone()
					.filter(|code| !code.is_empty())
					.ok_or_else(|| {
						bevyhow!(
							"the account `{id}` has no code, which Xero books a \
							 line by, so nothing was sent"
						)
					})?;
				(id.clone(), code).xok()
			})
			.collect()
	}

	fn write_invoice(
		invoice: &NewInvoice,
		status: &str,
		codes: &HashMap<LedgerAccountId, SmolStr>,
	) -> Result<serde_json::Value> {
		let currency = invoice
			.lines
			.first()
			.map(|line| line.unit_price.currency)
			.ok_or_else(|| bevyhow!("an invoice needs at least one line"))?;
		let mut body = json!({
			"Type": WireInvoice::kind(invoice.direction),
			"Contact": { "ContactID": invoice.contact.as_str() },
			"Date": invoice.dated.to_string(),
			"DueDate": invoice.due.to_string(),
			"LineAmountTypes": match invoice.price_tax {
				PriceTax::Excluded => "Exclusive",
				PriceTax::Included => "Inclusive",
				PriceTax::Untaxed => "NoTax",
			},
			"CurrencyCode": currency.as_str(),
			"Status": status,
			"LineItems": invoice
				.lines
				.iter()
				.map(|line| Self::write_line(line, codes))
				.collect::<Vec<_>>(),
		});
		if let Some(number) = &invoice.number {
			body["InvoiceNumber"] = json!(number);
		}
		json!({ "Invoices": [body] }).xok()
	}

	fn write_line(
		line: &NewInvoiceLine,
		codes: &HashMap<LedgerAccountId, SmolStr>,
	) -> serde_json::Value {
		let mut body = json!({
			"Description": line.description,
			"Quantity": line.quantity,
			"UnitAmount": line.unit_price.amount,
		});
		match &line.booking {
			LineBooking::Account(id) => {
				body["AccountCode"] = json!(codes.get(id));
			}
			LineBooking::Item(code) => body["ItemCode"] = json!(code.as_str()),
		}
		if let Some(code) = &line.tax_code {
			body["TaxType"] = json!(code.as_str());
		}
		body
	}

	/// Set the status of an invoice of the day `dated`.
	async fn set_status(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
		status: &str,
		dated: Date,
	) -> Result<WireInvoice> {
		let id = invoice.id.as_str();
		let body = json!({
			"Invoices": [{ "InvoiceID": id, "Status": status }]
		});
		let request =
			Request::post(format!("Invoices/{id}")).with_param("unitdp", "4");
		let answer =
			self.write(action, request, &body, &CallToken::mint()).await;
		let response = self.explain_lock(answer, dated).await?;
		let set = WireReply::one(action, &response);
		self.explain_lock(set, dated).await
	}

	/// A refusal as [`AccountingError::PeriodLocked`] where the books are
	/// closed on `day`, found by asking for their lock dates since the refusal
	/// says it in prose alone. Left as it is where they cannot be read.
	async fn explain_lock<T>(&self, answer: Result<T>, day: Date) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::Invalid) => err,
			answer => return answer,
		};
		match self.locked_until().await {
			Ok(Some(until)) if until >= day => {
				Err(AccountingError::PeriodLocked { until }.into())
			}
			_ => Err(err),
		}
	}

	/// The last day its books are closed on.
	async fn locked_until(&self) -> Result<Option<Date>> {
		let action = "get organization";
		let request = Request::get("Organisation");
		let response = self.api.send(action, request, Resend::Safe).await?;
		let held = WireReply::<WireOrganization>::one(action, &response)?;
		[held.period_lock_date, held.end_of_year_lock_date]
			.into_iter()
			.flatten()
			.map(WireTime::day)
			.max()
			.xok()
	}

	async fn find_wire_payment(
		&self,
		action: &'static str,
		payment: &LedgerPaymentRef,
	) -> Result<Option<WirePayment>> {
		let request = Request::get(format!("Payments/{}", payment.id));
		match self.api.send(action, request, Resend::Safe).await {
			Ok(response) => WireReply::<WirePayment>::one(action, &response)?
				.xsome()
				.filter(|held| {
					held.payment_type == WirePayment::kind(payment.direction)
				})
				.xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The payment, its invoice read for the currency where it names none.
	async fn whole_payment(
		&self,
		held: WirePayment,
		direction: InvoiceDirection,
	) -> Result<LedgerPayment> {
		let Some(paid) = held.invoice else {
			bevybail!("Xero answered the payment of no invoice");
		};
		let invoice = InvoiceRef {
			direction,
			id: InvoiceId::parse(&paid.invoice_id)?,
		};
		let currency = match &paid.currency_code {
			Some(currency) => Currency::parse(currency)?,
			None => self
				.wire_invoice("get invoice", &invoice)
				.await?
				.currency()?,
		};
		LedgerPayment {
			payment: LedgerPaymentRef {
				direction,
				id: LedgerPaymentId::parse(&held.payment_id)?,
			},
			paid: held.date.day(),
			applied: vec![AppliedPayment {
				invoice,
				amount: held.amount.to_money(currency)?,
			}],
		}
		.xok()
	}

	/// `request` for those modified at or after `since`. Asked from a second
	/// before, since Xero says after and keeps whole seconds, so what it
	/// answers is held to `since` again.
	pub(crate) fn modified_since(
		request: Request,
		since: Option<Timestamp>,
	) -> Request {
		match since {
			Some(since) => request.with_header_raw(
				"if-modified-since",
				&(since - Duration::from_secs(1)).format_iso8601_secs(),
			),
			None => request,
		}
	}

	/// The page of a listing that `page` names.
	pub(crate) fn listing(path: &str, page: Option<&PageCursor>) -> Request {
		Request::get(path)
			.with_param("page", page.map_or("1", PageCursor::as_str))
			.with_param("pageSize", Self::PAGE)
	}
}

impl AccountingProvider for XeroOrganization {
	fn lacks(&self, ability: AccountingAbility) -> Option<&'static str> {
		match ability {
			AccountingAbility::Delete => Some(
				"Xero deletes a draft alone, and one in the books is voided",
			),
			_ => None,
		}
	}

	fn invoices(
		&self,
		filter: InvoiceFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let kind = WireInvoice::kind(filter.direction);
			let mut request = Self::listing("Invoices", page.as_ref())
				.with_param("unitdp", "4")
				.with_param("where", &format!("Type==\"{kind}\""));
			if let Some(contact) = &filter.contact {
				request = request.with_param("ContactIDs", contact.as_str());
			}
			if filter.open_only {
				request = request.with_param("Statuses", "AUTHORISED");
			}
			let request = Self::modified_since(request, filter.since);
			let response = this
				.api
				.send("list invoices", request, Resend::Safe)
				.await?;
			let mut reply = WireReply::<WireInvoice>::read(&response)?;
			reply.records = this.name_accounts(reply.records).await?;
			reply.paged(|held| {
				held.read()?
					.filter(|invoice| {
						filter
							.since
							.is_none_or(|since| invoice.updated >= since)
					})
					.xok()
			})
		})
	}

	fn invoice(&self, invoice: InvoiceRef) -> Reply<Option<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find_wire_invoice("get invoice", &invoice).await? {
				Some(held) => this.whole_invoice(held).await?.xsome().xok(),
				None => None.xok(),
			}
		})
	}

	/// A bill's number is its supplier's own, so several may share one.
	fn find_invoice(
		&self,
		direction: InvoiceDirection,
		number: SmolStr,
	) -> Reply<Vec<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let kind = WireInvoice::kind(direction);
			// the exact filter is a list by comma, so a number holding one is
			// searched for
			let by = match number.contains(',') {
				true => "searchTerm",
				false => "InvoiceNumbers",
			};
			let mut found = Vec::new();
			let mut page = None;
			loop {
				let request = Self::listing("Invoices", page.as_ref())
					.with_param("unitdp", "4")
					.with_param("where", &format!("Type==\"{kind}\""))
					.with_param(by, number.as_str());
				let response = this
					.api
					.send("find invoice", request, Resend::Safe)
					.await?;
				let mut reply = WireReply::<WireInvoice>::read(&response)?;
				reply.records = this.name_accounts(reply.records).await?;
				let answer = reply.paged(WireInvoice::read)?;
				found.extend(answer.items.into_iter().filter(|invoice| {
					invoice.number.as_ref() == Some(&number)
				}));
				match answer.next {
					Some(next) => page = Some(next),
					None => return found.xok(),
				}
			}
		})
	}

	fn create_invoice(
		&self,
		invoice: NewInvoice,
		token: CallToken,
	) -> Reply<Invoice> {
		let this = self.clone();
		Box::pin(async move {
			this.enter_invoice(invoice, "AUTHORISED", token).await
		})
	}

	fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes> {
		let api = self.api.clone();
		Box::pin(async move {
			let action = "print invoice";
			let request = Request::get(format!("Invoices/{}/pdf", invoice.id))
				.with_accept(MediaType::Pdf);
			let response = api.send(action, request, Resend::Safe).await?;
			if !response.body.starts_with(b"%PDF") {
				return Err(Self::failure(
					action,
					ApiFailureKind::Invalid,
					"the reply is no pdf",
				));
			}
			MediaBytes::new(MediaType::Pdf, response.body.clone()).xok()
		})
	}

	fn payments(
		&self,
		filter: LedgerPaymentFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<LedgerPayment>> {
		let this = self.clone();
		Box::pin(async move {
			let kind = WirePayment::kind(filter.direction);
			let request = Self::listing("Payments", page.as_ref()).with_param(
				"where",
				&format!("PaymentType==\"{kind}\" AND Status==\"AUTHORISED\""),
			);
			let request = Self::modified_since(request, filter.since);
			let response = this
				.api
				.send("list payments", request, Resend::Safe)
				.await?;
			let held = WireReply::<WirePayment>::read(&response)?.paged(
				|payment| {
					filter
						.since
						.is_none_or(|since| payment.updated.0 >= since)
						.then_some(payment)
						.xok()
				},
			)?;
			let mut items = Vec::with_capacity(held.items.len());
			for payment in held.items {
				items
					.push(this.whole_payment(payment, filter.direction).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	fn payment(
		&self,
		payment: LedgerPaymentRef,
	) -> Reply<Option<LedgerPayment>> {
		let this = self.clone();
		Box::pin(async move {
			match this
				.find_wire_payment("get payment", &payment)
				.await?
				.filter(|held| !held.is_removed())
			{
				Some(held) => this
					.whole_payment(held, payment.direction)
					.await?
					.xsome()
					.xok(),
				None => None.xok(),
			}
		})
	}

	fn record_payment(
		&self,
		payment: NewLedgerPayment,
		token: CallToken,
	) -> Reply<LedgerPayment> {
		let this = self.clone();
		Box::pin(async move {
			let action = "record payment";
			// 1. an amount is sent with no currency, so it must be the invoice's
			let currency = this
				.wire_invoice(action, &payment.invoice)
				.await?
				.currency()?;
			if payment.amount.currency() != currency {
				bevybail!(
					"the invoice `{}` is in {currency}, so {} cannot pay it",
					payment.invoice,
					payment.amount
				);
			}
			// 2. the record of it
			let body = json!({
				"Payments": [{
					"Invoice": { "InvoiceID": payment.invoice.id.as_str() },
					"Account": { "AccountID": payment.account.as_str() },
					"Date": payment.paid.to_string(),
					"Amount": Decimal::from(payment.amount),
				}]
			});
			let request = Request::put("Payments");
			let answer = this.write(action, request, &body, &token).await;
			let response = this.explain_lock(answer, payment.paid).await?;
			let held = WireReply::<WirePayment>::one(action, &response);
			let mut held = this.explain_lock(held, payment.paid).await?;
			// known already, so nothing else is asked
			held.invoice = Some(WirePaidInvoice {
				invoice_id: payment.invoice.id.as_str().into(),
				currency_code: Some(currency.as_str().into()),
			});
			this.whole_payment(held, payment.invoice.direction).await
		})
	}

	fn remove_payment(&self, payment: LedgerPaymentRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "remove payment";
			let held = this
				.find_wire_payment(action, &payment)
				.await?
				.ok_or_else(|| {
					Self::failure(
						action,
						ApiFailureKind::NotFound,
						format!("there is no payment `{payment}`"),
					)
				})?;
			if held.is_removed() {
				return OK;
			}
			let request = Request::post(format!("Payments/{}", payment.id));
			// flat, unlike every other write
			let body = json!({ "Status": "DELETED" });
			let answer =
				this.write(action, request, &body, &CallToken::mint()).await;
			let paid = held.date.day();
			let response = this.explain_lock(answer, paid).await?;
			WireReply::<WirePayment>::one(action, &response)?;
			OK
		})
	}

	/// Xero counts a contact as a customer or a supplier once it has an invoice
	/// of that direction. A name matches in either case.
	fn contacts(
		&self,
		role: LedgerRole,
		name: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let api = self.api.clone();
		Box::pin(async move {
			let is_role = match role {
				LedgerRole::Customer => "IsCustomer==true",
				LedgerRole::Supplier => "IsSupplier==true",
			};
			let mut request = Self::listing("Contacts", page.as_ref())
				.with_param("where", is_role);
			// searched for rather than quoted in `where`, and searching more
			// than the name
			if let Some(name) = &name {
				request = request.with_param("searchTerm", name.as_str());
			}
			let response =
				api.send("list contacts", request, Resend::Safe).await?;
			let name = name.unwrap_or_default().to_lowercase();
			WireReply::<WireContact>::read(&response)?.paged(|contact| {
				contact
					.name
					.to_lowercase()
					.contains(&name)
					.then(|| contact.read())
					.transpose()
			})
		})
	}

	fn accounts(&self) -> Reply<Vec<LedgerAccount>> {
		let this = self.clone();
		Box::pin(async move {
			this.wire_accounts()
				.await?
				.into_iter()
				.map(WireAccount::read)
				.collect::<Result<Vec<_>>>()
		})
	}

	fn tax_codes(&self) -> Reply<Vec<TaxCode>> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Request::get("TaxRates");
			let response =
				api.send("list tax rates", request, Resend::Safe).await?;
			WireReply::<WireTaxRate>::read(&response)?
				.records
				.into_iter()
				.filter(|rate| {
					rate.status
						.as_deref()
						.is_none_or(|status| status == "ACTIVE")
				})
				.map(|rate| {
					TaxCode {
						id: TaxCodeId::parse(&rate.tax_type)?,
						name: rate.name,
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()
		})
	}

	/// Every one at once, Xero paging none.
	fn items(&self, _page: Option<PageCursor>) -> Reply<Paged<LedgerItem>> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Request::get("Items");
			let response =
				api.send("list items", request, Resend::Safe).await?;
			WireReply::<WireItem>::read(&response)?.paged(|item| {
				LedgerItem {
					id: LedgerItemId::parse(&item.code)?,
					name: item.name.unwrap_or_else(|| item.code.into()),
				}
				.xsome()
				.xok()
			})
		})
	}

	fn email_invoice(&self, invoice: InvoiceRef, token: CallToken) -> Reply {
		let request = Request::post(format!("Invoices/{}/Email", invoice.id));
		let sent = self.write("email invoice", request, &json!({}), &token);
		Box::pin(async move {
			sent.await?;
			OK
		})
	}

	/// A draft is deleted, which keeps its record as a void does.
	fn void_invoice(&self, invoice: InvoiceRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "void invoice";
			let held = this.wire_invoice(action, &invoice).await?;
			let status = match held.status() {
				InvoiceStatus::Voided => return OK,
				InvoiceStatus::Unposted => "DELETED",
				_ if held.has_payments() => {
					return Err(AccountingError::HasPayments.into());
				}
				_ => "VOIDED",
			};
			let dated = held.date.day();
			this.set_status(action, &invoice, status, dated).await?;
			OK
		})
	}
}
