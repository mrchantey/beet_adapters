//! The payments of a [`WooCommerceShop`], each the one an order keeps, and
//! their [refunds](https://developer.woocommerce.com/docs/apis/rest-api/v3/order-refunds).
use crate::listing::*;
use crate::orders::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A refund of an order.
#[derive(Deserialize)]
struct WireRefund {
	id: u64,
	amount: SmolStr,
	/// Whether its gateway gave the money back, and not a person by hand.
	refunded_payment: bool,
}

/// What an order was, or is to be, paid by.
#[derive(Deserialize)]
struct WireGateway {
	method_supports: Vec<SmolStr>,
}

impl WireRefund {
	fn read(self, currency: Currency) -> Result<Refund> {
		Refund {
			id: self.id.to_string().into(),
			amount: WireMoney::read(&self.amount, currency)?,
			status: match self.refunded_payment {
				true => RefundStatus::Succeeded,
				false => RefundStatus::Unknown("recorded by hand".into()),
			},
		}
		.xok()
	}
}

impl WireOrder {
	/// The payment it keeps, whose id is its own.
	fn read_payment(&self) -> Result<Option<Payment>> {
		let amount = self.total()?;
		if !Self::is_owed(&self.status, amount.into()) {
			return None.xok();
		}
		let id = self.id.to_string();
		Payment {
			id: PaymentId::parse(&id)?,
			created: self.date_created_gmt.0,
			status: match self.status.as_str() {
				_ if self.is_paid() => PaymentStatus::Paid,
				"failed" => PaymentStatus::Failed,
				"cancelled" | "trash" => PaymentStatus::Canceled,
				_ => PaymentStatus::Pending,
			},
			amount,
			refunded: self.refunded()?,
			buyer: self.buyer()?,
			order: Some(OrderId::parse(&id)?),
			is_test: false,
		}
		.xsome()
		.xok()
	}
}

impl WooCommerceShop {
	/// Error where the gateway `order` was paid by gives nothing back when
	/// asked, by the
	/// [features](https://developer.woocommerce.com/docs/apis/rest-api/v3/payment-gateways)
	/// it says it has.
	async fn check_refunds(&self, order: &WireOrder) -> Result {
		let method = &order.payment_method;
		let is_known = !method.is_empty()
			&& method.chars().all(|char| {
				char.is_ascii_alphanumeric() || matches!(char, '-' | '_')
			});
		let gateway = match is_known {
			true => {
				let request =
					Request::get(format!("payment_gateways/{method}"))
						.with_param("_fields", "id,method_supports");
				self.find::<WireGateway>("read gateway", request).await?
			}
			false => None,
		};
		let gives_back = gateway.is_some_and(|gateway| {
			gateway.method_supports.iter().any(|what| what == "refunds")
		});
		match gives_back {
			true => OK,
			false => Err(Self::failure(
				"refund",
				ApiFailureKind::Invalid,
				format!(
					"nothing was sent: `{method}`, which order {} was paid by, \
					 gives no money back when asked. Give it back by hand, then \
					 record it in the shop",
					order.id
				),
			)),
		}
	}

	fn no_order(action: &str) -> BevyError {
		Self::failure(
			action,
			ApiFailureKind::NotFound,
			"there is no such order",
		)
	}
}

impl PaymentProvider for WooCommerceShop {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::CreateLink => Some(
				"a shop is paid at its checkout, whose link is of an order \
				 made first",
			),
			PaymentAbility::Keyed => Some(
				"a refund is sent under no key, and one whose gateway did not \
				 answer in time leaves no trace in the shop",
			),
			PaymentAbility::KeepsRefunds => Some(
				"a shop lets go of a refund its gateway turned away, as of one \
				 a person removed, and says not which. Look at the gateway the \
				 order was paid by, and give back there what is still owed",
			),
			PaymentAbility::ListByTime
			| PaymentAbility::ListByOrder
			| PaymentAbility::Refund
			| PaymentAbility::ReadRefund => None,
		}
	}

	/// By when its order was made, a shop telling no other time of one that
	/// was not paid.
	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let Paged { items, next } = match scope {
				PaymentScope::Made(made) => {
					this.orders_by(ListTime::Created, made, page.as_ref())
						.await?
				}
				PaymentScope::Order(order) => Paged {
					items: this
						.order(order.as_str())
						.await?
						.ok_or_else(|| Self::no_order("list payments"))?
						.xvec(),
					next: None,
				},
			};
			Paged {
				items: items
					.iter()
					.filter_map(|order| order.read_payment().transpose())
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			match this.order(payment.as_str()).await? {
				Some(order) => order.read_payment(),
				None => None.xok(),
			}
		})
	}

	/// Of an amount alone, whatever was bought: nothing goes back on a shelf.
	fn send_refund(
		&self,
		refund: RefundRequest,
		_: CallToken,
	) -> Reply<Refund> {
		let this = self.clone();
		Box::pin(async move {
			let order = this
				.order(refund.payment.as_str())
				.await?
				.ok_or_else(|| Self::no_order("refund"))?;
			this.check_refunds(&order).await?;
			let request = Request::post(format!("orders/{}/refunds", order.id))
				.with_param("dp", WireMoney::PLACES)
				.with_json_body(&json!({
					"amount": refund.amount.to_decimal().to_string(),
					"api_refund": true,
					"api_restock": false,
				}))?;
			this.api
				.send("refund", request, Resend::Once {
					look: "look for it at the gateway the order was paid by, \
					       since the shop forgets one it saw no answer to",
				})
				.await?
				.json::<WireRefund>()?
				.read(refund.amount.currency())
		})
	}

	fn get_refund(
		&self,
		payment: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(order) = this.order(payment.as_str()).await? else {
				return None.xok();
			};
			let currency = order.currency()?;
			let Some(id) = WireId::read(&refund) else {
				return None.xok();
			};
			let request =
				Request::get(format!("orders/{}/refunds/{id}", order.id))
					.with_param("_fields", "id,amount,refunded_payment")
					.with_param("dp", WireMoney::PLACES);
			this.find::<WireRefund>("get refund", request)
				.await?
				.map(|found| found.read(currency))
				.transpose()
		})
	}

	fn held_refunds(&self, payment: PaymentId) -> Reply<Vec<SmolStr>> {
		let this = self.clone();
		Box::pin(async move {
			this.order(payment.as_str())
				.await?
				.ok_or_else(|| Self::no_order("list refunds"))?
				.refund_ids()
				.xok()
		})
	}
}
