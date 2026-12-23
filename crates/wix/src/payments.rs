//! The payments of a [`WixClient`], each in the
//! [transactions](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-transactions/introduction)
//! of an order, so named by both, ie `<order>:<payment>`.
use crate::orders::*;
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What was paid toward an order and given back of it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTransactions {
	order_id: SmolStr,
	#[serde(default)]
	payments: Vec<WirePayment>,
	#[serde(default)]
	refunds: Vec<WireRefund>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePayment {
	id: SmolStr,
	created_date: WireTime,
	amount: Option<WireAmount>,
	#[serde(default)]
	status: SmolStr,
	giftcard_payment_details: Option<Json>,
	/// Paid with a plan, so with no money.
	membership_payment_details: Option<Json>,
}

#[derive(Deserialize)]
struct WireRefund {
	id: SmolStr,
	#[serde(default)]
	transactions: Vec<WireRefundTransaction>,
}

/// What a refund gives back of one payment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefundTransaction {
	payment_id: SmolStr,
	amount: Option<WireAmount>,
	#[serde(default)]
	refund_status: SmolStr,
}

impl WireRefund {
	/// Its part of `payment`, `None` where it has none.
	fn read(
		&self,
		payment: &str,
		currency: Currency,
	) -> Result<Option<Refund>> {
		self.transactions
			.iter()
			.find(|transaction| transaction.payment_id == payment)
			.map(|transaction| {
				Refund {
					id: self.id.clone(),
					amount: match &transaction.amount {
						Some(amount) => amount.read(currency)?,
						None => Money::from_minor_units(0, currency),
					},
					status: match transaction.refund_status.as_str() {
						"PENDING" | "SCHEDULED" | "STARTED" => {
							RefundStatus::Pending
						}
						"SUCCEEDED" => RefundStatus::Succeeded,
						"FAILED" => RefundStatus::Failed,
						status => RefundStatus::Unknown(status.into()),
					},
				}
				.xok()
			})
			.transpose()
	}
}

impl WireTransactions {
	/// Each payment of money, `order` saying in what and by whom.
	fn read(self, order: &Order) -> Result<Vec<Payment>> {
		let currency = order.total.currency();
		let mut payments = Vec::new();
		for payment in self.payments {
			let Some(amount) = payment
				.amount
				.filter(|_| payment.membership_payment_details.is_none())
			else {
				continue;
			};
			let amount = amount.read(currency)?;
			let mut refunded = 0;
			for refund in &self.refunds {
				refunded += refund
					.read(&payment.id, currency)?
					.filter(|refund| refund.status != RefundStatus::Failed)
					.map_or(0, |refund| refund.amount.minor_units());
			}
			// a gift card takes no part back, so says this once all of it is
			let is_voided_card = payment.status == "VOIDED"
				&& payment.giftcard_payment_details.is_some();
			// given back whole, by what keeps no record of it
			if (payment.status == "REFUNDED" || is_voided_card) && refunded == 0
			{
				refunded = amount.minor_units();
			}
			payments.push(Payment {
				id: PaymentId::parse(&format!("{}:{}", order.id, payment.id))?,
				created: payment.created_date.0,
				status: match payment.status.as_str() {
					_ if is_voided_card => PaymentStatus::Paid,
					"APPROVED" | "REFUNDED" | "PARTIALLY_REFUNDED" => {
						PaymentStatus::Paid
					}
					"AUTHORIZED" => PaymentStatus::Authorized,
					"PENDING" | "PENDING_MERCHANT" => PaymentStatus::Pending,
					"CANCELED" | "VOIDED" => PaymentStatus::Canceled,
					"DECLINED" => PaymentStatus::Failed,
					status => PaymentStatus::Unknown(status.into()),
				},
				amount,
				refunded: Money::from_minor_units(refunded, currency),
				buyer: order.buyer.clone(),
				order: Some(order.id.clone()),
				is_test: order.is_test,
			});
		}
		payments.xok()
	}
}

