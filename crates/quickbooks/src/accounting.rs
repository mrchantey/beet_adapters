//! The books of a [`QuickBooksCompany`], its receivables being invoices and its
//! payables bills, by the guides to
//! [invoices](https://developer.intuit.com/app/developer/qbo/docs/workflows/create-an-invoice)
//! and
//! [payments](https://developer.intuit.com/app/developer/qbo/docs/workflows/manage-linked-transactions).
use crate::company::*;
use crate::inclusive::*;
use crate::prelude::*;
use crate::product::QuickBooksCompany;
use crate::query::Query;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What an invoice's line comes to as QuickBooks keeps it, before its tax.
struct LineAmount {
	amount: Money,
	unit_price: Decimal,
	/// With its tax, where its price held it.
	inclusive: Option<Money>,
}

impl QuickBooksCompany {
	/// The most letters a number has.
	const LONGEST_NUMBER: usize = 21;

	async fn find_wire_invoice(
		&self,
		action: &'static str,
		invoice: &InvoiceRef,
	) -> Result<Option<WireInvoice>> {
		let direction = invoice.direction;
		self.find::<Json>(
			action,
			format!("{}/{}", direction.segment(), invoice.id),
		)
		.await?
		.map(|reply| WireInvoice::from_reply(reply, direction))
		.transpose()?
		.filter(|held| !held.is_deleted())
		.xok()
	}

	/// Read one there must be.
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

	/// The company's currency, asked for only where a record names none.
	async fn currency_of(
		&self,
		currency: Option<&WireReference>,
	) -> Result<Currency> {
		match currency {
			Some(currency) => Currency::parse(&currency.value),
			None => self.locale().await?.home.xok(),
		}
	}

	async fn read_invoice(
		&self,
		held: WireInvoice,
		direction: InvoiceDirection,
	) -> Result<Invoice> {
		let currency = self.currency_of(held.currency_ref.as_ref()).await?;
		held.read(direction, currency)
	}

	/// End an unpaid invoice by `operation`, read again once where it changed
	/// in between.
	async fn end_invoice(
		&self,
		action: &'static str,
		invoice: InvoiceRef,
		operation: &str,
	) -> Result {
		let mut is_retry = false;
		loop {
			let held = self.wire_invoice(action, &invoice).await?;
			if operation == "void" && held.is_voided() {
				return OK;
			}
			// QuickBooks would end it and leave its payments as credit
			if held.has_payments() {
				return Err(AccountingError::HasPayments.into());
			}
			let request = Request::post(invoice.direction.segment())
				.with_param("operation", operation);
			let body = json!({ "Id": held.id, "SyncToken": held.sync_token });
			let answer =
				self.write(action, request, &body, &CallToken::mint()).await;
			match answer {
				Err(err) if !is_retry && Self::is_stale(&err) => {
					is_retry = true;
				}
				answer => {
					self.explain_closed(answer, held.txn_date).await?;
					return OK;
				}
			}
		}
	}

	/// Whether a write was of a version since passed by.
	pub(crate) fn is_stale(err: &BevyError) -> bool {
		Self::is_code(err, &["5010"])
	}

	async fn find_wire_payment(
		&self,
		action: &'static str,
		payment: &LedgerPaymentRef,
	) -> Result<Option<WirePayment>> {
		let direction = payment.direction;
		self.find::<Json>(
			action,
			format!("{}/{}", direction.payment_segment(), payment.id),
		)
		.await?
		.map(|reply| WirePayment::from_reply(reply, direction))
		.transpose()
	}

	// ---- an invoice as it is sent ----

