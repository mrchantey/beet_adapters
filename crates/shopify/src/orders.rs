//! The orders of a [`ShopifyClient`], by
//! [`orders`](https://shopify.dev/docs/api/admin-graphql/2026-10/queries/orders).
use crate::documents;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
struct WireOrders {
	orders: Connection<WireOrder>,
}

#[derive(Deserialize)]
struct WireOneOrder {
	order: Option<WireOrder>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOrder {
	id: SmolStr,
	name: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	created_at: Timestamp,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	updated_at: Timestamp,
	/// When, for one that was.
	cancelled_at: Option<SmolStr>,
	closed_at: Option<SmolStr>,
	test: bool,
	display_financial_status: Option<SmolStr>,
	total_price_set: WireMoneyBag,
	#[serde(flatten)]
	buyer: WireBuyer,
	line_items: Connection<WireLine>,
}

/// Who bought, as far as the app is approved to see.
#[derive(Clone, Deserialize)]
pub(crate) struct WireBuyer {
	email: Option<SmolStr>,
	customer: Option<WireOrderCustomer>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOrderCustomer {
	id: SmolStr,
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireLine {
	name: SmolStr,
	quantity: i64,
	variant: Option<WireId>,
}

#[derive(Deserialize)]
struct WireLines {
	order: Option<WireOrderLines>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOrderLines {
	line_items: Connection<WireLine>,
}

impl WireBuyer {
	/// What an app without `read_customers`, or not approved for a customer's
	/// details, is refused: nobody writes a buyer back, so who is hidden reads
	/// as unknown.
	pub const MAY_HIDE: [&'static str; 4] =
		["customer", "email", "firstName", "lastName"];

	pub fn read(self) -> Result<Buyer> {
		let customer = self.customer.as_ref();
		let name = customer
			.map(|customer| {
				[&customer.first_name, &customer.last_name]
					.into_iter()
					.flatten()
					.filter(|name| !name.is_empty())
					.map(SmolStr::as_str)
					.collect::<Vec<_>>()
					.join(" ")
			})
			.filter(|name| !name.is_empty());
		Buyer {
			contact: customer
				.map(|customer| ContactId::parse(&Gid::read(&customer.id)?))
				.transpose()?,
			name: name.map(SmolStr::from),
			email: self.email.filter(|email| !email.is_empty()),
		}
		.xok()
	}
}

impl WireOrder {
	fn read(self) -> Result<Order> {
		Order {
			id: OrderId::parse(&Gid::read(&self.id)?)?,
			number: self.name,
			created: self.created_at,
			changed: self.updated_at,
			status: match (self.cancelled_at, self.closed_at) {
				(Some(_), _) => OrderStatus::Canceled,
				(None, Some(_)) => OrderStatus::Completed,
				(None, None) => OrderStatus::Open,
			},
			payment: match self.display_financial_status.as_deref() {
				// nothing was to be paid, or what was held was let go
				None | Some("VOIDED") => OrderPayment::Unpaid,
				Some("AUTHORIZED" | "PENDING") => OrderPayment::Pending,
				Some("PARTIALLY_PAID") => OrderPayment::PartlyPaid,
				Some("PAID") => OrderPayment::Paid,
				Some("PARTIALLY_REFUNDED") => OrderPayment::PartlyRefunded,
				Some("REFUNDED") => OrderPayment::Refunded,
				Some("EXPIRED") => OrderPayment::Failed,
				Some(status) => OrderPayment::Unknown(status.into()),
			},
			total: self.total_price_set.read()?,
			buyer: self.buyer.read()?,
			is_test: self.test,
			lines: self
				.line_items
				.nodes
				.into_iter()
				.map(|line| {
					OrderLine {
						name: line.name,
						variant: line
							.variant
							.map(|variant| {
								VariantId::parse(&Gid::read(&variant.id)?)
							})
							.transpose()?,
						quantity: Decimal::parse(&line.quantity.to_string())?,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl ShopifyClient {
	/// How long ago an order may be made for an app without
	/// [`EVERY_ORDER`](Self::EVERY_ORDER) to read it.
	const REACH: Duration = Duration::from_secs(60 * 24 * 60 * 60);
	/// The scope that reaches the rest, which Shopify grants an app on request.
	pub(crate) const EVERY_ORDER: &'static str = "read_all_orders";

	/// Fields of an order an app may be refused alone.
	fn may_hide() -> Vec<&'static str> {
		// a line's variant is a product's, which an app may not read
		WireBuyer::MAY_HIDE.into_iter().chain(["variant"]).collect()
	}

	/// `order` with every line it has.
	async fn read_order(&self, mut order: WireOrder) -> Result<Order> {
		let mut page = core::mem::take(&mut order.line_items.page_info).next();
		while let Some(after) = page {
			let answer = self
				.graph
				.read_hiding::<WireLines>(
					documents::LIST_LINES,
					value!({
						"id": order.id.as_str(),
						"after": after.as_str(),
					}),
					&Self::may_hide(),
				)
				.await?;
			// removed since its page was read
			let Some(more) = answer.order else {
				break;
			};
			order.line_items.nodes.extend(more.line_items.nodes);
			page = more.line_items.page_info.next();
		}
		order.read()
	}

	/// Error where a range from `since` holds orders the app was not granted.
	async fn check_reach(&self, since: Timestamp) -> Result {
		let reaches = Timestamp::now() - Self::REACH;
		if since >= reaches {
			return OK;
		}
		let every = ScopeNeed {
			used_by: "orders/list",
			any_of: vec![ScopeSet::parse(Self::EVERY_ORDER)],
		};
		match self.account.require(&every).await {
			Err(err)
				if matches!(
					err.downcast_ref::<VendorAccountError>(),
					Some(VendorAccountError::ScopeMissing { .. })
				) =>
			{
				Err(CommerceError::HistoryLimit { reaches }.into())
			}
			answer => answer,
		}
	}
}

impl OrderProvider for ShopifyClient {
	/// An app without `read_all_orders` is told so by the answer.
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			this.check_reach(changed.since).await?;
			let orders = this
				.graph
				.read_hiding::<WireOrders>(
					documents::LIST_ORDERS,
					value!({
						"query": format!(
							"{} {}",
							ShopifyQuery::since(changed.since),
							ShopifyQuery::until(changed.until),
						),
						"after": PageInfo::after(page.as_ref()),
					}),
					&Self::may_hide(),
				)
				.await?
				.orders;
			let next = orders.page_info.next();
			let read = orders
				.nodes
				.into_iter()
				// the search knows whole seconds alone
				.filter(|order| {
					(changed.since..changed.until).contains(&order.updated_at)
				})
				.map(|order| this.read_order(order));
			Paged {
				items: async_ext::try_join_all_bounded(3, read).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let answer = this
				.graph
				.read_hiding::<WireOneOrder>(
					documents::GET_ORDER,
					value!({ "id": Gid::write("Order", order) }),
					&Self::may_hide(),
				)
				.await?;
			match answer.order {
				Some(order) => this.read_order(order).await?.xsome().xok(),
				None => None.xok(),
			}
		})
	}
}
