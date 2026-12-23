//! Stripe's objects, as far as they are read here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// A [page](https://docs.stripe.com/api/pagination) of a list or of a search.
#[derive(Deserialize)]
#[serde(bound(deserialize = "T: DeserializeOwned"))]
pub(crate) struct WireList<T> {
	pub data: Vec<T>,
	pub has_more: bool,
	/// Where a search goes on, a list going on by its last id.
	#[serde(default)]
	pub next_page: Option<SmolStr>,
}

/// Anything listed, which a page is gone on from by.
pub(crate) trait WireItem {
	fn id(&self) -> &SmolStr;
}

impl<T: WireItem> WireList<T> {
	/// Where the next page begins, `None` on the last.
	pub fn next(&self) -> Option<PageCursor> {
		self.data
			.last()
			.filter(|_| self.has_more)
			.map(|last| PageCursor::new(last.id().clone()))
	}

	/// This page, each item as `read` has it.
	pub fn paged<U>(self, read: impl Fn(T) -> Result<U>) -> Result<Paged<U>> {
		Paged {
			next: self.next(),
			items: self.data.into_iter().map(read).collect::<Result<_>>()?,
		}
		.xok()
	}
}

/// Another object, by its id or whole.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Linked<T> {
	Id(SmolStr),
	Whole(T),
}

/// An object of which only the id is wanted.
#[derive(Deserialize)]
pub(crate) struct WireId {
	pub id: SmolStr,
}

impl WireItem for WireId {
	fn id(&self) -> &SmolStr { &self.id }
}

impl Linked<WireId> {
	pub fn into_id(self) -> SmolStr {
		match self {
			Self::Id(id) => id,
			Self::Whole(whole) => whole.id,
		}
	}
}

/// A [PaymentIntent](https://docs.stripe.com/api/payment_intents/object). Its
/// `client_secret` is left out, so it is held nowhere.
#[derive(Deserialize)]
pub(crate) struct WirePaymentIntent {
	pub id: SmolStr,
	pub created: i64,
	pub status: SmolStr,
	pub amount: i64,
	#[serde(default)]
	pub amount_received: i64,
	pub currency: SmolStr,
	pub livemode: bool,
	#[serde(default)]
	pub customer: Option<Linked<WireId>>,
	#[serde(default)]
	pub receipt_email: Option<SmolStr>,
	/// Asked for whole.
	#[serde(default)]
	pub latest_charge: Option<Linked<WireCharge>>,
	/// Whether there is one is all that is read.
	#[serde(default)]
	pub last_payment_error: Option<serde::de::IgnoredAny>,
}

impl WireItem for WirePaymentIntent {
	fn id(&self) -> &SmolStr { &self.id }
}

/// A [charge](https://docs.stripe.com/api/charges/object), one attempt at a
/// payment.
#[derive(Deserialize)]
pub(crate) struct WireCharge {
	#[serde(default)]
	pub amount_refunded: i64,
	#[serde(default)]
	pub billing_details: Option<WireBillingDetails>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireBillingDetails {
	pub name: Option<SmolStr>,
	pub email: Option<SmolStr>,
}

/// A [refund](https://docs.stripe.com/api/refunds/object).
#[derive(Deserialize)]
pub(crate) struct WireRefund {
	pub id: SmolStr,
	pub amount: i64,
	pub currency: SmolStr,
	#[serde(default)]
	pub status: Option<SmolStr>,
}

/// A [payment link](https://docs.stripe.com/api/payment-link/object).
#[derive(Deserialize)]
pub(crate) struct WirePaymentLink {
	pub id: SmolStr,
	pub url: SmolStr,
}

/// A [product](https://docs.stripe.com/api/products/object).
#[derive(Deserialize)]
pub(crate) struct WireProduct {
	pub id: SmolStr,
	pub name: SmolStr,
	pub active: bool,
	#[serde(default)]
	pub default_price: Option<Linked<WireId>>,
}

impl WireItem for WireProduct {
	fn id(&self) -> &SmolStr { &self.id }
}

/// A [price](https://docs.stripe.com/api/prices/object).
#[derive(Deserialize)]
pub(crate) struct WirePrice {
	pub id: SmolStr,
	pub currency: SmolStr,
	pub billing_scheme: SmolStr,
	#[serde(default)]
	pub nickname: Option<SmolStr>,
	#[serde(default)]
	pub unit_amount: Option<i64>,
	#[serde(default)]
	pub unit_amount_decimal: Option<SmolStr>,
	#[serde(default)]
	pub custom_unit_amount: Option<serde::de::IgnoredAny>,
	#[serde(default)]
	pub recurring: Option<WireRecurring>,
	#[serde(default)]
	pub transform_quantity: Option<serde::de::IgnoredAny>,
}

impl WireItem for WirePrice {
	fn id(&self) -> &SmolStr { &self.id }
}

#[derive(Deserialize)]
pub(crate) struct WireRecurring {
	pub interval: SmolStr,
	pub interval_count: u32,
}

/// A [customer](https://docs.stripe.com/api/customers/object), or what is left
/// of one deleted.
#[derive(Deserialize)]
pub(crate) struct WireCustomer {
	pub id: SmolStr,
	#[serde(default)]
	pub deleted: bool,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(default)]
	pub email: Option<SmolStr>,
	#[serde(default)]
	pub phone: Option<SmolStr>,
	#[serde(default)]
	pub business_name: Option<SmolStr>,
	#[serde(default)]
	pub metadata: BTreeMap<SmolStr, SmolStr>,
}

impl WireItem for WireCustomer {
	fn id(&self) -> &SmolStr { &self.id }
}

/// An [event](https://docs.stripe.com/api/events/object), listed or delivered.
/// Its object is written as it was in the version of its day, so no more of it
/// is read than what it is of.
#[derive(Deserialize)]
pub(crate) struct WireEvent {
	pub r#type: SmolStr,
	pub data: WireEventData,
}

#[derive(Deserialize)]
pub(crate) struct WireEventData {
	pub object: WireEventObject,
}

#[derive(Deserialize)]
pub(crate) struct WireEventObject {
	pub id: SmolStr,
	/// What a refund is of.
	#[serde(default)]
	pub payment_intent: Option<Linked<WireId>>,
	/// What a price is of.
	#[serde(default)]
	pub product: Option<Linked<WireId>>,
}

/// A [webhook endpoint](https://docs.stripe.com/api/webhook_endpoints/object).
#[derive(Deserialize)]
pub(crate) struct WireWebhookEndpoint {
	pub id: SmolStr,
	pub url: SmolStr,
	/// Answered as it is made and never again.
	#[serde(default)]
	pub secret: Option<SmolStr>,
}

impl WireItem for WireWebhookEndpoint {
	fn id(&self) -> &SmolStr { &self.id }
}
