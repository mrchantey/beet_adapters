//! The [payments](https://developer.squareup.com/reference/square/payments-api)
//! of a [`SquareClient`], tips included.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePayment {
	id: SmolStr,
	created_at: WireTime,
	status: SmolStr,
	amount_money: WireMoney,
	/// With its tip.
	total_money: Option<WireMoney>,
	refunded_money: Option<WireMoney>,
	#[serde(default)]
	refund_ids: Vec<SmolStr>,
	location_id: Option<SmolStr>,
	pub order_id: Option<SmolStr>,
	customer_id: Option<SmolStr>,
	buyer_email_address: Option<SmolStr>,
}

/// A [refund](https://developer.squareup.com/reference/square/objects/PaymentRefund).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRefund {
	id: SmolStr,
	status: SmolStr,
	amount_money: WireMoney,
	pub payment_id: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireLink {
	id: SmolStr,
	url: String,
}

impl WireRefund {
	fn read(self) -> Result<Refund> {
		Refund {
			id: self.id,
			amount: self.amount_money.read()?,
			status: match self.status.as_str() {
				"PENDING" => RefundStatus::Pending,
				"COMPLETED" => RefundStatus::Succeeded,
				"REJECTED" | "FAILED" => RefundStatus::Failed,
				_ => RefundStatus::Unknown(self.status),
			},
		}
		.xok()
	}

	/// What it gives back, nothing where it failed.
	pub fn given(&self) -> i64 {
		match self.status.as_str() {
			"REJECTED" | "FAILED" => 0,
			_ => self.amount_money.amount,
		}
	}
}

impl SquareClient {
	const PAYMENTS: &'static str = "v2/payments";
	pub(crate) const REFUNDS: &'static str = "v2/refunds";

	/// The payment `id` of this location.
	pub(crate) async fn find_payment(
		&self,
		id: &str,
	) -> Result<Option<WirePayment>> {
		self.find::<WireOne<WirePayment>>("get payment", Self::PAYMENTS, id)
			.await?
			.map(|found| found.item)
			.filter(|payment| self.is_here(payment.location_id.as_ref()))
			.xok()
	}

	/// How much of `payment` was given back, in its smallest unit, a refund
	/// still pending included. Square does not say whether what it says was
	/// refunded has those in it, so where there is one each refund is read.
	pub(crate) async fn refunded(&self, payment: &WirePayment) -> Result<i64> {
		let said = payment
			.refunded_money
			.as_ref()
			.map(|money| money.amount)
			.unwrap_or_default();
		let whole = payment.total_money.as_ref().map(|money| money.amount);
		if payment.refund_ids.is_empty() || Some(said) == whole {
			return said.xok();
		}
		// 1. one is pending for a few days at most, so there are few
		let pending = Listing::get("list pending refunds", Self::REFUNDS)
			.with("location_id", &self.location)
			.with("begin_time", payment.created_at.0.format_iso8601())
			.with("status", "PENDING")
			.with("limit", 100);
		let is_pending = self
			.all::<WireRefund>(&pending)
			.await?
			.iter()
			.any(|refund| refund.payment_id.as_ref() == Some(&payment.id));
		if !is_pending {
			return said.xok();
		}
		// 2. each there is
		let refunds = async_ext::try_join_all_bounded(
			3,
			payment.refund_ids.iter().map(|id| {
				self.find::<WireOne<WireRefund>>(
					"get refund",
					Self::REFUNDS,
					id,
				)
			}),
		)
		.await?;
		refunds
			.into_iter()
			.flatten()
			.map(|refund| refund.item.given())
			.sum::<i64>()
			.max(said)
			.xok()
	}

	async fn read_payment(&self, payment: WirePayment) -> Result<Payment> {
		let refunded = self.refunded(&payment).await?;
		let amount =
			payment.total_money.unwrap_or(payment.amount_money).read()?;
		Payment {
			id: PaymentId::parse(&payment.id)?,
			created: payment.created_at.0,
			status: match payment.status.as_str() {
				"PENDING" => PaymentStatus::Pending,
				"APPROVED" => PaymentStatus::Authorized,
				"COMPLETED" => PaymentStatus::Paid,
				"CANCELED" => PaymentStatus::Canceled,
				"FAILED" => PaymentStatus::Failed,
				_ => PaymentStatus::Unknown(payment.status),
			},
			refunded: Money::from_minor_units(refunded, amount.currency()),
			amount,
			buyer: Buyer {
				contact: payment
					.customer_id
					.as_deref()
					.map(ContactId::parse)
					.transpose()?,
				name: None,
				email: payment.buyer_email_address,
			},
			order: payment
				.order_id
				.as_deref()
				.map(OrderId::parse)
				.transpose()?,
			is_test: self.is_sandbox,
		}
		.xok()
	}

