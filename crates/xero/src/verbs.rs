//! What Xero does beside its contracts: an invoice drafted, then approved.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Write an invoice as a draft, owed by nobody until it is approved.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn XeroDraftInvoice(
	cx: ActionContext<XeroDraftInvoiceInput>,
) -> Result<MediaBytes> {
	let XeroDraftInvoiceInput { invoice, token } = cx.input;
	let invoice = ProductMount::own_of::<XeroOrganization>(&cx.caller)
		.await?
		.draft_invoice(
			invoice,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoice)
}

/// What [`XeroDraftInvoice`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct XeroDraftInvoiceInput {
	/// The draft, as `accounting/create-invoice` takes one.
	pub invoice: NewInvoice,
	/// Names this act, so asking again within Xero's six minutes makes one
	/// draft. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Enter a draft in the books, owed from then on. Tells nobody.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn XeroApproveInvoice(
	/// Its direction and id, ie `receivable:1f0c`.
	#[param(path)]
	invoice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let invoice = ProductMount::own_of::<XeroOrganization>(&cx.caller)
		.await?
		.approve_invoice(InvoiceRef::parse(&invoice)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &invoice)
}