/// How a payment
/// [may be refunded](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-billing/get-order-refundability).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefundability {
	refundable: Option<bool>,
	manually_refundable: Option<WireReason>,
	non_refundable: Option<WireReason>,
	payment: Option<WirePaymentInfo>,
	provider_link: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireReason {
	reason: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePaymentInfo {
	payment_id: Option<SmolStr>,
}

impl WireRefundability {
	/// Why it may not be refunded from here, `None` where it may.
	fn refusal(self) -> Option<String> {
		let reason = |held: WireReason| {
			held.reason.unwrap_or_else(|| "UNKNOWN_REASON".into())
		};
		if self.refundable == Some(true) {
			return None;
		}
		match (self.manually_refundable, self.non_refundable) {
			(Some(held), _) => {
				let place = self.provider_link.map_or_else(
					|| "where it was paid".to_string(),
					|link| format!("at {link}"),
				);
				format!(
					"it is given back by hand, {place}, then marked as \
					 refunded in Wix: `{}`",
					reason(held)
				)
			}
			(None, Some(held)) => {
				format!("it may not be refunded: `{}`", reason(held))
			}
			(None, None) => "Wix does not say it may be refunded".into(),
		}
		.xsome()
	}
}

impl WixClient {
	/// Both ids of a payment, `None` for what can be none.
	fn payment_ids(payment: &PaymentId) -> Option<(&str, &str)> {
		payment.as_str().split_once(':')
	}

	/// The transactions of one order, an order there is none of having none.
	async fn transactions(
		&self,
		order: &str,
	) -> Result<Option<WireTransactions>> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireOne {
			order_transactions: WireTransactions,
		}
		self.find::<WireOne>(
			"list transactions",
			"ecom/v1/payments/orders",
			order,
			&[],
		)
		.await?
		.map(|found| found.order_transactions)
		.xok()
	}

	/// The payments of `order`, as they now stand.
	async fn payments_of(&self, order: &Order) -> Result<Vec<Payment>> {
		match self.transactions(order.id.as_str()).await? {
			Some(transactions) => transactions.read(order),
			None => Vec::new().xok(),
		}
	}

	/// A page of orders changed since, each with its payments.
	pub(crate) async fn paid_orders(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<(Order, Vec<Payment>)>> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireSeveral {
			#[serde(default)]
			order_transactions: Vec<WireTransactions>,
		}
		// 1. the orders
		let Paged { items, next } = self
			.page::<WireOrder>(&Self::orders(since, None), page.as_ref())
			.await?
			.try_map(WireOrder::read)?;
		if items.is_empty() {
			return Paged {
				items: Vec::new(),
				next,
			}
			.xok();
		}
		// 2. what was paid toward each, asked for together
		let request = Request::post("ecom/v1/payments/list-by-ids")
			.with_json_body(&json!({
				"orderIds": items
					.iter()
					.map(|order| order.id.as_str())
					.collect::<Vec<_>>(),
			}))?;
		let mut transactions = self
			.read::<WireSeveral>("list transactions", request)
			.await?
			.order_transactions
			.into_iter()
			.map(|held| (held.order_id.clone(), held))
			.collect::<HashMap<_, _>>();
		Paged {
			items: items
				.into_iter()
				.map(|order| {
					let payments = transactions
						.remove(order.id.as_str())
						.map(|held| held.read(&order))
						.transpose()?
						.unwrap_or_default();
					(order, payments).xok()
				})
				.collect::<Result<_>>()?,
			next,
		}
		.xok()
	}

	/// Send one refund by
	/// [Refund Payments](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-billing/refund-payments),
	/// after all there is to read, so its answer alone tells what became of it.
	async fn refund(&self, refund: RefundRequest) -> Result<Refund> {
		const ACTION: &str = "refund payment";
		#[derive(Deserialize)]
		struct WireRefundabilities {
			#[serde(default)]
			payments: Vec<WireRefundability>,
		}
		#[derive(Deserialize)]
		struct WireRefunded {
			refund: WireRefund,
		}
		let refuse = |kind: ApiFailureKind, message: String| {
			Self::failure(ACTION, kind, message)
		};
		let missing = || {
			refuse(
				ApiFailureKind::NotFound,
				format!("there is no payment `{}`", refund.payment),
			)
		};
		let (order, payment) =
			Self::payment_ids(&refund.payment).ok_or_else(missing)?;
		let order = Self::checked_id(ACTION, order)?;
		// 1. whether it is paid by a gift card, which takes back only all of it
		let held = self
			.transactions(order)
			.await?
			.and_then(|held| {
				held.payments.into_iter().find(|held| held.id == payment)
			})
			.ok_or_else(missing)?;
		let currency = refund.amount.currency();
		let is_whole = held
			.amount
			.map(|amount| amount.read(currency))
			.transpose()?
			.is_some_and(|amount| amount == refund.amount);
		if held.giftcard_payment_details.is_some() && !is_whole {
			return Err(refuse(
				ApiFailureKind::Invalid,
				"it was paid by a gift card, which Wix gives back whole or not \
				 at all"
					.into(),
			));
		}
		// 2. whether Wix can do it, and what a person is to do where it cannot
		let request =
			Request::post("ecom/v1/order-billing/get-order-refundability")
				.with_json_body(&json!({ "orderId": order }))?;
		let refusal = self
			.read::<WireRefundabilities>("read refundability", request)
			.await?
			.payments
			.into_iter()
			.find(|held| {
				held.payment
					.as_ref()
					.and_then(|held| held.payment_id.as_deref())
					== Some(payment)
			})
			.map_or_else(
				|| Some("Wix does not say it may be refunded".into()),
				WireRefundability::refusal,
			);
		if let Some(refusal) = refusal {
			return Err(refuse(ApiFailureKind::Invalid, refusal));
		}
		// 3. the refund, its buyer told by whoever decided it
		let request = Request::post("ecom/v1/order-billing/refund-payments")
			.with_json_body(&json!({
				"orderId": order,
				"paymentRefunds": [{
					"paymentId": payment,
					"amount": {
						"amount": refund.amount.to_decimal().to_string(),
					},
					"externalRefund": false,
				}],
				"sideEffects": {
					"notifications": { "sendCustomerEmail": false },
				},
			}))?;
		let sent = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "read the payment before refunding it again",
			})
			.await?
			.json::<WireRefunded>()?
			.refund;
		// what it does not say of the refund it sent, which is on its way
		let status = sent
			.read(payment, currency)
			.ok()
			.flatten()
			.map_or(RefundStatus::Pending, |refund| refund.status);
		Refund {
			id: sent.id,
			amount: refund.amount,
			status,
		}
		.xok()
	}
}

