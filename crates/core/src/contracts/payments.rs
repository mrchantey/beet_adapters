//! Payments: money a buyer gave, refunding it, and links to be paid at.
//!
//! A refund to a destination the caller names, ie Square's unlinked refund, and
//! any call charging a saved card are never offered.
use super::orders::time_range;
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	/// Composed with the order's id where a payment lives inside one.
	pub struct PaymentId;
}

/// The payments one account took.
pub trait PaymentProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str>;

	/// By time needs [`PaymentAbility::ListByTime`], by order
	/// [`PaymentAbility::ListByOrder`].
	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>>;
	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>>;

	// by ability

	/// Called only by [`Payments::refund`].
	fn send_refund(
		&self,
		refund: RefundRequest,
		token: CallToken,
	) -> Reply<Refund> {
		let _ = (refund, token);
		Unsupported::reply(self, PaymentAbility::Refund)
	}
	/// A refund of `payment` by the id its sending answered, needing
	/// [`PaymentAbility::ReadRefund`]. Called only by [`Payments::refund`],
	/// where one is asked for again.
	fn get_refund(
		&self,
		payment: PaymentId,
		refund: SmolStr,
	) -> Reply<Option<Refund>> {
		let _ = (payment, refund);
		Unsupported::reply(self, PaymentAbility::ReadRefund)
	}
	/// The ids of every refund of `payment` held now, asked of a product that
	/// lacks [`PaymentAbility::KeepsRefunds`]. Called only by
	/// [`Payments::refund`].
	fn held_refunds(&self, payment: PaymentId) -> Reply<Vec<SmolStr>> {
		let _ = payment;
		Unsupported::reply(self, PaymentAbility::ReadRefund)
	}
	/// Called only by [`Payments::create_link`].
	fn send_link(
		&self,
		link: LinkRequest,
		token: CallToken,
	) -> Reply<PaymentLink> {
		let _ = (link, token);
		Unsupported::reply(self, PaymentAbility::CreateLink)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum PaymentAbility {
	ListByTime,
	ListByOrder,
	Refund,
	/// A refund is read back, so one that failed after it was taken can be asked
	/// for again.
	ReadRefund,
	/// A refund stays for good, one that failed too. Without it one that has
	/// gone may have paid the buyer or not, so nothing more is sent toward its
	/// payment, and what was tried says where to look.
	KeepsRefunds,
	CreateLink,
	/// The vendor itself honors the token of a refund. Without it a refund is a
	/// person's alone.
	Keyed,
}

/// Made in a range, or toward an order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum PaymentScope {
	Made(TimeRange),
	Order(OrderId),
}

/// Money a buyer gave, whatever was bought, once: an authorization and its
/// capture are one payment. A donation is one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Payment {
	pub id: PaymentId,
	pub created: Timestamp,
	pub status: PaymentStatus,
	pub amount: Money,
	/// The total refunded so far, a refund still pending included.
	pub refunded: Money,
	pub buyer: Buyer,
	pub order: Option<OrderId>,
	pub is_test: bool,
}

/// `Authorized` is held on the buyer's card, not taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum PaymentStatus {
	Pending,
	Authorized,
	Paid,
	Failed,
	Canceled,
	Unknown(SmolStr),
}

/// There is no default amount. Refused where `refunded_before`, as it stood
/// when this was decided, no longer holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RefundRequest {
	pub payment: PaymentId,
	pub amount: Money,
	pub refunded_before: Money,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Refund {
	pub id: SmolStr,
	pub amount: Money,
	pub status: RefundStatus,
}

/// `Pending` may still fail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RefundStatus {
	Pending,
	Succeeded,
	Failed,
	Unknown(SmolStr),
}

/// `reference` is the caller's own name for it, ie `invoice-1042`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LinkRequest {
	pub name: SmolStr,
	pub price: Money,
	pub reference: SmolStr,
}

/// Anyone holding the url can pay it, perhaps more than once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PaymentLink {
	pub id: SmolStr,
	pub url: Url,
}

/// Why a shop's records or a payment could not be had, nothing being sent.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CommerceError {
	/// Orders before this cannot be read.
	#[error("orders before {} cannot be read", .reaches.format_iso8601())]
	HistoryLimit { reaches: Timestamp },
	#[error(
		"{found} of the payment is refunded, not {expected}: read it again and \
		 decide again"
	)]
	RefundedChanged { expected: Money, found: Money },
	#[error("{asked} is past the {remaining} left to refund")]
	PastRemaining { asked: Money, remaining: Money },
	/// Not paid, or paid in another currency.
	#[error(
		"the payment is not refundable in this currency, its status {status:?}"
	)]
	NotRefundable { status: PaymentStatus },
}

