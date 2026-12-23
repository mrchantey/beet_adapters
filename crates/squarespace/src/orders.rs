//! The [orders](https://developers.squarespace.com/commerce-apis/orders-overview)
//! of a [`SquarespaceClient`]. A donation is no order, and is a payment alone.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOrder {
	id: SmolStr,
	order_number: Option<SmolStr>,
	created_on: WireTime,
	modified_on: WireTime,
	fulfillment_status: SmolStr,
	payment_state: SmolStr,
	grand_total: WireMoney,
	refunded_total: Option<WireMoney>,
	customer_id: Option<SmolStr>,
	customer_email: Option<SmolStr>,
	billing_address: Option<WireBilling>,
	line_items: Option<Vec<WireLine>>,
	testmode: Option<bool>,
}

/// An order as a feed reads it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireChangedOrder {
	pub id: SmolStr,
	pub modified_on: WireTime,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireBilling {
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLine {
	#[serde(default)]
	line_item_type: SmolStr,
	product_id: Option<SmolStr>,
	product_name: Option<SmolStr>,
	/// Left out of what is downloaded, and of what was sold before it was
	/// kept.
	variant_id: Option<SmolStr>,
	variant_options: Option<Vec<WireOption>>,
	quantity: Decimal,
}

#[derive(Deserialize)]
struct WireOption {
	value: Option<SmolStr>,
}

impl WireBilling {
	fn name(self) -> Option<SmolStr> {
		let names = [self.first_name, self.last_name]
			.into_iter()
			.filter_map(WireText::read)
			.collect::<Vec<_>>();
		WireText::read(Some(names.join(" ").into()))
	}
}

impl WireLine {
	/// What the catalog calls it, a download being its own variant there.
	fn variant(&self) -> Option<&SmolStr> {
		let is_download = ["DIGITAL", "DOWNLOAD"]
			.iter()
			.any(|kind| self.line_item_type.contains(kind));
		self.variant_id
			.as_ref()
			.or(self.product_id.as_ref().filter(|_| is_download))
	}

	fn read(self) -> Result<OrderLine> {
		let variant = self.variant().map(|id| VariantId::parse(id));
		let options = self
			.variant_options
			.unwrap_or_default()
			.into_iter()
			.filter_map(|option| WireText::read(option.value))
			.collect::<Vec<_>>()
			.join(", ");
		let name = WireText::read(self.product_name)
			.unwrap_or_else(|| self.line_item_type.clone());
		OrderLine {
			name: match options.is_empty() {
				true => name,
				false => format!("{name} - {options}").into(),
			},
			variant: variant.transpose()?,
			quantity: self.quantity,
		}
		.xok()
	}
}

impl WireOrder {
	fn status(&self) -> OrderStatus {
		match self.fulfillment_status.as_str() {
			"PENDING" => OrderStatus::Open,
			"FULFILLED" => OrderStatus::Completed,
			"CANCELED" => OrderStatus::Canceled,
			status => OrderStatus::Unknown(status.into()),
		}
	}

	/// By its [payment state](https://developers.squarespace.com/commerce-apis/orders-overview#payment-state),
	/// which is the same for all of it refunded and for any.
	fn payment(&self, total: Money, refunded: Money) -> OrderPayment {
		match self.payment_state.as_str() {
			"NOT_CHARGED" if total.minor_units() == 0 => OrderPayment::Paid,
			"NOT_CHARGED" => OrderPayment::Unpaid,
			"AUTHORIZED" | "PENDING" => OrderPayment::Pending,
			"PARTIALLY_PAID" => OrderPayment::PartlyPaid,
			"FAILED" => OrderPayment::Failed,
			"PAID" | "REFUNDED" | "REFUND_PENDING" | "REFUND_FAILED" => {
				match refunded.minor_units() {
					0 => OrderPayment::Paid,
					some if some < total.minor_units() => {
						OrderPayment::PartlyRefunded
					}
					_ => OrderPayment::Refunded,
				}
			}
			state => OrderPayment::Unknown(state.into()),
		}
	}

	fn read(self) -> Result<Order> {
		let total = self.grand_total.read()?;
		let refunded = WireMoney::read_or_none(
			self.refunded_total.as_ref(),
			total.currency(),
		)?;
		Order {
			id: OrderId::parse(&self.id)?,
			number: self.order_number.clone().unwrap_or(self.id.clone()),
			created: self.created_on.0,
			changed: self.modified_on.0,
			status: self.status(),
			payment: self.payment(total, refunded),
			total,
			buyer: Buyer {
				contact: WireText::read(self.customer_id)
					.map(|id| ContactId::parse(&id))
					.transpose()?,
				name: self.billing_address.and_then(WireBilling::name),
				email: WireText::read(self.customer_email),
			},
			is_test: self.testmode.unwrap_or_default(),
			lines: self
				.line_items
				.unwrap_or_default()
				.into_iter()
				.map(WireLine::read)
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

impl SquarespaceClient {
	const ORDERS: &'static str = "1.0/commerce/orders";

	/// Orders in every state, where five are left out unless asked for.
	pub(crate) fn orders() -> Listing {
		Listing::new("list orders", Self::ORDERS).with(
			"paymentStates",
			"NOT_CHARGED,AUTHORIZED,PAID,REFUNDED,PENDING,FAILED,\
			 REFUND_PENDING,REFUND_FAILED,PARTIALLY_PAID",
		)
	}
}

impl OrderProvider for SquarespaceClient {
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = Self::orders().changed(changed.since, changed.until);
			let Paged { items, next } =
				this.page::<WireOrder>(&listing, page.as_ref()).await?;
			Paged {
				items: items
					.into_iter()
					.filter(|order| {
						order.modified_on.0 >= changed.since
							&& order.modified_on.0 < changed.until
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
		Box::pin(async move {
			this.find::<WireOrder>("get order", Self::ORDERS, order.as_str())
				.await?
				.map(WireOrder::read)
				.transpose()
		})
	}
}
