//! The orders of a [`WooCommerceShop`], by
//! [`orders`](https://developer.woocommerce.com/docs/apis/rest-api/v3/orders).
use crate::listing::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An order, which holds how it was paid and what was given back of it.
#[derive(Deserialize)]
pub(crate) struct WireOrder {
	pub id: u64,
	number: SmolStr,
	pub status: SmolStr,
	currency: SmolStr,
	pub date_created_gmt: WireTime,
	pub date_modified_gmt: WireTime,
	/// When, for one that was.
	date_paid_gmt: Option<WireTime>,
	total: SmolStr,
	/// Zero for a guest.
	customer_id: u64,
	billing: WireBilling,
	pub payment_method: SmolStr,
	line_items: Vec<WireLine>,
	refunds: Vec<WireOrderRefund>,
}

#[derive(Deserialize)]
struct WireBilling {
	#[serde(default)]
	first_name: SmolStr,
	#[serde(default)]
	last_name: SmolStr,
	/// Null or empty where nobody gave one.
	#[serde(default)]
	email: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireLine {
	name: SmolStr,
	/// Zero once the product is gone.
	product_id: u64,
	/// Zero for a product without variations.
	variation_id: u64,
	quantity: Decimal,
}

/// Its total below zero.
#[derive(Deserialize)]
struct WireOrderRefund {
	id: u64,
	total: SmolStr,
}

impl TimedRow for WireOrder {
	fn id(&self) -> u64 { self.id }
	fn time(&self, by: ListTime) -> Timestamp {
		match by {
			ListTime::Created => self.date_created_gmt.0,
			ListTime::Changed => self.date_modified_gmt.0,
		}
	}
}

impl WireOrder {
	/// The fields above, by its
	/// [`_fields`](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/#_fields).
	const FIELDS: &'static str = "id,number,status,currency,date_created_gmt,\
		date_modified_gmt,date_paid_gmt,total,customer_id,billing,\
		payment_method,line_items,refunds";

	pub fn currency(&self) -> Result<Currency> {
		Currency::parse(&self.currency)
	}

	pub fn total(&self) -> Result<Money> {
		WireMoney::read(&self.total, self.currency()?)
	}

	/// What was given back, by its gateway or by hand.
	pub fn refunded(&self) -> Result<Money> {
		let currency = self.currency()?;
		self.refunds.iter().try_fold(
			Money::from_minor_units(0, currency),
			|sum, refund| {
				sum.checked_sub(WireMoney::read(&refund.total, currency)?)
			},
		)
	}

	/// The id of each refund the shop still holds.
	pub fn refund_ids(&self) -> Vec<SmolStr> {
		self.refunds
			.iter()
			.map(|refund| refund.id.to_string().into())
			.collect()
	}

	pub fn is_paid(&self) -> bool { self.date_paid_gmt.is_some() }

	/// Whether it is a cart nobody placed yet, by the statuses
	/// [webhooks](https://woocommerce.github.io/code-reference/classes/WC-Webhook.html)
	/// keep quiet of.
	fn is_draft(status: &str) -> bool {
		matches!(status, "checkout-draft" | "auto-draft" | "draft" | "new")
	}

	/// Whether an order was placed and asks to be paid, so has a payment.
	pub fn is_owed(status: &str, total: Decimal) -> bool {
		!Self::is_draft(status) && total.millionths() > 0
	}

	pub fn buyer(&self) -> Result<Buyer> {
		let name = [&self.billing.first_name, &self.billing.last_name]
			.into_iter()
			.filter_map(|name| WireText::read(name))
			.collect::<Vec<_>>()
			.join(" ");
		Buyer {
			contact: WireId::some(self.customer_id)
				.map(|id| ContactId::parse(&id))
				.transpose()?,
			name: (!name.is_empty()).then(|| name.into()),
			email: self.billing.email.as_deref().and_then(WireText::read),
		}
		.xok()
	}

	fn payment(&self) -> Result<OrderPayment> {
		let (total, refunded) =
			(self.total()?.minor_units(), self.refunded()?.minor_units());
		match self.status.as_str() {
			_ if refunded > 0 && refunded >= total => OrderPayment::Refunded,
			_ if refunded > 0 => OrderPayment::PartlyRefunded,
			_ if self.is_paid() || total == 0 => OrderPayment::Paid,
			"failed" => OrderPayment::Failed,
			// a transfer the shop waits for, or money its gateway holds
			"on-hold" => OrderPayment::Pending,
			_ => OrderPayment::Unpaid,
		}
		.xok()
	}

	/// By [what each status means](https://woocommerce.com/document/managing-orders/order-statuses/).
	fn read(self) -> Result<Order> {
		Order {
			id: OrderId::parse(&self.id.to_string())?,
			created: self.date_created_gmt.0,
			changed: self.date_modified_gmt.0,
			status: match self.status.as_str() {
				status if Self::is_draft(status) => OrderStatus::Unplaced,
				"pending" | "processing" | "on-hold" | "failed" => {
					OrderStatus::Open
				}
				"completed" | "refunded" => OrderStatus::Completed,
				"cancelled" | "trash" => OrderStatus::Canceled,
				status => OrderStatus::Unknown(status.into()),
			},
			payment: self.payment()?,
			total: self.total()?,
			buyer: self.buyer()?,
			// it has no word for one, whatever mode its gateway was in
			is_test: false,
			lines: self
				.line_items
				.into_iter()
				.map(|line| {
					OrderLine {
						name: WireText::read(&line.name).unwrap_or_default(),
						variant: WireId::some(line.variation_id)
							.or(WireId::some(line.product_id))
							.map(|id| VariantId::parse(&id))
							.transpose()?,
						quantity: line.quantity,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			number: self.number,
		}
		.xok()
	}
}

impl WooCommerceShop {
	/// The orders whose time is in a range, the latest first, none of them in
	/// the trash.
	pub(crate) async fn orders_by(
		&self,
		by: ListTime,
		range: TimeRange,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireOrder>> {
		self.by_time(
			"list orders",
			Request::get("orders")
				.with_param("_fields", WireOrder::FIELDS)
				.with_param("status", "any")
				.with_param("dp", WireMoney::PLACES),
			by,
			Some(range.since),
			Some(range.until),
			page,
		)
		.await
	}

	/// The order of this id, in the trash or not.
	pub(crate) async fn order(&self, id: &str) -> Result<Option<WireOrder>> {
		let Some(id) = WireId::read(id) else {
			return None.xok();
		};
		let request = Request::get(format!("orders/{id}"))
			.with_param("_fields", WireOrder::FIELDS)
			.with_param("dp", WireMoney::PLACES);
		self.find("get order", request).await
	}
}

impl OrderProvider for WooCommerceShop {
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = this
				.orders_by(ListTime::Changed, changed, page.as_ref())
				.await?;
			Paged {
				items: items
					.into_iter()
					.map(WireOrder::read)
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move {
			this.order(order.as_str())
				.await?
				.map(WireOrder::read)
				.transpose()
		})
	}
}
