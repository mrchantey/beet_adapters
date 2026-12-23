//! The payments of a [`StripeClient`], each a
//! [PaymentIntent](https://docs.stripe.com/api/payment_intents) with its latest
//! charge.
use crate::money::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl WirePaymentIntent {
	pub fn read(self) -> Result<Payment> {
		let money = |value| StripeMoney::read(value, &self.currency);
		let charge = match self.latest_charge {
			Some(Linked::Whole(charge)) => Some(charge),
			// asked for whole, and answered by its id
			Some(Linked::Id(_)) => bevybail!(
				"Stripe did not say what was refunded of `{}`",
				self.id
			),
			None => None,
		};
		let refunded =
			charge.as_ref().map_or(0, |charge| charge.amount_refunded);
		let billing = charge
			.and_then(|charge| charge.billing_details)
			.unwrap_or_default();
		let status = match self.status.as_str() {
			"succeeded" => PaymentStatus::Paid,
			"requires_capture" => PaymentStatus::Authorized,
			"canceled" => PaymentStatus::Canceled,
			"processing" | "requires_action" | "requires_confirmation" => {
				PaymentStatus::Pending
			}
			// nothing given to pay with yet, or what was given was refused
			"requires_payment_method" => match self.last_payment_error {
				Some(_) => PaymentStatus::Failed,
				None => PaymentStatus::Pending,
			},
			_ => PaymentStatus::Unknown(self.status),
		};
		Payment {
			id: PaymentId::parse(&self.id)?,
			created: Timestamp::from_secs(self.created),
			amount: money(match status {
				// what was captured, of an amount held
				PaymentStatus::Paid => self.amount_received,
				_ => self.amount,
			})?,
			refunded: money(refunded)?,
			status,
			buyer: Buyer {
				contact: self
					.customer
					.map(|customer| ContactId::parse(&customer.into_id()))
					.transpose()?,
				name: billing.name,
				email: billing.email.or(self.receipt_email),
			},
			order: None,
			is_test: !self.livemode,
		}
		.xok()
	}
}

impl WireRefund {
	fn read(self) -> Result<Refund> {
		Refund {
			amount: StripeMoney::read(self.amount, &self.currency)?,
			id: self.id,
			status: match self.status.as_deref() {
				Some("succeeded") => RefundStatus::Succeeded,
				Some("pending" | "requires_action") => RefundStatus::Pending,
				Some("failed" | "canceled") => RefundStatus::Failed,
				other => {
					RefundStatus::Unknown(other.unwrap_or_default().into())
				}
			},
		}
		.xok()
	}
}

impl StripeClient {
	/// `time` for a filter of whole seconds, an item being made in one of
	/// them: the first that is not before it.
	fn second(time: Timestamp) -> String {
		let secs = time.secs();
		match time.millis() % 1_000 {
			0 => secs,
			_ => secs + 1,
		}
		.to_string()
	}
}

impl PaymentProvider for StripeClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::ListByOrder => Some(
				"a payment is toward no order: Stripe keeps none, and its \
				 search leaves out what was paid in the last minute",
			),
			_ => None,
		}
	}

	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let PaymentScope::Made(range) = scope else {
			return Unsupported::reply(self, PaymentAbility::ListByOrder);
		};
		let this = self.clone();
		Box::pin(async move {
			let request = Self::listing("payment_intents", page.as_ref())
				.with_param("created[gte]", &Self::second(range.since))
				.with_param("created[lt]", &Self::second(range.until))
				.with_param("expand[]", "data.latest_charge");
			this.list::<WirePaymentIntent>("list payments", request)
				.await?
				.paged(WirePaymentIntent::read)
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(format!("payment_intents/{payment}"))
				.with_param("expand[]", "latest_charge");
			this.find::<WirePaymentIntent>("get payment", request)
				.await?
				.map(WirePaymentIntent::read)
				.transpose()
		})
	}

	fn send_refund(
		&self,
		refund: RefundRequest,
		token: CallToken,
	) -> Reply<Refund> {
		let this = self.clone();
		Box::pin(async move {
			let (amount, _) = StripeMoney::write(refund.amount)?;
			let form = StripeForm::default()
				.with("payment_intent", refund.payment.to_string())
				.with("amount", amount);
			let answer = this
				.write::<WireRefund>("refund", "refunds", form, &token)
				.await;
			let err = match answer {
				Ok(sent) => return sent.read(),
				Err(err) => err,
			};
			// refused for what another refund left, which is read again rather
			// than taken from the words of a refusal
			if Self::is_failure(&err, ApiFailureKind::Invalid)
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
		_: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(format!("refunds/{refund}"));
			this.find::<WireRefund>("get refund", request)
				.await?
				.map(WireRefund::read)
				.transpose()
		})
	}

	/// The reference is on the link and on every payment made through it, for
	/// `stripe/payment` to show.
	fn send_link(
		&self,
		link: LinkRequest,
		token: CallToken,
	) -> Reply<PaymentLink> {
		let this = self.clone();
		Box::pin(async move {
			let (amount, currency) = StripeMoney::write(link.price)?;
			let form = StripeForm::default()
				.with("line_items[0][quantity]", "1")
				.with("line_items[0][price_data][currency]", currency)
				.with("line_items[0][price_data][unit_amount]", amount)
				.with(
					"line_items[0][price_data][product_data][name]",
					link.name,
				)
				.with("metadata[reference]", link.reference.clone())
				.with(
					"payment_intent_data[metadata][reference]",
					link.reference,
				);
			let made = this
				.write::<WirePaymentLink>(
					"create payment link",
					"payment_links",
					form,
					&token,
				)
				.await?;
			PaymentLink {
				url: Url::parse(made.url)?,
				id: made.id,
			}
			.xok()
		})
	}
}
