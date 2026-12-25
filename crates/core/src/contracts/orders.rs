//! Orders: what was bought, by whom, and how much of it is paid.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct OrderId;
}

/// The orders one shop took.
pub trait OrderProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: OrderAbility) -> Option<&'static str>;

	/// Orders changed in a range. Errors where the range begins before what the
	/// account can reach. A vendor that hides orders by age, ie Shopify's past
	/// 60 days, leaves out an old one changed lately, which
	/// [`OrderAbility::WholeHistory`] says.
	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>>;
	fn get(&self, order: OrderId) -> Reply<Option<Order>>;
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum OrderAbility {
	/// An order says what was bought.
	Lines,
	/// Orders of any age.
	WholeHistory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Order {
	pub id: OrderId,
	/// What the buyer and seller call it, ie `#1001`.
	pub number: SmolStr,
	pub created: Timestamp,
	pub changed: Timestamp,
	pub status: OrderStatus,
	pub payment: OrderPayment,
	/// Before any refund.
	pub total: Money,
	pub buyer: Buyer,
	/// Marked a test by the vendor.
	pub is_test: bool,
	/// Empty where the product lacks [`OrderAbility::Lines`].
	pub lines: Vec<OrderLine>,
}

/// `Unplaced` is a draft or an abandoned checkout, answered only where the
/// vendor's own list of orders holds them. `Completed` needs nothing more of the
/// business, ie closed at Shopify.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum OrderStatus {
	Unplaced,
	Open,
	Completed,
	Canceled,
	Unknown(SmolStr),
}

/// `Paid` also when free.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum OrderPayment {
	Unpaid,
	Pending,
	PartlyPaid,
	Paid,
	PartlyRefunded,
	Refunded,
	Failed,
	Unknown(SmolStr),
}

/// Who paid, as far as the account may see.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Buyer {
	pub contact: Option<ContactId>,
	pub name: Option<SmolStr>,
	pub email: Option<SmolStr>,
}

/// `variant` is `None` outside the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct OrderLine {
	pub name: SmolStr,
	pub variant: Option<VariantId>,
	pub quantity: Decimal,
}

contract_handle! {
	/// The orders of the product it was landed by.
	pub struct Orders(OrderProvider, OrderAbility);
	fn list(changed: TimeRange, page: Option<PageCursor>) -> Paged<Order>;
	fn get(order: OrderId) -> Option<Order>;
}

impl Contract for Orders {
	const PREFIX: &'static str = "orders";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<OrdersList>("orders/list"),
			Verb::read::<OrdersGet>("orders/get"),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The orders changed in a range, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn OrdersList(
	/// Changed at or after this, ie `2026-07-01`.
	#[param]
	since: PrecisionDate,
	/// Changed before this (default now).
	#[param]
	until: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let orders = Orders::of(&cx.caller)
		.await?
		.list(time_range(since, until)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &orders)
}

/// One order, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn OrdersGet(
	/// The order's id.
	#[param(path)]
	order: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let order = Orders::of(&cx.caller)
		.await?
		.get(OrderId::parse(&order)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &order)
}

/// The range a verb's `--since` and `--until` name, a day meaning its start.
pub(super) fn time_range(
	since: PrecisionDate,
	until: Option<PrecisionDate>,
) -> Result<TimeRange> {
	let range = TimeRange {
		since: since.timestamp()?,
		until: match until {
			Some(until) => until.timestamp()?,
			None => Timestamp::now(),
		},
	};
	if range.until <= range.since {
		bevybail!("a range ends after it begins: `--until` is excluded");
	}
	Ok(range)
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn ranges_begin_at_the_start_of_a_day() {
		let date = |text: &str| PrecisionDate::parse(text).unwrap();
		let range =
			time_range(date("2026-07-01"), Some(date("2026-07-02"))).unwrap();
		(range.until.secs() - range.since.secs()).xpect_eq(24 * 60 * 60);
		time_range(date("2026-07-01"), Some(date("2026-07-01"))).xpect_err();
	}
}
