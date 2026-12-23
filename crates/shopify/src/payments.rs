//! The payments of a [`ShopifyClient`], each read from the
//! [transactions](https://shopify.dev/docs/api/admin-graphql/2026-10/objects/OrderTransaction)
//! of its order: the one it began with, and those that came of it.
use crate::documents;
use crate::orders::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
struct WireOrderPayments {
	order: Option<WirePaidOrder>,
}

#[derive(Deserialize)]
struct WirePaidOrder {
	id: SmolStr,
	#[serde(flatten)]
	buyer: WireBuyer,
	transactions: Vec<WireTransaction>,
}

/// What places a transaction in its payment.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireStep {
	id: SmolStr,
	kind: SmolStr,
	#[serde(default)]
	parent_transaction: Option<WireParent>,
}

#[derive(Clone, Deserialize)]
struct WireParent {
	id: SmolStr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireTransaction {
	#[serde(flatten)]
	step: WireStep,
	status: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	created_at: Timestamp,
	gateway: Option<SmolStr>,
	test: bool,
	amount_set: WireMoneyBag,
}

#[derive(Deserialize)]
struct WireRefundAnswer {
	refund: Option<WireRefund>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefundCreate {
	refund_create: WireRefundCreated,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefundCreated {
	refund: Option<WireRefund>,
	user_errors: Vec<WireUserError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefund {
	id: SmolStr,
	total_refunded_set: WireMoneyBag,
	transactions: Connection<WireRefundPart>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRefundPart {
	status: SmolStr,
	amount_set: WireMoneyBag,
}

/// How far a transaction got.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Progress {
	Done,
	Waiting,
	Failed,
	Unknown,
}

impl Progress {
	fn read(status: &str) -> Self {
		match status {
			"SUCCESS" => Self::Done,
			"PENDING" | "AWAITING_RESPONSE" => Self::Waiting,
			"FAILURE" | "ERROR" => Self::Failed,
			_ => Self::Unknown,
		}
	}
}

impl WireStep {
	/// Money taken, held, or taken of what was held.
	fn is_payment(&self) -> bool { self.is_hold() || self.is_taken() }
	fn is_hold(&self) -> bool {
		matches!(self.kind.as_str(), "AUTHORIZATION" | "EMV_AUTHORIZATION")
	}
	fn is_taken(&self) -> bool {
		matches!(self.kind.as_str(), "SALE" | "CAPTURE")
	}
	fn is_refund(&self) -> bool { self.kind == "REFUND" }

	/// The step of `steps` that `id` came of, itself where it began one.
	fn root<'a>(steps: &'a [&'a Self], id: &'a str) -> &'a str {
		let mut root = id;
		// a chain is no longer than there are steps, whatever is answered
		for _ in steps {
			let parent = steps
				.iter()
				.find(|step| step.id == root)
				.and_then(|step| step.parent_transaction.as_ref())
				.filter(|parent| steps.iter().any(|step| step.id == parent.id));
			match parent {
				Some(parent) => root = &parent.id,
				None => break,
			}
		}
		root
	}

	/// The step each payment among `steps` began with.
	fn roots<'a>(steps: &'a [&'a Self]) -> Vec<&'a Self> {
		steps
			.iter()
			.copied()
			.filter(|step| {
				step.is_payment() && Self::root(steps, &step.id) == step.id
			})
			.collect()
	}
}

/// A payment's own id at Shopify: its order's, and that of the transaction it
/// began with, ie `450789469:389404469`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShopifyPayment {
	order: SmolStr,
	transaction: SmolStr,
}

impl ShopifyPayment {
	fn write(order: &str, transaction: &str) -> Result<PaymentId> {
		PaymentId::parse(&format!(
			"{}:{}",
			Gid::read(order)?,
			Gid::read(transaction)?
		))
	}

	/// `None` for an id no payment here has.
	fn read(id: &PaymentId) -> Option<Self> {
		let (order, transaction) = id.as_str().split_once(':')?;
		Self {
			order: order.into(),
			transaction: transaction.into(),
		}
		.xsome()
	}

	fn order(&self) -> String { Gid::write("Order", &self.order) }
}

/// One payment, its transactions told apart.
struct PaymentSteps<'a> {
	root: &'a WireTransaction,
	/// The root among them.
	steps: Vec<&'a WireTransaction>,
	/// Refunds that name nothing they are of, in an order of one payment.
	loose: Vec<&'a WireTransaction>,
}

impl WirePaidOrder {
	/// Every payment toward the order.
	fn payments(&self) -> Vec<PaymentSteps<'_>> {
		let steps = self
			.transactions
			.iter()
			.map(|transaction| &transaction.step)
			.collect::<Vec<_>>();
		let roots = WireStep::roots(&steps)
			.into_iter()
			.map(|step| step.id.clone())
			.collect::<Vec<_>>();
		roots
			.iter()
			.filter_map(|root| {
				PaymentSteps {
					root: self
						.transactions
						.iter()
						.find(|transaction| transaction.step.id == *root)?,
					steps: self
						.transactions
						.iter()
						.filter(|transaction| {
							WireStep::root(&steps, &transaction.step.id) == root
						})
						.collect(),
					// of which payment is anybody's guess where there are two
					loose: self
						.transactions
						.iter()
						.filter(|transaction| {
							roots.len() == 1
								&& transaction.step.is_refund()
								&& WireStep::root(&steps, &transaction.step.id)
									== transaction.step.id
						})
						.collect(),
				}
				.xsome()
			})
			.collect()
	}
}

impl PaymentSteps<'_> {
	fn sum(
		&self,
		currency: Currency,
		steps: impl Iterator<Item = Result<Money>>,
	) -> Result<Money> {
		steps
			.into_iter()
			.try_fold(Money::from_minor_units(0, currency), |sum, step| {
				sum.checked_add(step?)
			})
	}