impl PaymentProvider for WixClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::ListByTime
			| PaymentAbility::ListByOrder
			| PaymentAbility::Refund
			| PaymentAbility::ReadRefund
			| PaymentAbility::KeepsRefunds => None,
			PaymentAbility::CreateLink => Some(
				"a link to pay is of an order there is already, and none is \
				 made of a price alone",
			),
			PaymentAbility::Keyed => Some(
				"a refund is sent under no key, so one whose answer was lost \
				 may have been made",
			),
		}
	}

	/// By time, those of the orders changed since then, a payment being a
	/// change of its order.
	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let range = match scope {
				PaymentScope::Order(order) => {
					// asked for the payments of none, Wix answers with none
					let order = this
						.find_order(order.as_str())
						.await?
						.ok_or_else(|| {
							Self::failure(
								"list transactions",
								ApiFailureKind::NotFound,
								format!("there is no order `{order}`"),
							)
						})?;
					return Paged::whole(this.payments_of(&order).await?).xok();
				}
				PaymentScope::Made(range) => range,
			};
			let Paged { items, next } =
				this.paid_orders(Some(range.since), page).await?;
			Paged {
				items: items
					.into_iter()
					.flat_map(|(_, payments)| payments)
					.filter(|payment| {
						payment.created >= range.since
							&& payment.created < range.until
					})
					.collect(),
				next,
			}
			.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let Some((order, _)) = Self::payment_ids(&payment) else {
				return None.xok();
			};
			let Some(order) = this.find_order(order).await? else {
				return None.xok();
			};
			this.payments_of(&order)
				.await?
				.into_iter()
				.find(|held| held.id == payment)
				.xok()
		})
	}

	fn send_refund(
		&self,
		refund: RefundRequest,
		_: CallToken,
	) -> Reply<Refund> {
		let this = self.clone();
		Box::pin(async move { this.refund(refund).await })
	}

	fn get_refund(
		&self,
		payment: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let this = self.clone();
		Box::pin(async move {
			let Some((order, payment)) = Self::payment_ids(&payment) else {
				return None.xok();
			};
			let (Some(order), Some(held)) = (
				this.find_order(order).await?,
				this.transactions(order).await?,
			) else {
				return None.xok();
			};
			held.refunds
				.iter()
				.find(|held| held.id == refund)
				.map(|held| held.read(payment, order.total.currency()))
				.transpose()?
				.flatten()
				.xok()
		})
	}
}