contract_handle! {
	/// The payments of the product it was landed by.
	pub struct Payments(PaymentProvider, PaymentAbility);
	fn get(payment: PaymentId) -> Option<Payment>;
}

impl Payments {
	/// The act a refund's receipt is of.
	const REFUND: &'static str = "payments/refund";

	/// [`PaymentProvider::list`].
	pub fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let ability = match &scope {
			PaymentScope::Made(_) => PaymentAbility::ListByTime,
			PaymentScope::Order(_) => PaymentAbility::ListByOrder,
		};
		if let Err(err) = self.require(ability) {
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider.list(scope, page)
	}

	/// Read the payment, check it, then send one request under a token derived
	/// from all it says.
	///
	/// Two asked at once under one decision are one refund, the second answered
	/// as the first now stands, or as `Pending` where the vendor's refunds are
	/// not read back. One that failed since is no refund, so asked for again it
	/// is sent anew.
	///
	/// # Errors
	/// Errors with a [`CommerceError`] where the payment no longer allows it, and
	/// with [`ApiFailureKind::OutcomeUnknown`], nothing being sent, where the
	/// vendor holds one sent before no longer.
	pub async fn refund(&self, refund: RefundRequest) -> Result<Refund> {
		self.require(PaymentAbility::Refund)?;
		let payment =
			self.get(refund.payment.clone()).await?.ok_or_else(|| {
				bevyhow!("there is no payment `{}`", refund.payment)
			})?;
		refund.check(&payment)?;
		self.check_held(&refund.payment).await?;
		// those sent for this decision that failed, each making the next its own
		let mut failed = Vec::<SmolStr>::new();
		loop {
			let (answer, is_repeat) =
				self.refund_once(&refund, &failed).await?;
			if !is_repeat || answer.status != RefundStatus::Failed {
				return answer.xok();
			}
			failed.push(answer.id);
		}
	}

	/// Refuse a payment one of whose refunds has gone, where that says nothing
	/// of what became of it.
	async fn check_held(&self, payment: &PaymentId) -> Result {
		let (Some(tried), Some(receipts)) = (
			self.provider.lacks(PaymentAbility::KeepsRefunds),
			&self.receipts,
		) else {
			return OK;
		};
		let sent = receipts.about(payment.as_str()).made(Self::REFUND).await?;
		if sent.is_empty() {
			return OK;
		}
		let held = self.provider.held_refunds(payment.clone()).await?;
		match sent.iter().find(|sent| !held.contains(sent)) {
			Some(gone) => {
				Self::vanished(self.provider.id(), gone, tried).xmap(Err)
			}
			None => OK,
		}
	}

	fn vanished(product: &str, refund: &str, tried: &'static str) -> BevyError {
		ApiError {
			product: product.into(),
			action: Self::REFUND.into(),
			failure: ApiFailure::new(
				ApiFailureKind::OutcomeUnknown,
				format!(
					"the refund `{refund}` was sent and is gone, and nothing \
					 more is sent toward its payment: {tried}"
				),
			),
		}
		.into()
	}

	/// The refund sent for this decision after those that `failed`, and whether
	/// it had been sent before.
	async fn refund_once(
		&self,
		refund: &RefundRequest,
		failed: &[SmolStr],
	) -> Result<(Refund, bool)> {
		let (sender, reader) = (self.provider.clone(), self.provider.clone());
		let is_read = self.supports(PaymentAbility::ReadRefund);
		let forgets = self.provider.lacks(PaymentAbility::KeepsRefunds);
		let (sent, asked) = (refund.clone(), refund.clone());
		CallReceipts::once(
			self.receipts
				.as_ref()
				.map(|receipts| receipts.about(refund.payment.as_str()))
				.as_ref(),
			Self::REFUND,
			CallToken::derive(&(refund, failed))?,
			refund.clone(),
			move |token| {
				let sent = sender.send_refund(sent, token);
				Box::pin(async move { (sent.await?, false).xok() })
			},
			|(sent, _)| vec![sent.id.clone()],
			move |ids| {
				Box::pin(async move {
					let [id] = ids.as_slice() else {
						bevybail!("the receipt names no refund");
					};
					let found = match is_read {
						true => {
							reader.get_refund(asked.payment, id.clone()).await?
						}
						false => None,
					};
					if let (true, None, Some(tried)) =
						(is_read, &found, forgets)
					{
						return Err(Self::vanished(reader.id(), id, tried));
					}
					// one just sent may not be listed yet
					let held = found.unwrap_or_else(|| Refund {
						id: id.clone(),
						amount: asked.amount,
						status: RefundStatus::Pending,
					});
					(held, true).xok()
				})
			},
		)
		.await
	}