	/// What was taken, step by step, less the change a till gave of it.
	fn taken(&self) -> impl Iterator<Item = &&WireTransaction> {
		self.steps.iter().filter(|step| {
			step.step.is_taken()
				&& Progress::read(&step.status) == Progress::Done
		})
	}

	/// What went back, or is on its way, a refund not known to have failed
	/// being one.
	fn refunds(&self) -> impl Iterator<Item = &&WireTransaction> {
		self.steps.iter().chain(&self.loose).filter(|step| {
			step.step.is_refund()
				&& Progress::read(&step.status) != Progress::Failed
		})
	}

	fn read(&self, order: &str, buyer: Buyer) -> Result<Payment> {
		let whole = self.root.amount_set.read()?;
		let currency = whole.currency();
		let taken = self
			.sum(currency, self.taken().map(|step| step.amount_set.read()))?;
		let change = self.sum(
			currency,
			self.steps
				.iter()
				.filter(|step| {
					step.step.kind == "CHANGE"
						&& Progress::read(&step.status) == Progress::Done
				})
				.map(|step| step.amount_set.read()),
		)?;
		let has = |kind: &str, progress: Progress| {
			self.steps.iter().any(|step| {
				step.step.kind == kind
					&& Progress::read(&step.status) == progress
			})
		};
		let is_taken = self.taken().next().is_some();
		let status = match Progress::read(&self.root.status) {
			_ if is_taken => PaymentStatus::Paid,
			Progress::Done if has("VOID", Progress::Done) => {
				PaymentStatus::Canceled
			}
			Progress::Done if has("CAPTURE", Progress::Waiting) => {
				PaymentStatus::Pending
			}
			Progress::Done => PaymentStatus::Authorized,
			Progress::Waiting => PaymentStatus::Pending,
			Progress::Failed => PaymentStatus::Failed,
			Progress::Unknown => {
				PaymentStatus::Unknown(self.root.status.clone())
			}
		};
		Payment {
			id: ShopifyPayment::write(order, &self.root.step.id)?,
			created: self.root.created_at,
			amount: match is_taken {
				true => taken.checked_sub(change)?,
				false => whole,
			},
			refunded: self.sum(
				currency,
				self.refunds().map(|step| step.amount_set.read()),
			)?,
			status,
			buyer,
			order: Some(OrderId::parse(&Gid::read(order)?)?),
			is_test: self.root.test,
		}
		.xok()
	}