	async fn read_payments(
		&self,
		payments: Vec<WirePayment>,
	) -> Result<Vec<Payment>> {
		async_ext::try_join_all_bounded(
			3,
			payments
				.into_iter()
				.map(|payment| self.read_payment(payment)),
		)
		.await
	}

	/// Every payment toward `order`, each a tender of it.
	async fn payments_of(&self, order: &OrderId) -> Result<Vec<Payment>> {
		let action = "list payments of an order";
		let tenders = self
			.find_order(order.as_str())
			.await?
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no order `{order}` at this location"),
				)
			})?
			.tenders
			.into_iter()
			.map(|tender| async move {
				self.find_payment(&tender.id).await?.ok_or_else(|| {
					bevyhow!(
						"Square says `{order}` was paid by `{}`, and knows of \
						 no such payment",
						tender.id
					)
				})
			});
		let payments = async_ext::try_join_all_bounded(3, tenders).await?;
		self.read_payments(payments).await
	}
}

impl PaymentProvider for SquareClient {
	fn lacks(&self, _: PaymentAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let range = match scope {
				PaymentScope::Order(order) => {
					return Paged::whole(this.payments_of(&order).await?).xok();
				}
				PaymentScope::Made(range) => range,
			};
			let listing = Listing::get("list payments", Self::PAYMENTS)
				.with("location_id", &this.location)
				.with("begin_time", range.since.format_iso8601())
				.with("end_time", range.until.format_iso8601())
				.with("sort_order", "ASC")
				.with("limit", 100);
			let Paged { mut items, next } =
				this.page::<WirePayment>(&listing, page.as_ref()).await?;
			items.retain(|payment| range.contains(payment.created_at.0));
			Paged {
				items: this.read_payments(items).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find_payment(payment.as_str()).await? {
				Some(payment) => {
					this.read_payment(payment).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	fn send_refund(
		&self,
		refund: RefundRequest,
		token: CallToken,
	) -> Reply<Refund> {
		let this = self.clone();
		Box::pin(async move {
			let answer = this
				.write::<WireOne<WireRefund>>(
					"refund",
					Request::post(Self::REFUNDS),
					json!({
						"payment_id": refund.payment,
						"amount_money": WireMoney::write(refund.amount),
					}),
					&token,
				)
				.await;
			let err = match answer {
				Ok(sent) => return sent.item.read(),
				Err(err) => err,
			};
			// refused for what another refund left, which is read again rather
			// than taken from the words of a refusal
			if Self::refusal(&err) == Some(ApiFailureKind::Invalid)
				&& let Ok(Some(now)) =
					PaymentProvider::get(&this, refund.payment.clone()).await
				&& now.refunded != refund.refunded_before
			{
				return Err(CommerceError::RefundedChanged {
					expected: refund.refunded_before,
					found: now.refunded,
				}
				.into());
			}
			Err(err)
		})
	}

	fn get_refund(
		&self,
		payment: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let this = self.clone();
		Box::pin(async move {
			this.find::<WireOne<WireRefund>>(
				"get refund",
				Self::REFUNDS,
				&refund,
			)
			.await?
			.map(|refund| refund.item)
			.filter(|refund| {
				refund.payment_id.as_deref() == Some(payment.as_str())
			})
			.map(WireRefund::read)
			.transpose()
		})
	}

	/// A [link](https://developer.squareup.com/reference/square/checkout-api/create-payment-link)
	/// to pay one order, which has the reference.
	fn send_link(
		&self,
		link: LinkRequest,
		token: CallToken,
	) -> Reply<PaymentLink> {
		let this = self.clone();
		Box::pin(async move {
			let WireLink { id, url } = this
				.write::<WireOne<WireLink>>(
					"create payment link",
					Request::post("v2/online-checkout/payment-links"),
					json!({ "order": {
						"location_id": this.location,
						"reference_id": link.reference,
						"line_items": [{
							"name": link.name,
							"quantity": "1",
							"base_price_money": WireMoney::write(link.price),
						}],
					}}),
					&token,
				)
				.await?
				.item;
			PaymentLink {
				id,
				url: Url::parse(url)?,
			}
			.xok()
		})
	}
}
