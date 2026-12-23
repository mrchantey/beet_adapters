//! The payments of a [`PayPalClient`], each a
//! [capture](https://developer.paypal.com/api/payments/v2/) with the
//! authorization it was taken from, if there was one, whose id it then keeps
//! from the moment it is held.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// One payment with everything PayPal keeps of it.
struct PaymentParts {
	id: SmolStr,
	order: Option<SmolStr>,
	/// When its order was made, for a part that says no time.
	ordered: Option<Timestamp>,
	buyer: Buyer,
	authorization: Option<WirePayment>,
	/// More than one where what was held is taken in parts.
	captures: Vec<WirePayment>,
	/// Those of its captures, and those that name none.
	refunds: Vec<WireRefund>,
	/// Whether it is the only one a refund that names none could be of.
	is_only: bool,
}

/// What a payment came to.
struct PaymentSum {
	payment: Payment,
	/// What each capture that was paid has left to give back.
	left: Vec<(SmolStr, Money)>,
}

impl PaymentParts {
	/// One known by nothing but itself, no order holding it.
	fn alone(part: WirePayment, is_capture: bool) -> Self {
		let authorization = part.authorization();
		Self {
			id: authorization.unwrap_or_else(|| part.id.clone()),
			order: part.order(),
			ordered: None,
			buyer: default(),
			authorization: (!is_capture).then(|| part.clone()),
			captures: is_capture.then_some(part).into_iter().collect(),
			refunds: default(),
			is_only: true,
		}
	}

	/// Whether `id` is this payment's, or that of a part of it.
	fn is(&self, id: &str) -> bool {
		self.id == id || self.captures.iter().any(|capture| capture.id == id)
	}

	fn sum(&self, is_test: bool) -> Result<PaymentSum> {
		// 1. each capture by what became of it
		let (mut taken, mut waiting) = (Vec::new(), Vec::new());
		let mut unknown = None;
		for capture in &self.captures {
			let amount = capture.amount.read()?;
			match capture.status.as_str() {
				"COMPLETED" | "PARTIALLY_REFUNDED" | "REFUNDED" => {
					taken.push((capture, amount))
				}
				"PENDING" => waiting.push(amount),
				"DECLINED" | "FAILED" => {}
				status => unknown = Some((SmolStr::new(status), amount)),
			}
		}
		// 2. what was given back of each that was taken
		let mut left = Vec::new();
		let mut refunded = Vec::new();
		for (capture, amount) in &taken {
			let back = self.refunded(capture, *amount)?;
			left.push((capture.id.clone(), amount.checked_sub(back)?));
			refunded.push(back);
		}
		// 3. the payment they make
		let whole = self
			.authorization
			.as_ref()
			.or(self.captures.first())
			.ok_or_else(|| {
				bevyhow!("PayPal says nothing of the payment `{}`", self.id)
			})?;
		let amount = whole.amount.read()?;
		let (status, amount) = match (&taken[..], &waiting[..], unknown) {
			// what was taken, of an amount held
			([(_, first), rest @ ..], _, _) => (
				PaymentStatus::Paid,
				rest.iter().try_fold(*first, |sum, (_, amount)| {
					sum.checked_add(*amount)
				})?,
			),
			(_, _, Some((status, amount))) => {
				(PaymentStatus::Unknown(status), amount)
			}
			(_, [first, rest @ ..], _) => (
				PaymentStatus::Pending,
				rest.iter()
					.try_fold(*first, |sum, amount| sum.checked_add(*amount))?,
			),
			// nothing taken of what may still be held
			_ => (
				match &self.authorization {
					Some(held) => Self::held_status(held),
					None => PaymentStatus::Failed,
				},
				amount,
			),
		};
		let created = [self.authorization.as_ref(), self.captures.first()]
			.into_iter()
			.flatten()
			.find_map(|part| part.create_time)
			.map(|created| created.0)
			.or(self.ordered)
			.ok_or_else(|| {
				bevyhow!("PayPal does not say when `{}` was paid", self.id)
			})?;
		PaymentSum {
			payment: Payment {
				id: PaymentId::parse(&self.id)?,
				created,
				status,
				amount,
				refunded: refunded.into_iter().try_fold(
					Money::from_minor_units(0, amount.currency()),
					Money::checked_add,
				)?,
				buyer: self.buyer.clone(),
				order: self.order.as_deref().map(OrderId::parse).transpose()?,
				is_test,
			},
			left,
		}
		.xok()
	}

