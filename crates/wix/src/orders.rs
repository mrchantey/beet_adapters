//! The [orders](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/introduction)
//! of a [`WixClient`], whatever on the site they were made by.
use crate::catalog::*;
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOrder {
	pub id: SmolStr,
	number: Option<Json>,
	created_date: WireTime,
	pub updated_date: WireTime,
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	payment_status: SmolStr,
	#[serde(default)]
	fulfillment_status: SmolStr,
	currency: SmolStr,
	price_summary: WireSummary,
	buyer_info: Option<WireBuyer>,
	billing_info: Option<WireBilling>,
	#[serde(default)]
	line_items: Vec<WireLine>,
	#[serde(default)]
	archived: bool,
	/// Made by the site's owner to try it out.
	#[serde(default)]
	demo: bool,
}

#[derive(Deserialize)]
struct WireSummary {
	total: WireAmount,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireBuyer {
	contact_id: Option<SmolStr>,
	email: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireBilling {
	contact_details: Option<WireDetails>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDetails {
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLine {
	product_name: Option<WireName>,
	catalog_reference: Option<WireReference>,
	quantity: Option<Decimal>,
	/// As it was entered where it is no whole number, ie metres of cloth.
	decimal_quantity: Option<WireQuantity>,
}

#[derive(Deserialize)]
struct WireName {
	original: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireQuantity {
	value: Decimal,
}

/// What a line is of, in the catalog of the app that sold it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireReference {
	catalog_item_id: Option<SmolStr>,
	app_id: Option<SmolStr>,
	#[serde(default)]
	options: Json,
}

impl WireReference {
	/// The id of [Wix Stores](https://dev.wix.com/docs/api-reference/articles/work-with-wix-apis/platform/about-apps-created-by-wix),
	/// a booking or a ticket being no product of [`Catalog`]'s.
	const STORES: &'static str = "215238eb-22a5-4c36-9e7b-e7c08025e04e";

	/// What the catalog calls it, `None` where that is not said.
	fn variant(&self) -> Result<Option<VariantId>> {
		let product = self
			.catalog_item_id
			.as_deref()
			.filter(|_| self.app_id.as_deref() == Some(Self::STORES));
		let variant = self.options["variantId"].as_str();
		let is_chosen = self
			.options
			.get("options")
			.and_then(Json::as_object)
			.is_some_and(|chosen| !chosen.is_empty());
		match (product, variant) {
			// choices, and nothing to say which variant they are
			(None, _) => None.xok(),
			(Some(_), None) if is_chosen => None.xok(),
			(Some(product), variant) => {
				WixVariant::id(product, variant, false).map(Some)
			}
		}
	}

	/// What was chosen, in the order it is said.
	fn choices(&self) -> Vec<SmolStr> {
		self.options
			.get("options")
			.and_then(Json::as_object)
			.into_iter()
			.flatten()
			.filter_map(|(_, choice)| choice.as_str())
			.filter(|choice| !choice.is_empty())
			.map(SmolStr::from)
			.collect()
	}
}

impl WireLine {
	fn read(self) -> Result<OrderLine> {
		let reference = self.catalog_reference.as_ref();
		let name =
			WireText::read(self.product_name.and_then(|name| name.original))
				.or_else(|| reference?.catalog_item_id.clone())
				.unwrap_or_else(|| "a line with no name".into());
		let choices = reference
			.map(WireReference::choices)
			.unwrap_or_default()
			.join(", ");
		OrderLine {
			name: match choices.is_empty() {
				true => name,
				false => format!("{name} - {choices}").into(),
			},
			variant: reference
				.map(WireReference::variant)
				.transpose()?
				.flatten(),
			quantity: match (self.decimal_quantity, self.quantity) {
				(Some(quantity), _) => quantity.value,
				(None, Some(quantity)) => quantity,
				(None, None) => Decimal::parse("1")?,
			},
		}
		.xok()
	}
}

impl WireOrder {
	/// Its [status](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/orders/order-object),
	/// one with nothing left to do being fulfilled or put away.
	fn status(&self) -> OrderStatus {
		match self.status.as_str() {
			"APPROVED"
				if self.archived || self.fulfillment_status == "FULFILLED" =>
			{
				OrderStatus::Completed
			}
			"APPROVED" => OrderStatus::Open,
			"CANCELED" | "REJECTED" => OrderStatus::Canceled,
			// its buyer has not finished paying
			"INITIALIZED" | "PENDING" => OrderStatus::Unplaced,
			status => OrderStatus::Unknown(status.into()),
		}
	}

	fn payment(&self, total: Money) -> OrderPayment {
		match self.payment_status.as_str() {
			"NOT_PAID" if total.minor_units() == 0 => OrderPayment::Paid,
			"NOT_PAID" => OrderPayment::Unpaid,
			"PENDING" | "PENDING_MERCHANT" => OrderPayment::Pending,
			"PARTIALLY_PAID" => OrderPayment::PartlyPaid,
			"PAID" => OrderPayment::Paid,
			"PARTIALLY_REFUNDED" => OrderPayment::PartlyRefunded,
			"FULLY_REFUNDED" => OrderPayment::Refunded,
			"CANCELED" | "DECLINED" => OrderPayment::Failed,
			status => OrderPayment::Unknown(status.into()),
		}
	}

	pub fn read(self) -> Result<Order> {
		let total = self
			.price_summary
			.total
			.read(Currency::parse(&self.currency)?)?;
		let (contact, email) = match &self.buyer_info {
			Some(buyer) => (buyer.contact_id.clone(), buyer.email.clone()),
			None => (None, None),
		};
		let names = self
			.billing_info
			.as_ref()
			.and_then(|billing| billing.contact_details.as_ref())
			.map(|details| {
				[details.first_name.clone(), details.last_name.clone()]
					.into_iter()
					.filter_map(WireText::read)
					.collect::<Vec<_>>()
					.join(" ")
			});
		Order {
			id: OrderId::parse(&self.id)?,
			number: match &self.number {
				Some(Json::Number(number)) => number.to_string().into(),
				Some(Json::String(number)) => number.into(),
				_ => self.id.clone(),
			},
			created: self.created_date.0,
			changed: self.updated_date.0,
			status: self.status(),
			payment: self.payment(total),
			total,
			buyer: Buyer {
				contact: WireText::read(contact)
					.map(|id| ContactId::parse(&id))
					.transpose()?,
				name: WireText::read(names.map(SmolStr::from)),
				email: WireText::read(email),
			},
			is_test: self.demo,
			lines: self
				.line_items
				.into_iter()
				.map(WireLine::read)
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl WixClient {
	/// Orders changed in a range, by
	/// [Search Orders](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/orders/search-orders),
	/// in each state it gives, two of which are left out unless asked for.
	pub(crate) fn orders(
		since: Option<Timestamp>,
		until: Option<Timestamp>,
	) -> Listing {
		let changed = [("$gte", since), ("$lt", until)]
			.into_iter()
			.filter_map(|(is, time)| {
				let time = time?.format_iso8601();
				Some(json!({ "updatedDate": { is: time } }))
			})
			.collect::<Vec<_>>();
		let listing =
			Listing::new("list orders", "ecom/v1/orders/search", "updatedDate")
				.within("search")
				.matching(
					"status",
					json!({ "$in": [
						"APPROVED", "CANCELED", "PENDING", "REJECTED",
					] }),
				);
		match changed.is_empty() {
			true => listing,
			false => listing.matching("$and", changed),
		}
	}

	pub(crate) async fn find_order(
		&self,
		order: &str,
	) -> Result<Option<Order>> {
		#[derive(Deserialize)]
		struct WireOne {
			order: WireOrder,
		}
		self.find::<WireOne>("get order", "ecom/v1/orders", order, &[])
			.await?
			.map(|found| found.order.read())
			.transpose()
	}
}

impl OrderProvider for WixClient {
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let listing =
				Self::orders(Some(changed.since), Some(changed.until));
			let Paged { items, next } =
				this.page::<WireOrder>(&listing, page.as_ref()).await?;
			Paged {
				items: items
					.into_iter()
					.filter(|order| {
						order.updated_date.0 >= changed.since
							&& order.updated_date.0 < changed.until
					})
					.map(WireOrder::read)
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move { this.find_order(order.as_str()).await })
	}
}
