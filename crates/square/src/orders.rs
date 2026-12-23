//! The [orders](https://developer.squareup.com/reference/square/orders-api) of
//! a [`SquareClient`], a return being
//! [an order of its own](https://developer.squareup.com/docs/orders-api/order-returns-exchanges).
use crate::payments::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;
use serde_json::json;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireOrder {
	id: SmolStr,
	location_id: SmolStr,
	created_at: WireTime,
	updated_at: WireTime,
	state: SmolStr,
	reference_id: Option<SmolStr>,
	ticket_name: Option<SmolStr>,
	customer_id: Option<SmolStr>,
	total_money: WireMoney,
	net_amount_due_money: Option<WireMoney>,
	#[serde(default)]
	line_items: Vec<WireLine>,
	/// Each a payment.
	#[serde(default)]
	pub tenders: Vec<WireTender>,
	/// What was returned here, of this order or another.
	#[serde(default)]
	returns: Vec<IgnoredAny>,
	#[serde(default)]
	fulfillments: Vec<WireFulfillment>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireLine {
	name: Option<SmolStr>,
	variation_name: Option<SmolStr>,
	quantity: SmolStr,
	catalog_object_id: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTender {
	pub id: SmolStr,
	#[serde(default)]
	amount_money: Option<WireMoney>,
	#[serde(default)]
	card_details: Option<WireTenderCard>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireTenderCard {
	status: Option<SmolStr>,
}

/// Whoever it is handed to, by the way it reaches them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct WireFulfillment {
	pickup_details: Option<WireHanding>,
	shipment_details: Option<WireHanding>,
	delivery_details: Option<WireHanding>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct WireHanding {
	recipient: Option<WireRecipient>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct WireRecipient {
	display_name: Option<SmolStr>,
	email_address: Option<SmolStr>,
}

impl WireTender {
	fn is(&self, status: &str) -> bool {
		self.card_details
			.as_ref()
			.and_then(|card| card.status.as_deref())
			== Some(status)
	}
}

impl WireLine {
	fn read(self) -> Result<OrderLine> {
		let name = match (self.name, self.variation_name) {
			(Some(name), Some(variation)) if !variation.is_empty() => {
				format!("{name} - {variation}").into()
			}
			(Some(name), _) => name,
			// an amount rung up at a till
			(None, _) => "Custom amount".into(),
		};
		OrderLine {
			name,
			variant: self
				.catalog_object_id
				.as_deref()
				.map(VariantId::parse)
				.transpose()?,
			quantity: Decimal::parse(&self.quantity)?,
		}
		.xok()
	}
}

impl WireOrder {
	/// Where its money is, `refunded` of it having been given back.
	fn payment(&self, refunded: i64) -> OrderPayment {
		// 1. nothing to pay
		if self.total_money.amount == 0 {
			let is_return =
				!self.returns.is_empty() && self.line_items.is_empty();
			return match is_return {
				true => OrderPayment::Refunded,
				false => OrderPayment::Paid,
			};
		}
		// 2. what still stands of what was tendered
		let standing = self
			.tenders
			.iter()
			.filter(|tender| !tender.is("VOIDED") && !tender.is("FAILED"))
			.collect::<Vec<_>>();
		let tendered = standing
			.iter()
			.filter_map(|tender| tender.amount_money.as_ref())
			.map(|money| money.amount)
			.sum::<i64>();
		let due = self
			.net_amount_due_money
			.as_ref()
			.map(|money| money.amount)
			.unwrap_or(self.total_money.amount - tendered);
		match standing.as_slice() {
			[] if self.tenders.iter().any(|tender| tender.is("FAILED")) => {
				OrderPayment::Failed
			}
			[] => OrderPayment::Unpaid,
			_ if refunded > 0 && refunded >= tendered => OrderPayment::Refunded,
			_ if refunded > 0 => OrderPayment::PartlyRefunded,
			standing
				if standing.iter().any(|tender| tender.is("AUTHORIZED")) =>
			{
				OrderPayment::Pending
			}
			_ if due > 0 => OrderPayment::PartlyPaid,
			_ => OrderPayment::Paid,
		}
	}

	fn read(self, refunded: i64) -> Result<Order> {
		let recipient = self
			.fulfillments
			.iter()
			.flat_map(|way| {
				[
					&way.pickup_details,
					&way.shipment_details,
					&way.delivery_details,
				]
			})
			.flatten()
			.find_map(|handing| handing.recipient.clone())
			.unwrap_or_default();
		Order {
			id: OrderId::parse(&self.id)?,
			// Square has none, so what the seller calls it
			number: [&self.reference_id, &self.ticket_name]
				.into_iter()
				.flatten()
				.find(|name| !name.is_empty())
				.unwrap_or(&self.id)
				.clone(),
			created: self.created_at.0,
			changed: self.updated_at.0,
			status: match self.state.as_str() {
				"DRAFT" => OrderStatus::Unplaced,
				"OPEN" => OrderStatus::Open,
				"COMPLETED" => OrderStatus::Completed,
				"CANCELED" => OrderStatus::Canceled,
				_ => OrderStatus::Unknown(self.state.clone()),
			},
			payment: self.payment(refunded),
			total: self.total_money.read()?,
			buyer: Buyer {
				contact: self
					.customer_id
					.as_deref()
					.map(ContactId::parse)
					.transpose()?,
				name: recipient.display_name,
				email: recipient.email_address,
			},
			// said of the client, which alone knows
			is_test: false,
			lines: self
				.line_items
				.into_iter()
				.map(WireLine::read)
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl SquareClient {
	/// The order `id` of this location.
	pub(crate) async fn find_order(
		&self,
		id: &str,
	) -> Result<Option<WireOrder>> {
		self.find::<WireOne<WireOrder>>("get order", "v2/orders", id)
			.await?
			.map(|found| found.item)
			.filter(|order| self.is_here(Some(&order.location_id)))
			.xok()
	}

	fn read_order(&self, order: WireOrder, refunded: i64) -> Result<Order> {
		Order {
			is_test: self.is_sandbox,
			..order.read(refunded)?
		}
		.xok()
	}

	/// How much was given back of each payment made since `since`, an order
	/// itself saying nothing of it.
	async fn refunds_since(
		&self,
		since: Timestamp,
	) -> Result<HashMap<SmolStr, i64>> {
		let listing = Listing::get("list refunds", Self::REFUNDS)
			.with("location_id", &self.location)
			.with("begin_time", since.format_iso8601())
			.with("sort_order", "ASC")
			.with("limit", 100);
		let mut refunded = HashMap::<SmolStr, i64>::default();
		for refund in self.all::<WireRefund>(&listing).await? {
			let given = refund.given();
			if let Some(payment) = refund.payment_id {
				*refunded.entry(payment).or_default() += given;
			}
		}
		refunded.xok()
	}
}

impl OrderProvider for SquareClient {
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. by when each was changed, the first first
			let listing = Listing::search(
				"list orders",
				"v2/orders/search",
				json!({
					"location_ids": [this.location],
					"limit": 100,
					"query": {
						"filter": { "date_time_filter": { "updated_at": {
							"start_at": changed.since.format_iso8601(),
							"end_at": changed.until.format_iso8601(),
						}}},
						"sort": {
							"sort_field": "UPDATED_AT",
							"sort_order": "ASC",
						},
					},
				}),
			);
			let Paged { mut items, next } =
				this.page::<WireOrder>(&listing, page.as_ref()).await?;
			items.retain(|order| changed.contains(order.updated_at.0));
			// 2. what was given back of any that were paid
			let oldest = items
				.iter()
				.filter(|order| !order.tenders.is_empty())
				.map(|order| order.created_at.0)
				.min();
			let refunded = match oldest {
				Some(oldest) => this.refunds_since(oldest).await?,
				None => default(),
			};
			let items = items
				.into_iter()
				.map(|order| {
					let refunded = order
						.tenders
						.iter()
						.filter_map(|tender| refunded.get(&tender.id))
						.sum();
					this.read_order(order, refunded)
				})
				.collect::<Result<_>>()?;
			Paged { items, next }.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(order) = this.find_order(order.as_str()).await? else {
				return None.xok();
			};
			let mut refunded = 0;
			for tender in &order.tenders {
				if let Some(payment) = this.find_payment(&tender.id).await? {
					refunded += this.refunded(&payment).await?;
				}
			}
			this.read_order(order, refunded)?.xsome().xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::Value as Json;

	fn order(rest: Json) -> WireOrder {
		let mut order = json!({
			"id": "ORDER",
			"location_id": "HERE",
			"created_at": "2026-12-01T00:00:00Z",
			"updated_at": "2026-12-01T00:00:00Z",
			"state": "OPEN",
			"total_money": { "amount": 1_000, "currency": "USD" },
		});
		order
			.as_object_mut()
			.unwrap()
			.extend(rest.as_object().unwrap().clone());
		serde_json::from_value(order).unwrap()
	}

	fn tender(amount: i64, status: &str) -> Json {
		json!({
			"id": "PAYMENT",
			"type": "CARD",
			"amount_money": { "amount": amount, "currency": "USD" },
			"card_details": { "status": status },
		})
	}

	#[beet::test]
	fn says_where_the_money_is() {
		let nothing = json!({ "amount": 0, "currency": "USD" });
		for (rest, refunded, payment) in [
			(json!({}), 0, OrderPayment::Unpaid),
			(
				json!({ "tenders": [tender(1_000, "AUTHORIZED")] }),
				0,
				OrderPayment::Pending,
			),
			(
				json!({ "tenders": [tender(400, "CAPTURED")] }),
				0,
				OrderPayment::PartlyPaid,
			),
			(
				json!({ "tenders": [tender(1_000, "CAPTURED")] }),
				0,
				OrderPayment::Paid,
			),
			(
				json!({ "tenders": [tender(1_000, "CAPTURED")] }),
				400,
				OrderPayment::PartlyRefunded,
			),
			(
				json!({ "tenders": [tender(1_000, "CAPTURED")] }),
				1_000,
				OrderPayment::Refunded,
			),
			(
				json!({ "tenders": [tender(1_000, "VOIDED")] }),
				0,
				OrderPayment::Unpaid,
			),
			(
				json!({ "tenders": [tender(1_000, "FAILED")] }),
				0,
				OrderPayment::Failed,
			),
			(json!({ "total_money": nothing }), 0, OrderPayment::Paid),
			(
				json!({ "total_money": nothing, "returns": [{}] }),
				0,
				OrderPayment::Refunded,
			),
		] {
			order(rest).payment(refunded).xpect_eq(payment);
		}
	}

	/// By what the seller calls it, and by its id where they call it nothing.
	#[beet::test]
	fn numbers_an_order() {
		let number = |rest: Json| order(rest).read(0).unwrap().number;
		number(json!({ "ticket_name": "Table 4" })).xpect_eq("Table 4");
		number(json!({ "ticket_name": "Table 4", "reference_id": "A-12" }))
			.xpect_eq("A-12");
		number(json!({})).xpect_eq("ORDER");
	}
}
