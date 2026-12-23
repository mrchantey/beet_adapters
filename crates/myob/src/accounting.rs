//! The books of a [`MyobCompanyFile`], by
//! [invoices](https://developer.myob.com/apis/business/v2/sale/invoice/),
//! [bills](https://developer.myob.com/apis/business/v2/purchase/bill/) and what
//! is paid of each.
//!
//! MYOB keeps an invoice under its layout, ie `Sale/Invoice/Service/{uid}`, and
//! an id alone names no layout, so one is looked for in the list of them all
//! before it is asked for.
use crate::prelude::*;
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl MyobCompanyFile {
	fn read_invoice(
		&self,
		held: WireInvoice,
		direction: InvoiceDirection,
	) -> Result<Invoice> {
		held.read(MyobLedger::of(direction), self.currency, &self.untaxed_code)
	}

	/// Where the invoice is and what the list of every layout says of it, `None`
	/// where there is none.
	async fn find_wire_invoice(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
	) -> Result<Option<WireInvoice>> {
		let id = invoice.id.as_str();
		if !is_uid(id) {
			return None.xok();
		}
		let documents = MyobLedger::of(invoice.direction).documents;
		let filter = format!("UID eq guid'{id}'");
		let list = MyobList::new(documents).with_filter(filter);
		self.page::<WireInvoice>(action, &[list], None)
			.await?
			.0
			.items
			.into_iter()
			.find(|held| held.uid.eq_ignore_ascii_case(id))
			.xok()
	}

	/// [`find_wire_invoice`](Self::find_wire_invoice), an error where there is
	/// none.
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

	/// Where `held`, as the list of every layout has it, is kept whole, `None`
	/// for one brought from an older file, which has no lines to read.
	fn layout_path(ledger: &MyobLedger, held: &WireInvoice) -> Option<String> {
		let layout = held.layout.as_deref()?;
		ledger
			.layouts
			.iter()
			.find(|path| path.rsplit('/').next() == Some(layout))
			.map(|path| format!("{path}/{}", held.uid))
	}

	/// The path of an invoice that must be there and be whole.
	async fn invoice_path(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
	) -> Result<(String, WireInvoice)> {
		let held = self.wire_invoice(action, invoice).await?;
		let path = Self::layout_path(MyobLedger::of(invoice.direction), &held)
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::Invalid,
					format!(
						"the invoice `{invoice}` is from an older file, and \
						 can only be read"
					),
				)
			})?;
		(path, held).xok()
	}

	/// `held` with its lines.
	async fn whole_invoice(
		&self,
		action: &'static str,
		held: WireInvoice,
		direction: InvoiceDirection,
	) -> Result<Option<Invoice>> {
		let held = match Self::layout_path(MyobLedger::of(direction), &held) {
			Some(path) => self.one::<WireInvoice>(action, path).await?,
			None => Some(held),
		};
		held.map(|held| self.read_invoice(held, direction))
			.transpose()
	}

	/// A refusal of a day the books are closed on as
	/// [`AccountingError::PeriodLocked`], which MYOB says without the day.
	async fn explain_lock<T>(
		&self,
		action: &'static str,
		answer: Result<T>,
		day: Date,
	) -> Result<T> {
		let err = match answer {
			Err(err) if Self::is_code(&err, &MyobReader::CLOSED) => err,
			answer => return answer,
		};
		match self
			.preferences(action)
			.await
			.map(|preferences| preferences.closed_until())
		{
			Ok(Some(until)) if until >= day => {
				Err(AccountingError::PeriodLocked { until }.into())
			}
			_ => Err(err),
		}
	}

	/// The tax code a line without tax is written with, every line needing one.
	async fn untaxed_code(&self, action: &'static str) -> Result<SmolStr> {
		let filter = format!("Code eq {}", Self::quote(&self.untaxed_code));
		let list = MyobList::new(Self::TAX_CODES).with_filter(filter);
		self.all::<WireTaxCode>(action, list)
			.await?
			.into_iter()
			.find(|code| code.code == self.untaxed_code)
			.map(|code| code.uid.into())
			.ok_or_else(|| {
				bevyhow!(
					"the company file has no tax code `{}` to write an untaxed \
					 line with, so nothing was sent: name its own in \
					 `untaxed_code`",
					self.untaxed_code
				)
			})
	}

	const TAX_CODES: &'static str = "GeneralLedger/TaxCode";

	/// The body of a new invoice, `untaxed` the tax code of a line naming none.
	fn write_invoice(
		&self,
		invoice: &NewInvoice,
		untaxed: Option<&SmolStr>,
	) -> Result<Json> {
		let ledger = MyobLedger::of(invoice.direction);
		let (side, contact) = MyobLedger::of_contact(&invoice.contact)?;
		if side.direction != ledger.direction {
			bevybail!(
				"`{}` is no {}, so nothing was sent",
				invoice.contact,
				ledger.party.to_lowercase()
			);
		}
		let mut body = json!({
			"Date": WireTime::write(invoice.dated),
			(ledger.party): { "UID": contact },
			"Terms": {
				"PaymentIsDue": "InAGivenNumberOfDays",
				"BalanceDueDate": invoice.dated.days_until(invoice.due),
			},
			"IsTaxInclusive": invoice.price_tax == PriceTax::Included,
			"Lines": invoice
				.lines
				.iter()
				.map(|line| {
					Self::write_line(line, invoice.direction, untaxed)
				})
				.collect::<Result<Vec<_>>>()?,
		});
		// neither printed nor emailed by being made
		let (delivery, number) = match invoice.direction {
			InvoiceDirection::Receivable => ("InvoiceDeliveryStatus", "Number"),
			InvoiceDirection::Payable => {
				("BillDeliveryStatus", "SupplierInvoiceNumber")
			}
		};
		body[delivery] = json!("Nothing");
		// a bill must name a tax code for its freight, of which it has none
		if invoice.direction == InvoiceDirection::Payable {
			let freight = body["Lines"][0]["TaxCode"].clone();
			body["FreightTaxCode"] = freight;
		}
		if let Some(quoted) = &invoice.number {
			body[number] = json!(quoted);
		}
		body.xok()
	}

	/// A line, whose total MYOB has the caller work out.
	fn write_line(
		line: &NewInvoiceLine,
		direction: InvoiceDirection,
		untaxed: Option<&SmolStr>,
	) -> Result<Json> {
		let code = line
			.tax_code
			.as_ref()
			.map(TaxCodeId::as_str)
			.filter(|_| untaxed.is_none())
			.or(untaxed.map(SmolStr::as_str));
		let mut body = json!({
			"Type": "Transaction",
			"Description": line.description,
			"UnitPrice": line.unit_price.amount,
			"Total": Decimal::from(line.unit_price.times(line.quantity)?),
			"TaxCode": { "UID": code },
		});
		let quantity = match (&line.booking, direction) {
			(LineBooking::Account(account), _) => {
				body["Account"] = json!({ "UID": account.as_str() });
				"UnitCount"
			}
			(LineBooking::Item(item), direction) => {
				body["Item"] = json!({ "UID": item.as_str() });
				match direction {
					InvoiceDirection::Receivable => "ShipQuantity",
					InvoiceDirection::Payable => "BillQuantity",
				}
			}
		};
		body[quantity] = json!(line.quantity);
		body.xok()
	}

	async fn find_wire_payment(
		&self,
		action: &'static str,
		payment: &LedgerPaymentRef,
	) -> Result<Option<WirePayment>> {
		if !is_uid(payment.id.as_str()) {
			return None.xok();
		}
		let payments = MyobLedger::of(payment.direction).payments;
		self.one(action, format!("{payments}/{}", payment.id)).await
	}

	/// The email MYOB's own window would send of an invoice numbered `number`,
	/// by the file's preferences.
	fn write_email(
		template: &str,
		preferences: WirePreferences,
		number: Option<&SmolStr>,
	) -> Result<Json> {
		let forms = preferences.reports_and_forms;
		let beside = forms.company_send_email_profile;
		let defaults = forms.email_defaults.unwrap_or_default();
		let sender = defaults
			.company_send_email_profile
			.or(beside)
			.unwrap_or_default();
		let email = defaults
			.sales
			.and_then(|sales| sales.invoice)
			.unwrap_or_default();
		let filled = |what: &str, text: Option<String>| {
			text.filter(|text| !text.is_empty()).ok_or_else(|| {
				bevyhow!(
					"the company file is not set up to email, its preferences \
					 naming no {what}, so nothing was sent"
				)
			})
		};
		let subject = filled("subject", email.subject)?;
		json!({
			"FormTemplate": template,
			"From": {
				"Email": filled("reply address", sender.reply_to_email)?,
				"Name": filled("sender", sender.from_name)?,
			},
			"Subject": match number {
				Some(number) if email.include_number_in_subject => {
					format!("{subject} {number}")
				}
				_ => subject,
			},
			"Message": filled("message", email.message)?,
		})
		.xok()
	}
}

