//! The `accounting/` routes.
use crate::prelude::*;
use beet::prelude::*;

/// The invoices owed to the business, or by it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingInvoices(
	/// Which way they are owed, `receivable` or `payable`.
	#[param(path)]
	direction: SmolStr,
	/// Only those of the contact of this id.
	#[param]
	contact: Option<SmolStr>,
	/// Only those still owed.
	#[param]
	open_only: bool,
	/// Only those changed since, ie `2026-07-01`.
	#[param]
	since: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let filter = InvoiceFilter {
		direction: InvoiceDirection::parse(&direction)?,
		contact: contact.map(|id| ContactId::parse(&id)).transpose()?,
		open_only,
		since: since
			.map(|since| PrecisionDate::parse(&since)?.timestamp())
			.transpose()?,
	};
	let invoices = AccountingClient::of(&cx.caller)
		.await?
		.invoices(filter, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoices)
}

/// One invoice, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingInvoice(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let invoice = AccountingClient::of(&cx.caller)
		.await?
		.invoice(InvoiceRef::parse(&invoice)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoice)
}

/// The invoices with a number, as people quote it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingFindInvoice(
	/// Which way it is owed, `receivable` or `payable`.
	#[param(path)]
	direction: SmolStr,
	/// The number, ie `INV-0042`.
	#[param]
	number: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let invoices = AccountingClient::of(&cx.caller)
		.await?
		.find_invoice(InvoiceDirection::parse(&direction)?, number)
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoices)
}

/// A receivable as its customer sees it, a pdf.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingInvoicePdf(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	AccountingClient::of(&cx.caller)
		.await?
		.invoice_pdf(InvoiceRef::parse(&invoice)?)
		.await
}

/// The payments the books hold, a removed one in no list.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingPayments(
	/// Which way the invoices were owed, `receivable` or `payable`.
	#[param(path)]
	direction: SmolStr,
	/// Only those changed since, ie `2026-07-01`.
	#[param]
	since: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let filter = LedgerPaymentFilter {
		direction: InvoiceDirection::parse(&direction)?,
		since: since
			.map(|since| PrecisionDate::parse(&since)?.timestamp())
			.transpose()?,
	};
	let payments = AccountingClient::of(&cx.caller)
		.await?
		.payments(filter, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &payments)
}

/// The customers or the suppliers of the books.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingContacts(
	/// Which side, `customer` or `supplier`.
	#[param(path)]
	role: SmolStr,
	/// Only those whose name contains this.
	#[param]
	name: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let contacts = AccountingClient::of(&cx.caller)
		.await?
		.contacts(LedgerRole::parse(&role)?, name, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &contacts)
}

/// The accounts a line or a payment is booked to.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingAccounts(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let accounts = AccountingClient::of(&cx.caller).await?.accounts().await?;
	MediaBytes::serialize(MediaType::Json, &accounts)
}

/// The tax codes a line can name.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingTaxCodes(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let codes = AccountingClient::of(&cx.caller).await?.tax_codes().await?;
	MediaBytes::serialize(MediaType::Json, &codes)
}

/// The items a line can name.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingItems(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let items = AccountingClient::of(&cx.caller)
		.await?
		.items(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &items)
}

/// What [`AccountingCreateInvoice`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AccountingCreateInvoiceInput {
	pub invoice: NewInvoice,
	/// Names this act, so asking again enters one invoice. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Enter an invoice, owed at once and emailed to nobody.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingCreateInvoice(
	cx: ActionContext<AccountingCreateInvoiceInput>,
) -> Result<MediaBytes> {
	let AccountingCreateInvoiceInput { invoice, token } = cx.input;
	let invoice = AccountingClient::of(&cx.caller)
		.await?
		.create_invoice(
			invoice,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoice)
}

/// What [`AccountingRecordPayment`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AccountingRecordPaymentInput {
	pub payment: NewLedgerPayment,
	/// Names this act, so asking again records one payment. Minted where left
	/// out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Record that an invoice was paid. Moves no money.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingRecordPayment(
	cx: ActionContext<AccountingRecordPaymentInput>,
) -> Result<MediaBytes> {
	let AccountingRecordPaymentInput { payment, token } = cx.input;
	let payment = AccountingClient::of(&cx.caller)
		.await?
		.record_payment(
			payment,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &payment)
}

/// Take a payment out of the books, its invoice owed again. Refunds nobody.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingRemovePayment(
	/// Its direction and id, ie `receivable:77b2`.
	#[param(path)]
	payment: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	AccountingClient::of(&cx.caller)
		.await?
		.remove_payment(LedgerPaymentRef::parse(&payment)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Email a receivable to its own customer.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingEmailInvoice(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	/// Names this act, so asking again sends one email.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	AccountingClient::of(&cx.caller)
		.await?
		.email_invoice(
			InvoiceRef::parse(&invoice)?,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Cancel an unpaid invoice, its number and record kept.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingVoidInvoice(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	AccountingClient::of(&cx.caller)
		.await?
		.void_invoice(InvoiceRef::parse(&invoice)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Remove an unpaid invoice, its record included.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountingDeleteInvoice(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	AccountingClient::of(&cx.caller)
		.await?
		.delete_invoice(InvoiceRef::parse(&invoice)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Whose invoice a call names, its number and total, for whoever is asked to
/// consent to it.
pub(super) async fn describe_invoice(
	cx: ActionContext<Request>,
) -> Result<String> {
	let invoice = InvoiceRef::parse(&Verb::argument(&cx.input, "invoice")?)?;
	let found = AccountingClient::of(&cx.caller)
		.await?
		.invoice(invoice.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no invoice `{invoice}`"))?;
	format!(
		"the invoice {} of {}, {} in total",
		found.number.as_deref().unwrap_or("with no number"),
		found.contact_name,
		found.total
	)
	.xok()
}