	/// Of an authorization of which nothing was taken.
	fn held_status(held: &WirePayment) -> PaymentStatus {
		match held.status.as_str() {
			"CREATED" => PaymentStatus::Authorized,
			"PENDING" => PaymentStatus::Pending,
			"VOIDED" => PaymentStatus::Canceled,
			// or said to be captured, and every capture was turned away
			"DENIED" | "CAPTURED" | "PARTIALLY_CAPTURED" => {
				PaymentStatus::Failed
			}
			status => PaymentStatus::Unknown(status.into()),
		}
	}

	/// What was given back of `capture`, one still pending included.
	fn refunded(&self, capture: &WirePayment, amount: Money) -> Result<Money> {
		let none = Money::from_minor_units(0, amount.currency());
		let mut back = none;
		for refund in &self.refunds {
			// one that names none is of the only one there is
			let is_of = match refund.capture() {
				Some(of) => of == capture.id,
				None if self.is_only && self.captures.len() == 1 => true,
				None => bevybail!(
					"PayPal does not say what the refund `{}` is of",
					refund.id
				),
			};
			let is_void =
				matches!(refund.status.as_str(), "FAILED" | "CANCELLED");
			if !is_of || is_void {
				continue;
			}
			let Some(part) = &refund.amount else {
				bevybail!(
					"PayPal does not say how much the refund `{}` is of",
					refund.id
				);
			};
			back = back.checked_add(part.read()?)?;
		}
		match capture.status.as_str() {
			// taken back by a bank or by PayPal, which is no refund of its own
			"REFUNDED" => amount.xok(),
			"PARTIALLY_REFUNDED" if back == none => bevybail!(
				"PayPal says a part of `{}` was refunded, and not how much",
				capture.id
			),
			_ => back.xok(),
		}
	}
}

impl WireOrder {
	/// Every payment made toward it, in the order they are kept.
	fn payments(self) -> Vec<PaymentParts> {
		let buyer = self.buyer();
		let ordered = self.create_time.map(|time| time.0);
		let mut payments = Vec::<PaymentParts>::new();
		for WireUnitPayments {
			authorizations,
			captures,
			refunds,
		} in self.purchase_units.into_iter().map(|unit| unit.payments)
		{
			let first = payments.len();
			let part = |id: SmolStr| PaymentParts {
				id,
				order: Some(self.id.clone()),
				ordered,
				buyer: buyer.clone(),
				authorization: None,
				captures: default(),
				refunds: default(),
				is_only: true,
			};
			// 1. what was held
			for authorization in authorizations {
				payments.push(PaymentParts {
					authorization: Some(authorization.clone()),
					..part(authorization.id)
				});
			}
			// 2. what was taken, of what was held or at once
			let is_one_held = payments.len() - first == 1;
			for capture in captures {
				let id = capture
					.authorization()
					.or_else(|| is_one_held.then(|| payments[first].id.clone()))
					.unwrap_or_else(|| capture.id.clone());
				let found = payments[first..]
					.iter()
					.position(|payment| payment.id == id);
				let place = match found {
					Some(place) => first + place,
					None => {
						payments.push(part(id));
						payments.len() - 1
					}
				};
				payments[place].captures.push(capture);
			}
			// 3. what was given back, of the capture each names
			let is_only = payments.len() - first == 1;
			for payment in &mut payments[first..] {
				payment.is_only = is_only;
				payment.refunds = refunds
					.iter()
					.filter(|refund| {
						refund.capture().is_none_or(|of| payment.is(&of))
					})
					.cloned()
					.collect();
			}
		}
		payments
	}
}

impl WireRefund {
	/// `asked` is the amount of one PayPal does not say back.
	fn read(self, asked: Option<Money>) -> Result<Refund> {
		let amount = match (&self.amount, asked) {
			(Some(amount), _) => amount.read()?,
			(None, Some(asked)) => asked,
			(None, None) => bevybail!(
				"PayPal does not say how much the refund `{}` is of",
				self.id
			),
		};
		Refund {
			id: self.id,
			amount,
			status: match self.status.as_str() {
				"COMPLETED" => RefundStatus::Succeeded,
				"PENDING" => RefundStatus::Pending,
				"FAILED" | "CANCELLED" => RefundStatus::Failed,
				_ => RefundStatus::Unknown(self.status),
			},
		}
		.xok()
	}
}