	/// `amount` as the transactions of a refund, taken from each of what was
	/// taken in turn, since a capture gives back no more than it took.
	fn refund(&self, order: &str, amount: Money) -> Result<Vec<Value>> {
		let currency = amount.currency();
		// refunds that name no capture are of any of them, so of the first
		let mut unnamed = self.sum(
			currency,
			self.refunds()
				.filter(|refund| {
					!self.taken().any(|step| Self::is_of(refund, step))
				})
				.map(|refund| refund.amount_set.read()),
		)?;
		let mut left = amount;
		let mut parts = Vec::new();
		for step in self.taken() {
			let refunded = self.sum(
				currency,
				self.refunds()
					.filter(|refund| Self::is_of(refund, step))
					.map(|refund| refund.amount_set.read()),
			)?;
			let held = step.amount_set.read()?.checked_sub(refunded)?;
			let gone = Self::least(held, unnamed);
			unnamed = unnamed.checked_sub(gone)?;
			let part = Self::least(held.checked_sub(gone)?, left);
			if part.minor_units() <= 0 {
				continue;
			}
			left = left.checked_sub(part)?;
			parts.push(value!({
				"orderId": order,
				"parentId": step.step.id.as_str(),
				"kind": "REFUND",
				"gateway": step.gateway.clone().unwrap_or_default(),
				"amount": part.to_decimal(),
			}));
		}
		match left.minor_units() {
			0 => parts.xok(),
			_ => Err(CommerceError::PastRemaining {
				asked: amount,
				remaining: amount.checked_sub(left)?,
			}
			.into()),
		}
	}

	fn is_of(refund: &WireTransaction, step: &WireTransaction) -> bool {
		refund
			.step
			.parent_transaction
			.as_ref()
			.is_some_and(|parent| parent.id == step.step.id)
	}

	/// The lesser of two amounts of one currency.
	fn least(first: Money, second: Money) -> Money {
		match first.minor_units() <= second.minor_units() {
			true => first,
			false => second,
		}
	}
}

impl WireRefund {
	/// What of it holds: the whole while none failed, and else the part that
	/// did not.
	fn read(self) -> Result<Refund> {
		let parts = self
			.transactions
			.nodes
			.iter()
			.map(|part| (Progress::read(&part.status), part))
			.collect::<Vec<_>>();
		let whole = self.total_refunded_set.read()?;
		let is_any = |progress: Progress| {
			parts.iter().any(|(held, _)| *held == progress)
		};
		let has_failed = !parts.is_empty()
			&& parts.iter().all(|(held, _)| *held == Progress::Failed);
		let amount = parts
			.iter()
			.filter(|(held, _)| has_failed || *held != Progress::Failed)
			.try_fold(
				Money::from_minor_units(0, whole.currency()),
				|sum, (_, part)| sum.checked_add(part.amount_set.read()?),
			)?;
		Refund {
			id: Gid::read(&self.id)?,
			amount: match parts.is_empty() {
				true => whole,
				false => amount,
			},
			status: if has_failed {
				RefundStatus::Failed
			} else if parts.is_empty() || is_any(Progress::Waiting) {
				RefundStatus::Pending
			} else if is_any(Progress::Unknown) {
				RefundStatus::Unknown("UNKNOWN".into())
			} else {
				RefundStatus::Succeeded
			},
		}
		.xok()
	}
}

impl ShopifyClient {
	/// The payments of an order, from the transactions a list told of it.
	pub(crate) fn payment_ids(
		order: &str,
		steps: &[WireStep],
	) -> Result<Vec<PaymentId>> {
		let steps = steps.iter().collect::<Vec<_>>();
		WireStep::roots(&steps)
			.into_iter()
			.map(|step| ShopifyPayment::write(order, &step.id))
			.collect()
	}

	async fn paid_order(&self, order: &str) -> Result<Option<WirePaidOrder>> {
		self.graph
			.read_hiding::<WireOrderPayments>(
				documents::GET_PAYMENTS,
				value!({ "id": order }),
				&WireBuyer::MAY_HIDE,
			)
			.await?
			.order
			.xok()
	}
}