impl AccountingProvider for MyobCompanyFile {
	fn lacks(&self, ability: AccountingAbility) -> Option<&'static str> {
		match ability {
			AccountingAbility::Void(_) => {
				Some("MYOB deletes an invoice, or reverses it by hand")
			}
			AccountingAbility::Keyed => {
				Some("MYOB takes no key, and a repeat makes a second record")
			}
			AccountingAbility::Email if self.form_template.is_none() => Some(
				"MYOB emails an invoice on a form, which the tag names in \
				 `form_template`",
			),
			_ => None,
		}
	}

	/// The lists of each layout one after another, since only they hold lines.
	fn invoices(
		&self,
		filter: InvoiceFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let ledger = MyobLedger::of(filter.direction);
			let mut wanted = Vec::new();
			if filter.open_only {
				wanted.push("Status eq 'Open'".to_string());
			}
			if let Some(contact) = &filter.contact {
				let (side, uid) = MyobLedger::of_contact(contact)?;
				// a supplier owes nothing, and is owed nothing as a customer
				if side.direction != filter.direction {
					return Paged::whole(Vec::new()).xok();
				}
				wanted.push(format!("{}/UID eq guid'{uid}'", ledger.party));
			}
			if let Some(since) = filter.since {
				wanted.push(Self::since(ledger.changed, since));
			}
			let wanted = (!wanted.is_empty()).then(|| wanted.join(" and "));
			let lists = ledger
				.layouts
				.iter()
				.map(|path| MyobList {
					path,
					filter: wanted.clone(),
				})
				.collect::<Vec<_>>();
			let (page, _) = this
				.page::<WireInvoice>("list invoices", &lists, page)
				.await?;
			Paged {
				items: page
					.items
					.into_iter()
					.filter(|held| {
						filter.since.is_none_or(|since| held.updated() >= since)
					})
					.map(|held| this.read_invoice(held, filter.direction))
					.collect::<Result<Vec<_>>>()?,
				next: page.next,
			}
			.xok()
		})
	}

	fn invoice(&self, invoice: InvoiceRef) -> Reply<Option<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let action = "get invoice";
			match this.find_wire_invoice(action, &invoice).await? {
				Some(held) => {
					this.whole_invoice(action, held, invoice.direction).await
				}
				None => None.xok(),
			}
		})
	}

	/// A bill is found by its supplier's number or by MYOB's own, whichever it
	/// goes by.
	fn find_invoice(
		&self,
		direction: InvoiceDirection,
		number: SmolStr,
	) -> Reply<Vec<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let action = "find invoice";
			let ledger = MyobLedger::of(direction);
			let quoted = Self::quote(&number);
			let filter = match direction {
				InvoiceDirection::Receivable => format!("Number eq {quoted}"),
				InvoiceDirection::Payable => format!(
					"(SupplierInvoiceNumber eq {quoted} or Number eq {quoted})"
				),
			};
			let listed = this
				.all::<WireInvoice>(
					action,
					MyobList::new(ledger.documents).with_filter(filter),
				)
				.await?;
			let mut found = Vec::new();
			for held in listed {
				if held.quoted_number().as_ref() == Some(&number) {
					found.extend(
						this.whole_invoice(action, held, direction).await?,
					);
				}
			}
			found.xok()
		})
	}

	fn create_invoice(
		&self,
		invoice: NewInvoice,
		_token: CallToken,
	) -> Reply<Invoice> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create invoice";
			// 1. what MYOB would only find out after
			let ledger = MyobLedger::of(invoice.direction);
			let Some(first) = invoice.lines.first() else {
				bevybail!("an invoice needs at least one line");
			};
			if first.unit_price.currency != this.currency {
				bevybail!(
					"the company file is in {} and MYOB takes the currency of \
					 an invoice from the card of its contact, so nothing was \
					 sent for one in {}",
					this.currency,
					first.unit_price.currency
				);
			}
			let untaxed = match invoice.price_tax {
				PriceTax::Untaxed => Some(this.untaxed_code(action).await?),
				_ => None,
			};
			let body = this.write_invoice(&invoice, untaxed.as_ref())?;
			// 2. in the layout its lines are of
			let layout = match first.booking {
				LineBooking::Account(_) => "Service",
				LineBooking::Item(_) => "Item",
			};
			let answer = this
				.create::<WireInvoice>(
					action,
					&format!("{}/{layout}", ledger.documents),
					&body,
					"the invoices of its contact",
				)
				.await;
			let created =
				this.explain_lock(action, answer, invoice.dated).await?;
			this.read_invoice(created, invoice.direction)
		})
	}

	fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			let action = "print invoice";
			let (path, _) = this.invoice_path(action, &invoice).await?;
			let mut request = Request::get(path).with_param("format", "pdf");
			if let Some(template) = &this.form_template {
				request = request.with_param("templatename", template);
			}
			let response = this.api.send(action, request, Resend::Safe).await?;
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
			let ledger = MyobLedger::of(filter.direction);
			let list = MyobList {
				path: ledger.payments,
				filter: filter.since.map(|since| Self::since("Date", since)),
			};
			let (page, _) = this
				.page::<WirePayment>("list payments", &[list], page)
				.await?;
			Paged {
				items: page
					.items
					.into_iter()
					.filter(|held| {
						filter.since.is_none_or(|since| held.updated() >= since)
					})
					.filter_map(|held| {
						held.read(ledger, this.currency).transpose()
					})
					.collect::<Result<Vec<_>>>()?,
				next: page.next,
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
			match this.find_wire_payment("get payment", &payment).await? {
				Some(held) => {
					held.read(MyobLedger::of(payment.direction), this.currency)
				}
				None => None.xok(),
			}
		})
	}

	fn record_payment(
		&self,
		payment: NewLedgerPayment,
		_token: CallToken,
	) -> Reply<LedgerPayment> {
		let this = self.clone();
		Box::pin(async move {
			let action = "record payment";
			let ledger = MyobLedger::of(payment.invoice.direction);
			// 1. whose it is, and in what
			let held = this.wire_invoice(action, &payment.invoice).await?;
			let currency = held.currency(this.currency)?;
			if payment.amount.currency() != currency {
				bevybail!(
					"the invoice `{}` is in {currency}, so {} cannot pay it",
					payment.invoice,
					payment.amount
				);
			}
			// 2. the record of it
			let amount = Decimal::from(payment.amount);
			let foreign = match held.is_foreign() {
				true => "Foreign",
				false => "",
			};
			let applied = format!("AmountApplied{foreign}");
			let id = payment.invoice.id.as_str();
			let mut body = json!({
				"Account": { "UID": payment.account.as_str() },
				"Date": WireTime::write(payment.paid),
				(ledger.party): { "UID": held.party.uid },
			});
			match ledger.direction {
				InvoiceDirection::Receivable => {
					body["DepositTo"] = json!("Account");
					body[format!("AmountReceived{foreign}")] = json!(amount);
					body["Invoices"] = json!([{
						"UID": id, "Type": "Invoice", (applied): amount,
					}]);
				}
				InvoiceDirection::Payable => {
					body["PayFrom"] = json!("Account");
					body[format!("AmountPaid{foreign}")] = json!(amount);
					body["Lines"] = json!([{
						"Purchase": { "UID": id }, "Type": "Bill",
						(applied): amount,
					}]);
				}
			}
			let answer = this
				.create::<WirePayment>(
					action,
					ledger.payments,
					&body,
					"the payments of its invoice",
				)
				.await;
			this.explain_lock(action, answer, payment.paid)
				.await?
				.read(ledger, this.currency)?
				.ok_or_else(|| {
					bevyhow!("MYOB answered the payment of no invoice")
				})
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
			let payments = MyobLedger::of(payment.direction).payments;
			let answer = this
				.delete(action, format!("{payments}/{}", payment.id))
				.await;
			this.explain_lock(action, answer, held.date.day()).await
		})
	}

	fn contacts(
		&self,
		role: LedgerRole,
		name: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		let ledger = match role {
			LedgerRole::Customer => &MyobLedger::SALES,
			LedgerRole::Supplier => &MyobLedger::PURCHASES,
		};
		Box::pin(async move {
			this.active_contacts("list contacts", ledger, name, page)
				.await
		})
	}

	fn accounts(&self) -> Reply<Vec<LedgerAccount>> {
		let this = self.clone();
		Box::pin(async move {
			this.all::<WireAccount>(
				"list accounts",
				MyobList::new("GeneralLedger/Account"),
			)
			.await?
			.into_iter()
			.filter(|account| !account.is_header)
			.map(WireAccount::read)
			.collect::<Result<Vec<_>>>()
		})
	}

	fn tax_codes(&self) -> Reply<Vec<TaxCode>> {
		let this = self.clone();
		Box::pin(async move {
			this.all::<WireTaxCode>(
				"list tax codes",
				MyobList::new(Self::TAX_CODES),
			)
			.await?
			.into_iter()
			.map(WireTaxCode::read)
			.collect::<Result<Vec<_>>>()
		})
	}

	fn items(&self, page: Option<PageCursor>) -> Reply<Paged<LedgerItem>> {
		let this = self.clone();
		Box::pin(async move {
			let (page, _) = this
				.page::<WireItem>(
					"list items",
					&[MyobList::new("Inventory/Item")],
					page,
				)
				.await?;
			Paged {
				items: page
					.items
					.into_iter()
					.filter(|item| item.is_active != Some(false))
					.map(WireItem::read)
					.collect::<Result<Vec<_>>>()?,
				next: page.next,
			}
			.xok()
		})
	}

	/// To the addresses on the customer's card, as MYOB's own window sends it.
	fn email_invoice(&self, invoice: InvoiceRef, _token: CallToken) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "email invoice";
			let Some(template) = &this.form_template else {
				return Unsupported::reply(&this, AccountingAbility::Email)
					.await;
			};
			let (path, held) = this.invoice_path(action, &invoice).await?;
			let body = Self::write_email(
				template,
				this.preferences(action).await?,
				held.quoted_number().as_ref(),
			)?;
			let request =
				Request::post(format!("{path}/Email")).with_json_body(&body)?;
			let look = "the emails sent from the company file";
			this.api
				.send(action, request, Resend::Once { look })
				.await?;
			OK
		})
	}

	fn delete_invoice(&self, invoice: InvoiceRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "delete invoice";
			let (path, held) = this.invoice_path(action, &invoice).await?;
			// documented of an invoice alone, so a bill is looked at first
			if held.has_payments() {
				return Err(AccountingError::HasPayments.into());
			}
			let answer = match this.delete(action, path).await {
				Err(err)
					if Self::is_code(&err, &[MyobReader::INVOICE_PAID]) =>
				{
					Err(AccountingError::HasPayments.into())
				}
				answer => answer,
			};
			this.explain_lock(action, answer, held.date.day()).await
		})
	}
}