	async fn write_invoice(&self, invoice: &NewInvoice) -> Result<Json> {
		// 1. what it could not keep, before anything is sent
		if let Some(number) = &invoice.number
			&& number.chars().count() > Self::LONGEST_NUMBER
		{
			bevybail!(
				"the number `{number}` is longer than the {} letters QuickBooks \
				 keeps, so nothing was sent",
				Self::LONGEST_NUMBER
			);
		}
		let family = ContactFamily::of(invoice.direction);
		let Some((held, contact)) = ContactFamily::split(&invoice.contact)
			.filter(|(held, _)| *held == family)
		else {
			bevybail!(
				"a {} is with a `{}:` contact, and `{}` is none, so nothing was \
				 sent",
				invoice.direction,
				family.as_str(),
				invoice.contact
			);
		};
		let locale = self.locale().await?;
		if locale.is_united_states {
			self.check_united_states(invoice)?;
		}
		let currency = invoice
			.lines
			.first()
			.map(|line| line.unit_price.currency)
			.ok_or_else(|| bevyhow!("an invoice needs at least one line"))?;

		// 2. its lines, and the tax taken out of their prices
		let (amounts, tax) = self.line_amounts(invoice).await?;
		let lines = invoice
			.lines
			.iter()
			.zip(&amounts)
			.map(|(line, amount)| {
				Self::write_line(line, amount, invoice, locale)
			})
			.collect::<Vec<_>>();
		let mut body = json!({
			"TxnDate": invoice.dated.to_string(),
			"DueDate": invoice.due.to_string(),
			"CurrencyRef": { "value": currency.as_str() },
			"Line": lines,
		});
		body[format!("{}Ref", held.entity())] = json!({ "value": contact });
		if let Some(number) = &invoice.number {
			body["DocNumber"] = json!(number);
		}
		if let Some(tax) = tax {
			body["TxnTaxDetail"] = tax;
		}
		// a company in the United States refuses a request that says it
		if !locale.is_united_states {
			body["GlobalTaxCalculation"] = json!(match invoice.price_tax {
				PriceTax::Excluded => "TaxExcluded",
				PriceTax::Included => "TaxInclusive",
				PriceTax::Untaxed => "NotApplicable",
			});
		}
		body.xok()
	}

	/// Refuse what a company in the United States has no place for.
	fn check_united_states(&self, invoice: &NewInvoice) -> Result {
		if invoice.price_tax == PriceTax::Included {
			return Err(Unsupported {
				product: self.id(),
				ability: format!("{:?}", AccountingAbility::TaxInclusivePrices)
					.into(),
				tried: Self::NO_INCLUSIVE,
			}
			.into());
		}
		let is_taxed_bill = invoice.direction == InvoiceDirection::Payable
			&& invoice.price_tax != PriceTax::Untaxed
			&& invoice.lines.iter().any(|line| {
				line.tax_code
					.as_ref()
					.is_some_and(|code| code.as_str() != UsTaxCode::NON)
			});
		if is_taxed_bill {
			bevybail!(
				"a company in the United States keeps no tax on a bill: enter \
				 it untaxed, with what it was taxed in its prices, so nothing \
				 was sent"
			);
		}
		OK
	}