impl PaymentProvider for ShopifyClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::ListByTime => Some(
				"a payment is reached through its order alone: list the \
				 orders of the time, then the payments of each",
			),
			PaymentAbility::CreateLink => Some(
				"a link of Shopify's is a checkout or a draft order's \
				 invoice, whose price tax and shipping change",
			),
			PaymentAbility::ListByOrder
			| PaymentAbility::Refund
			| PaymentAbility::ReadRefund
			| PaymentAbility::KeepsRefunds
			| PaymentAbility::Keyed => None,
		}
	}

	fn list(
		&self,
		scope: PaymentScope,
		_: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let PaymentScope::Order(id) = scope else {
			return Unsupported::reply(self, PaymentAbility::ListByTime);
		};
		let this = self.clone();
		Box::pin(async move {
			let found = this.paid_order(&Gid::write("Order", &id)).await?;
			let Some(order) = found else {
				return Err(this.graph.error(
					documents::GET_PAYMENTS,
					ApiFailure::new(
						ApiFailureKind::NotFound,
						format!("there is no order `{id}`"),
					),
				));
			};
			let payments = order
				.payments()
				.iter()
				.map(|payment| {
					// each says who the one buyer is
					payment.read(&order.id, order.buyer.clone().read()?)
				})
				.collect::<Result<Vec<_>>>()?;
			Paged::whole(payments).xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(id) = ShopifyPayment::read(&payment) else {
				return None.xok();
			};
			let Some(order) = this.paid_order(&id.order()).await? else {
				return None.xok();
			};
			let transaction = Gid::write("OrderTransaction", &id.transaction);
			order
				.payments()
				.into_iter()
				.find(|payment| payment.root.step.id == transaction)
				.map(|payment| {
					payment.read(&order.id, order.buyer.clone().read()?)
				})
				.transpose()
		})
	}

	fn send_refund(
		&self,
		refund: RefundRequest,
		token: CallToken,
	) -> Reply<Refund> {
		/// How long Shopify keeps a key, by
		/// [idempotency](https://shopify.dev/docs/api/usage/idempotent-requests).
		const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
		let this = self.clone();
		Box::pin(async move {
			let missing =
				|| bevyhow!("there is no payment `{}`", refund.payment);
			// 1. what it is to be taken from
			let id =
				ShopifyPayment::read(&refund.payment).ok_or_else(missing)?;
			let order =
				this.paid_order(&id.order()).await?.ok_or_else(missing)?;
			let transaction = Gid::write("OrderTransaction", &id.transaction);
			let parts = order
				.payments()
				.iter()
				.find(|payment| payment.root.step.id == transaction)
				.ok_or_else(missing)?
				.refund(&order.id, refund.amount)?;
			// 2. money alone, no item being said to have come back
			let answer = this
				.graph
				.write::<WireRefundCreate>(
					documents::CREATE_REFUND,
					value!({
						"key": token.vendor_key().to_string(),
						"input": {
							"orderId": order.id.as_str(),
							"currency":
								refund.amount.currency().to_string(),
							"notify": false,
							"transactions": parts,
						},
					}),
					Resend::Keyed {
						until: Timestamp::now() + KEPT,
					},
				)
				.await?
				.refund_create;
			let Some(failure) = WireUserError::failure(answer.user_errors)
			else {
				return answer
					.refund
					.ok_or_else(|| {
						this.graph.error(
							documents::CREATE_REFUND,
							ApiFailure::new(
								ApiFailureKind::OutcomeUnknown,
								"neither a refund nor a refusal came: read \
								 the payment again",
							),
						)
					})?
					.read();
			};
			// 3. refused for what another refund left, which is read again
			// rather than taken from the words of a refusal
			if let Ok(Some(now)) =
				PaymentProvider::get(&this, refund.payment.clone()).await
				&& now.refunded != refund.refunded_before
			{
				return Err(CommerceError::RefundedChanged {
					expected: refund.refunded_before,
					found: now.refunded,
				}
				.into());
			}
			Err(this.graph.error(documents::CREATE_REFUND, failure))
		})
	}

	fn get_refund(
		&self,
		_: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let this = self.clone();
		Box::pin(async move {
			this.graph
				.read::<WireRefundAnswer>(
					documents::GET_REFUND,
					value!({ "id": Gid::write("Refund", refund) }),
				)
				.await?
				.refund
				.map(WireRefund::read)
				.transpose()
		})
	}
}