	/// A link to be paid at, the same one for the same request.
	pub async fn create_link(&self, link: LinkRequest) -> Result<PaymentLink> {
		self.require(PaymentAbility::CreateLink)?;
		if link.price.minor_units() <= 0 {
			bevybail!("a payment link asks for more than {}", link.price);
		}
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"payments/create-link",
			CallToken::derive(&link)?,
			link.clone(),
			move |token| provider.send_link(link, token),
			// the url too, no vendor's link being read back here
			|link| vec![link.id.clone(), link.url.to_string().into()],
			move |ids| {
				Box::pin(async move {
					let [id, url] = ids.as_slice() else {
						bevybail!("the receipt names no payment link");
					};
					PaymentLink {
						id: id.clone(),
						url: Url::parse(url)?,
					}
					.xok()
				})
			},
		)
		.await
	}
}

impl RefundRequest {
	/// Whether `payment`, as it now is, allows this.
	fn check(&self, payment: &Payment) -> Result {
		if payment.status != PaymentStatus::Paid
			|| payment.amount.currency() != self.amount.currency()
		{
			return Err(CommerceError::NotRefundable {
				status: payment.status.clone(),
			}
			.into());
		}
		if payment.refunded != self.refunded_before {
			return Err(CommerceError::RefundedChanged {
				expected: self.refunded_before,
				found: payment.refunded,
			}
			.into());
		}
		if self.amount.minor_units() <= 0 {
			bevybail!("a refund is of more than {}", self.amount);
		}
		let remaining = payment.amount.checked_sub(payment.refunded)?;
		if self.amount.minor_units() > remaining.minor_units() {
			return Err(CommerceError::PastRemaining {
				asked: self.amount,
				remaining,
			}
			.into());
		}
		Ok(())
	}
}

impl RefundRequest {
	/// This against the `payment` it names, for whoever is asked to consent to
	/// it.
	fn line(&self, payment: &Payment) -> String {
		format!(
			"{} back to {}, of the {} paid on {}, {} of it refunded before",
			self.amount,
			payment.buyer.line(),
			payment.amount,
			Date::from(payment.created),
			payment.refunded
		)
	}
}

impl Buyer {
	/// Their name and email, as far as either is known.
	fn line(&self) -> String {
		match (&self.name, &self.email) {
			(Some(name), Some(email)) => format!("{name} <{email}>"),
			(Some(known), None) | (None, Some(known)) => known.to_string(),
			(None, None) => "a buyer the product does not name".into(),
		}
	}
}

impl Contract for Payments {
	const PREFIX: &'static str = "payments";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<PaymentsList>("payments/list"),
			Verb::read::<PaymentsGet>("payments/get"),
			Verb::shared::<PaymentsCreateLink>("payments/create-link"),
			Verb::money::<PaymentsRefund>("payments/refund")
				.and(VerbLabel::Shared)
				.and(VerbLabel::Permanent)
				.repeatable_where(|route| Box::pin(repeats_untold(route)))
				.shows(describe_refund),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The payments made in a range or toward an order, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PaymentsList(
	/// Made at or after this, ie `2026-07-01`.
	#[param]
	since: Option<PrecisionDate>,
	/// Made before this (default now).
	#[param]
	until: Option<PrecisionDate>,
	/// The order they were made toward, in place of a range.
	#[param]
	order: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let scope = match (since, order) {
		(Some(since), None) => PaymentScope::Made(time_range(since, until)?),
		(None, Some(order)) if until.is_none() => {
			PaymentScope::Order(OrderId::parse(&order)?)
		}
		_ => bevybail!("name either `--since` or `--order`"),
	};
	let payments = Payments::of(&cx.caller)
		.await?
		.list(scope, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &payments)
}

/// One payment, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PaymentsGet(
	/// The payment's id.
	#[param(path)]
	payment: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let payment = Payments::of(&cx.caller)
		.await?
		.get(PaymentId::parse(&payment)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &payment)
}