	/// What each line comes to, and the tax to say beside them where their
	/// prices held it. It is otherwise worked out by QuickBooks.
	async fn line_amounts(
		&self,
		invoice: &NewInvoice,
	) -> Result<(Vec<LineAmount>, Option<Json>)> {
		let totals = invoice
			.lines
			.iter()
			.map(|line| line.unit_price.times(line.quantity))
			.collect::<Result<Vec<_>>>()?;
		if invoice.price_tax != PriceTax::Included {
			let amounts = invoice
				.lines
				.iter()
				.zip(totals)
				.map(|(line, amount)| LineAmount {
					amount,
					unit_price: line.unit_price.amount,
					inclusive: None,
				})
				.collect();
			return (amounts, None).xok();
		}
		let rates = self.code_rates(invoice).await?;
		let nets = invoice
			.lines
			.iter()
			.zip(&totals)
			.map(|(line, gross)| rates.split(line, *gross))
			.collect::<Result<Vec<_>>>()?;
		let tax = CodeRates::write(&nets)?;
		let amounts = invoice
			.lines
			.iter()
			.zip(totals)
			.zip(nets)
			.map(|((line, gross), net)| {
				let amount = net.net;
				// the amount is worked out again from this
				let unit_price = match line.quantity == Decimal::default() {
					true => Decimal::default(),
					false => WireDecimal::divide(amount.into(), line.quantity)?,
				};
				let is_kept = UnitPrice {
					amount: unit_price,
					currency: amount.currency(),
				}
				.times(line.quantity)?
					== amount;
				if !is_kept && !line.booking.is_account() {
					bevybail!(
						"`{}` is of so many that its price before tax would not \
						 come to {amount}: enter the invoice without its tax",
						line.description
					);
				}
				LineAmount {
					amount,
					unit_price,
					inclusive: Some(gross),
				}
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		(amounts, Some(tax)).xok()
	}

	fn write_line(
		line: &NewInvoiceLine,
		held: &LineAmount,
		invoice: &NewInvoice,
		locale: CompanyLocale,
	) -> Json {
		// 1. what every kind of line says
		let mut detail = json!({});
		if let Some(inclusive) = held.inclusive {
			detail["TaxInclusiveAmt"] = json!(Decimal::from(inclusive));
		}
		let is_sale = invoice.direction == InvoiceDirection::Receivable;
		let tax_code = match (invoice.price_tax, locale.is_united_states) {
			// taxed as its item is where a line in the United States says
			// nothing
			(PriceTax::Untaxed, true) if is_sale => Some(UsTaxCode::NON),
			(PriceTax::Untaxed, _) => None,
			(_, true) if !is_sale => None,
			_ => line.tax_code.as_ref().map(TaxCodeId::as_str),
		};
		if let Some(code) = tax_code {
			detail["TaxCodeRef"] = json!({ "value": code });
		}
		// 2. what it is booked to
		let (kind, description) = match &line.booking {
			LineBooking::Item(id) => {
				detail["ItemRef"] = json!({ "value": id.as_str() });
				detail["Qty"] = json!(line.quantity);
				detail["UnitPrice"] = json!(held.unit_price);
				let kind = match is_sale {
					true => "SalesItemLineDetail",
					false => "ItemBasedExpenseLineDetail",
				};
				(kind, line.description.clone())
			}
			LineBooking::Account(id) => {
				detail["AccountRef"] = json!({ "value": id.as_str() });
				let note = LineNote {
					description: line.description.clone(),
					quantity: line.quantity,
					unit_price: line.unit_price.amount,
				};
				(
					"AccountBasedExpenseLineDetail",
					note.write(held.inclusive.unwrap_or(held.amount).into()),
				)
			}
		};
		json!({
			"Description": description,
			"Amount": Decimal::from(held.amount),
			"DetailType": kind,
			kind: detail,
		})
	}

	/// What was tried for a price that holds its tax.
	const NO_INCLUSIVE: &'static str = "a company in the United States keeps amounts without tax alone, and works \
		 the tax out from the customer's address";
}

impl WireInvoice {
	/// The invoice of `direction` a reply holds beneath its name.
	fn from_reply(
		mut reply: Json,
		direction: InvoiceDirection,
	) -> Result<Self> {
		serde_json::from_value::<Self>(reply[direction.entity()].take())?.xok()
	}
}

impl WirePayment {
	/// The payment of an invoice of `direction` a reply holds beneath its name.
	fn from_reply(
		mut reply: Json,
		direction: InvoiceDirection,
	) -> Result<Self> {
		serde_json::from_value::<Self>(
			reply[direction.payment_entity()].take(),
		)?
		.xok()
	}
}

impl AccountingProvider for QuickBooksCompany {
	/// Whether prices may hold their tax is known once the company was first
	/// asked where it is, and one that may not is refused before it is sent.
	fn lacks(&self, ability: AccountingAbility) -> Option<&'static str> {
		match ability {
			AccountingAbility::Void(InvoiceDirection::Payable) => {
				Some("QuickBooks voids an invoice, and a bill is only deleted")
			}
			AccountingAbility::AccountLines(InvoiceDirection::Receivable) => {
				Some(
					"an invoice's line names an item, which QuickBooks books to \
					 the item's own income account",
				)
			}
			AccountingAbility::TaxInclusivePrices => self
				.locale
				.known()
				.filter(|locale| locale.is_united_states)
				.map(|_| Self::NO_INCLUSIVE),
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
			let family = ContactFamily::of(filter.direction);
			let mut query =
				Query::new(filter.direction.entity()).since(filter.since);
			if let Some(contact) = &filter.contact {
				let Some((held, id)) = ContactFamily::split(contact)
					.filter(|(held, _)| *held == family)
				else {
					// nobody the other list holds has any
					return Paged {
						items: Vec::new(),
						next: None,
					}
					.xok();
				};
				query = query.equals(&format!("{}Ref", held.entity()), id);
			}
			if filter.open_only {
				query = query.with("Balance > '0'".into());
			}
			let held = this
				.query::<WireInvoice>("list invoices", &query, page)
				.await?;
			let mut items = Vec::with_capacity(held.items.len());
			for invoice in held.items {
				let invoice =
					this.read_invoice(invoice, filter.direction).await?;
				// asked for by the second
				let is_since =
					filter.since.is_none_or(|since| invoice.updated >= since);
				if is_since {
					items.push(invoice);
				}
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	fn invoice(&self, invoice: InvoiceRef) -> Reply<Option<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find_wire_invoice("get invoice", &invoice).await? {
				Some(held) => {
					this.read_invoice(held, invoice.direction).await?.xsome()
				}
				None => None,
			}
			.xok()
		})
	}

	/// A company may let a number be used twice, and a bill's is its supplier's
	/// own.
	fn find_invoice(
		&self,
		direction: InvoiceDirection,
		number: SmolStr,
	) -> Reply<Vec<Invoice>> {
		let this = self.clone();
		Box::pin(async move {
			let query =
				Query::new(direction.entity()).equals("DocNumber", &number);
			let mut found = Vec::new();
			for held in this
				.query_all::<WireInvoice>("find invoice", &query)
				.await?
			{
				// matched in either case
				if held.doc_number.as_ref() == Some(&number) {
					found.push(this.read_invoice(held, direction).await?);
				}
			}
			found.xok()
		})
	}

	fn create_invoice(
		&self,
		invoice: NewInvoice,
		token: CallToken,
	) -> Reply<Invoice> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create invoice";
			let direction = invoice.direction;
			let body = this.write_invoice(&invoice).await?;
			let request = Request::post(direction.segment());
			let answer = this.write(action, request, &body, &token).await;
			let reply = this
				.explain_closed(answer, invoice.dated)
				.await?
				.json::<Json>()?;
			let held = WireInvoice::from_reply(reply, direction)?;
			// known already, so no other call may fail in place of the write
			let currency = invoice.lines[0].unit_price.currency;
			held.read(direction, currency)
		})
	}

	fn invoice_pdf(&self, invoice: InvoiceRef) -> Reply<MediaBytes> {
		let api = self.api.clone();
		Box::pin(async move {
			let action = "print invoice";
			let request = Request::get(format!("invoice/{}/pdf", invoice.id))
				.with_param("minorversion", QuickBooks::MINOR_VERSION)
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
			let query = Query::new(filter.direction.payment_entity())
				.since(filter.since);
			let held = this
				.query::<WirePayment>("list payments", &query, page)
				.await?;
			let mut items = Vec::with_capacity(held.items.len());
			for payment in held.items {
				let updated = payment.meta_data.last_updated_time.0;
				if filter.since.is_some_and(|since| updated < since) {
					continue;
				}
				let currency =
					this.currency_of(payment.currency_ref.as_ref()).await?;
				items.extend(payment.read(filter.direction, currency)?);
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
			let Some(held) =
				this.find_wire_payment("get payment", &payment).await?
			else {
				return None.xok();
			};
			let currency = this.currency_of(held.currency_ref.as_ref()).await?;
			held.read(payment.direction, currency)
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
			let direction = payment.invoice.direction;
			// 1. whom it is from or to, and in what
			let invoice = this.wire_invoice(action, &payment.invoice).await?;
			let currency =
				this.currency_of(invoice.currency_ref.as_ref()).await?;
			if payment.amount.currency() != currency {
				bevybail!(
					"the invoice `{}` is in {currency}, so {} cannot pay it",
					payment.invoice,
					payment.amount
				);
			}
			// 2. the record of it
			let amount = Decimal::from(payment.amount);
			let account = json!({ "value": payment.account.as_str() });
			let mut body = json!({
				"TotalAmt": amount,
				"TxnDate": payment.paid.to_string(),
				"CurrencyRef": { "value": currency.as_str() },
				"Line": [{
					"Amount": amount,
					"LinkedTxn": [{
						"TxnId": payment.invoice.id.as_str(),
						"TxnType": direction.entity(),
					}],
				}],
			});
			let contact = json!({ "value": invoice.contact.value });
			match direction {
				InvoiceDirection::Receivable => {
					body["CustomerRef"] = contact;
					body["DepositToAccountRef"] = account;
					// it is a record, and charges no card
					body["ProcessPayment"] = json!(false);
				}
				InvoiceDirection::Payable => {
					body["VendorRef"] = contact;
					let (kind, key, name) = match this
						.wire_account(&payment.account)
						.await?
					{
						held if held.is_card() => {
							("CreditCard", "CreditCardPayment", "CCAccountRef")
						}
						_ => ("Check", "CheckPayment", "BankAccountRef"),
					};
					body["PayType"] = json!(kind);
					body[key] = json!({ name: account });
				}
			}
			let request = Request::post(direction.payment_segment());
			let answer = this.write(action, request, &body, &token).await;
			let reply = this
				.explain_closed(answer, payment.paid)
				.await?
				.json::<Json>()?;
			WirePayment::from_reply(reply, direction)?
				.read(direction, currency)?
				.ok_or_else(|| {
					Self::failure(
						action,
						ApiFailureKind::OutcomeUnknown,
						format!(
							"the payment was kept and pays nothing of `{}`",
							payment.invoice
						),
					)
				})
		})
	}

	/// Deleted, so it is in no list and the invoice is owed again.
	fn remove_payment(&self, payment: LedgerPaymentRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "remove payment";
			let mut is_retry = false;
			loop {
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
				let request =
					Request::post(payment.direction.payment_segment())
						.with_param("operation", "delete");
				let body =
					json!({ "Id": held.id, "SyncToken": held.sync_token });
				let answer = this
					.write(action, request, &body, &CallToken::mint())
					.await;
				match answer {
					Err(err) if !is_retry && Self::is_stale(&err) => {
						is_retry = true;
					}
					answer => {
						this.explain_closed(answer, held.txn_date).await?;
						return OK;
					}
				}
			}
		})
	}

	fn contacts(
		&self,
		role: LedgerRole,
		name: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Contact>> {
		let this = self.clone();
		Box::pin(async move {
			let family = match role {
				LedgerRole::Customer => ContactFamily::Customer,
				LedgerRole::Supplier => ContactFamily::Vendor,
			};
			let mut query = Query::new(family.entity());
			if let Some(name) = name.filter(|name| !name.is_empty()) {
				query = query.contains("DisplayName", &name);
			}
			this.query_contacts("list contacts", family, &query, page)
				.await
		})
	}

	fn accounts(&self) -> Reply<Vec<LedgerAccount>> {
		let this = self.clone();
		Box::pin(async move {
			this.query_all::<WireAccount>(
				"list accounts",
				&Query::new("Account").with_inactive(),
			)
			.await?
			.into_iter()
			.map(WireAccount::read)
			.collect::<Result<Vec<_>>>()
		})
	}

	/// What a line may say. In the United States that is only whether it is
	/// taxed, the codes there being an address's.
	fn tax_codes(&self) -> Reply<Vec<TaxCode>> {
		let this = self.clone();
		Box::pin(async move {
			if this.locale().await?.is_united_states {
				return [
					(UsTaxCode::TAX, "Taxable"),
					(UsTaxCode::NON, "Not taxable"),
				]
				.into_iter()
				.map(|(id, name)| {
					TaxCode {
						id: TaxCodeId::parse(id)?,
						name: name.into(),
					}
					.xok()
				})
				.collect();
			}
			this.query_all::<WireTaxCode>(
				"list tax codes",
				&Query::new("TaxCode"),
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
			let held = this
				.query::<WireItem>("list items", &Query::new("Item"), page)
				.await?;
			Paged {
				items: held
					.items
					.into_iter()
					.filter(WireItem::is_sold)
					.map(WireItem::read)
					.collect::<Result<Vec<_>>>()?,
				next: held.next,
			}
			.xok()
		})
	}

	/// To the invoice's own address, else its customer's.
	fn email_invoice(&self, invoice: InvoiceRef, token: CallToken) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "email invoice";
			let held = this.wire_invoice(action, &invoice).await?;
			let own = held.bill_email.and_then(|email| email.address);
			let address = match own.filter(|address| !address.is_empty()) {
				Some(address) => Some(address),
				None => {
					let customer =
						ContactFamily::Customer.contact(&held.contact.value)?;
					this.find_contact(action, &customer)
						.await?
						.and_then(|contact| contact.details.email)
				}
			}
			.ok_or_else(|| {
				bevyhow!(
					"neither the invoice `{invoice}` nor its customer has an \
					 address, so nothing was sent"
				)
			})?;
			let request = Request::post(format!("invoice/{}/send", invoice.id))
				.with_param("sendTo", &address)
				// by which QuickBooks takes a post of nothing
				.with_header_raw("content-type", "application/octet-stream");
			this.send_keyed(action, Self::keyed(request, &token))
				.await?;
			OK
		})
	}

	/// Every amount is zeroed and the record kept.
	fn void_invoice(&self, invoice: InvoiceRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			this.end_invoice("void invoice", invoice, "void").await
		})
	}

	fn delete_invoice(&self, invoice: InvoiceRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			this.end_invoice("delete invoice", invoice, "delete").await
		})
	}
}

impl QuickBooksCompany {
	async fn wire_account(&self, id: &LedgerAccountId) -> Result<WireAccount> {
		#[derive(Deserialize)]
		struct Reply {
			#[serde(rename = "Account")]
			account: WireAccount,
		}
		self.find::<Reply>("get account", format!("account/{id}"))
			.await?
			.ok_or_else(|| {
				bevyhow!("there is no account `{id}`, so nothing was sent")
			})?
			.account
			.xok()
	}
}