impl PayPalClient {
	/// The payment a capture or an authorization of this id is of, read in its
	/// order, which alone says what was refunded and who paid.
	async fn find_payment(&self, id: &str) -> Result<Option<PaymentSum>> {
		// 1. the part it names, most being taken at once
		let capture = self
			.find::<WirePayment>(
				"get capture",
				format!("v2/payments/captures/{id}"),
			)
			.await?;
		let is_capture = capture.is_some();
		let part = match capture {
			Some(capture) => Some(capture),
			None => {
				self.find::<WirePayment>(
					"get authorization",
					format!("v2/payments/authorizations/{id}"),
				)
				.await?
			}
		};
		let Some(part) = part else {
			return None.xok();
		};
		// 2. the whole of it, one made without an order being all there is
		let order = match part.order() {
			Some(order) => {
				self.find::<WireOrder>("get order", Self::order_path(&order))
					.await?
			}
			None => None,
		};
		order
			.map(WireOrder::payments)
			.unwrap_or_default()
			.into_iter()
			.find(|payment| payment.is(&part.id))
			.unwrap_or_else(|| PaymentParts::alone(part, is_capture))
			.sum(self.is_sandbox)
			.map(Some)
	}

	fn order_path(order: &str) -> String {
		format!("v2/checkout/orders/{order}")
	}

	/// The id of the payment that `capture` is of.
	pub(crate) async fn payment_of(&self, capture: SmolStr) -> Result<SmolStr> {
		self.find::<WirePayment>(
			"get capture",
			format!("v2/payments/captures/{capture}"),
		)
		.await?
		.and_then(|found| found.authorization())
		.unwrap_or(capture)
		.xok()
	}
}

impl PaymentProvider for PayPalClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::ListByTime => Some(
				"PayPal lists payments only as rows of its account's history, \
				 which leave out the last three hours: see \
				 `paypal/transactions`. Its events say what an app was paid \
				 lately, and nothing of what was paid by any other way",
			),
			_ => None,
		}
	}

	fn list(
		&self,
		scope: PaymentScope,
		_: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let PaymentScope::Order(order) = scope else {
			return Unsupported::reply(self, PaymentAbility::ListByTime);
		};
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(Self::order_path(order.as_str()));
			this.read::<WireOrder>("get order", request)
				.await?
				.payments()
				.iter()
				.map(|payment| payment.sum(this.is_sandbox)?.payment.xok())
				.collect::<Result<Vec<_>>>()?
				.xmap(Paged::whole)
				.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_payment(payment.as_str())
				.await?
				.map(|found| found.payment)
				.xok()
		})
	}

	/// PayPal refunds a capture, so of a payment taken in parts the first with
	/// enough left gives it back.
	fn send_refund(
		&self,
		refund: RefundRequest,
		token: CallToken,
	) -> Reply<Refund> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.find_payment(refund.payment.as_str())
				.await?
				.ok_or_else(|| {
					bevyhow!("there is no payment `{}`", refund.payment)
				})?;
			let capture = match found.left.as_slice() {
				// PayPal's to refuse, a repeat being answered as it was
				[(only, _)] => only,
				parts => parts
					.iter()
					.find(|(_, left)| {
						left.minor_units() >= refund.amount.minor_units()
					})
					.map(|(capture, _)| capture)
					.ok_or_else(|| {
						bevyhow!(
							"`{}` was paid in {} parts and none has {} left: \
							 refund no more than one part at a time",
							refund.payment,
							parts.len(),
							refund.amount
						)
					})?,
			};
			let answer = this
				.write::<WireRefund>(
					"refund",
					&format!("v2/payments/captures/{capture}/refund"),
					&json!({ "amount": WireMoney::write(refund.amount)? }),
					&token,
				)
				.await;
			let err = match answer {
				Ok(sent) => return sent.read(Some(refund.amount)),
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
			this.find::<WireRefund>(
				"get refund",
				format!("v2/payments/refunds/{refund}"),
			)
			.await?
			.map(|refund| refund.read(None))
			.transpose()
		})
	}

	/// The reference is the link's `product_id`, which PayPal calls "your
	/// internal identifier".
	fn send_link(
		&self,
		link: LinkRequest,
		token: CallToken,
	) -> Reply<PaymentLink> {
		let this = self.clone();
		Box::pin(async move {
			let made = this
				.write::<WirePaymentLink>(
					"create payment link",
					"v1/checkout/payment-resources",
					&json!({
						"integration_mode": "LINK",
						"type": "BUY_NOW",
						"reusable": "MULTIPLE",
						"line_items": [{
							"name": link.name,
							"product_id": link.reference,
							"unit_amount": WireMoney::write(link.price)?,
						}],
					}),
					&token,
				)
				.await?;
			PaymentLink {
				url: Url::parse(made.payment_link)?,
				id: made.id,
			}
			.xok()
		})
	}
}