/// Create a link anyone holding it can pay, the same one for the same request.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PaymentsCreateLink(
	cx: ActionContext<LinkRequest>,
) -> Result<MediaBytes> {
	let payments = Payments::of(&cx.caller).await?;
	let link = payments.create_link(cx.input).await?;
	MediaBytes::serialize(MediaType::Json, &link)
}

/// Refund a payment, or part of it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PaymentsRefund(
	cx: ActionContext<RefundRequest>,
) -> Result<MediaBytes> {
	let payments = Payments::of(&cx.caller).await?;
	let refund = payments.refund(cx.input).await?;
	MediaBytes::serialize(MediaType::Json, &refund)
}

/// Whether the vendor cannot tell a refund asked twice from two, so that an
/// agent may ask for none.
async fn repeats_untold(route: AsyncEntity) -> Result<bool> {
	let payments = Payments::of(&route).await?;
	(!payments.supports(PaymentAbility::Keyed)).xok()
}

/// The payment, amount and buyer of the refund a call asks, refused here where
/// [`Payments::refund`] would refuse it.
async fn describe_refund(cx: ActionContext<Request>) -> Result<String> {
	let refund = cx.input.body.into_json::<RefundRequest>().await?;
	let payment = Payments::of(&cx.caller)
		.await?
		.get(refund.payment.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no payment `{}`", refund.payment))?;
	refund.check(&payment)?;
	refund.line(&payment).xok()
}

#[cfg(test)]
mod test {
	use super::*;

	fn aud(minor_units: i64) -> Money {
		Money::from_minor_units(minor_units, Currency::parse("AUD").unwrap())
	}

	fn payment() -> Payment {
		Payment {
			id: PaymentId::parse("pay-1").unwrap(),
			created: Timestamp::from_secs(0),
			status: PaymentStatus::Paid,
			amount: aud(5000),
			refunded: aud(1000),
			buyer: default(),
			order: None,
			is_test: true,
		}
	}

	fn check(
		amount: Money,
		refunded_before: Money,
		payment: Payment,
	) -> Result {
		RefundRequest {
			payment: payment.id.clone(),
			amount,
			refunded_before,
		}
		.check(&payment)
	}

	fn error(result: Result) -> CommerceError {
		result
			.unwrap_err()
			.downcast_ref::<CommerceError>()
			.unwrap()
			.clone()
	}

	#[beet::test]
	fn refunds_what_is_left() {
		check(aud(4000), aud(1000), payment()).xpect_ok();
		error(check(aud(4001), aud(1000), payment())).xpect_eq(
			CommerceError::PastRemaining {
				asked: aud(4001),
				remaining: aud(4000),
			},
		);
		check(aud(0), aud(1000), payment()).xpect_err();
		check(aud(-5), aud(1000), payment()).xpect_err();
	}

	#[beet::test]
	fn a_refund_says_whose_money_it_is() {
		let paid = Payment {
			buyer: Buyer {
				name: Some("Ann".into()),
				email: Some("ann@beet.example".into()),
				..default()
			},
			..payment()
		};
		let refund = RefundRequest {
			payment: paid.id.clone(),
			amount: aud(4000),
			refunded_before: aud(1000),
		};
		refund.line(&paid).xpect_eq(
			"40.00 AUD back to Ann <ann@beet.example>, of the 50.00 AUD paid \
			 on 1970-01-01, 10.00 AUD of it refunded before",
		);
		refund.line(&payment()).xpect_contains("does not name");
	}

	/// A second click decides on a payment that has changed.
	#[beet::test]
	fn refuses_a_payment_refunded_since() {
		error(check(aud(1000), aud(0), payment())).xpect_eq(
			CommerceError::RefundedChanged {
				expected: aud(0),
				found: aud(1000),
			},
		);
	}

	#[beet::test]
	fn refuses_what_was_never_paid() {
		let held = Payment {
			status: PaymentStatus::Authorized,
			..payment()
		};
		error(check(aud(1000), aud(1000), held)).xpect_eq(
			CommerceError::NotRefundable {
				status: PaymentStatus::Authorized,
			},
		);
		let yen =
			Money::from_minor_units(1000, Currency::parse("JPY").unwrap());
		check(yen, aud(1000), payment()).xpect_err();
	}
}
