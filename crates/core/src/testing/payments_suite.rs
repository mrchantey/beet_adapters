//! The suite of [`Payments`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`Payments`].
#[derive(Debug, Clone)]
pub struct PaymentMockIds {
	/// Every payment, over at least three pages where the product lists them by
	/// time, no two made in the same second and none a year ago or more.
	pub payments: Vec<PaymentId>,
	/// One of `payments`, paid, of a thousand minor units or more and none of
	/// it refunded, which the suite refunds.
	pub paid: PaymentId,
	/// One of `payments` held on the buyer's card and never taken, `None` where
	/// the product shows none.
	pub held: Option<PaymentId>,
	/// An order and every payment toward it, `None` where the product lacks
	/// [`PaymentAbility::ListByOrder`].
	pub order: Option<(OrderId, Vec<PaymentId>)>,
	/// Turns the refund of this id away, as a buyer's bank may after it was
	/// taken, and forgets it where the product lacks
	/// [`PaymentAbility::KeepsRefunds`]. `None` where the product lacks
	/// [`PaymentAbility::ReadRefund`].
	pub fail_refund: Option<FailMockRefund>,
	/// `None` where the product lacks [`PaymentAbility::CreateLink`].
	pub links: Option<PaymentMockLinks>,
}

/// Has a mock turn away a refund it took, by the refund's id.
#[derive(Clone)]
pub struct FailMockRefund(Arc<dyn Fn(&str) + Send + Sync>);

impl FailMockRefund {
	/// Turned away by `fail`.
	pub fn new(fail: impl 'static + Fn(&str) + Send + Sync) -> Self {
		Self(Arc::new(fail))
	}
}

impl core::fmt::Debug for FailMockRefund {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "FailMockRefund")
	}
}

/// What a mock says of the links made at it, which no contract reads back.
#[derive(Clone)]
pub struct PaymentMockLinks {
	/// How many it holds as this request asked, by its reference and price.
	pub made: Arc<dyn Fn(&LinkRequest) -> usize + Send + Sync>,
	/// Whether the vendor honors a token for a link, which
	/// [`PaymentAbility::Keyed`] says of a refund alone.
	pub is_keyed: bool,
}

impl core::fmt::Debug for PaymentMockLinks {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "PaymentMockLinks(is_keyed: {})", self.is_keyed)
	}
}

impl ContractSuite for Payments {
	type MockIds = PaymentMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = PaymentsSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.by_time().await?;
			suite.by_order().await?;
			suite.reads().await?;
			suite.refunds().await?;
			suite.links().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct PaymentsSuite {
	checks: ContractChecks,
	handle: Payments,
	ids: PaymentMockIds,
}

/// How much of the one payment refunded is refunded, act by act.
#[derive(Default)]
struct RefundTally {
	/// What it was when last known.
	now: i64,
	/// What it was before the act of this number.
	before: HashMap<usize, i64>,
}

impl PaymentsSuite {
	/// What each act refunds, in minor units.
	const PART: i64 = 5;

	/// Every payment is listed once, and a range holds its first instant and
	/// not its last.
	async fn by_time(&self) -> Result {
		const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let now = Timestamp::now();
		let since = now - YEAR;
		// the clock of what was made a moment ago is not ours
		let until = now + Duration::from_secs(60);
		let list = |since: Timestamp, until: Timestamp| {
			move |page| {
				handle
					.list(PaymentScope::Made(TimeRange { since, until }), page)
			}
		};
		if !handle.supports(PaymentAbility::ListByTime) {
			checks
				.ability("list by time", false, list(since, until)(None))
				.await?;
			return OK;
		}
		let mut all = checks.pages("list", list(since, until)).await?;
		Self::is_whole("list", &ids.payments, &all)?;
		// each part of it, the payment between being the second's
		all.sort_by_key(|payment| payment.created);
		let middle = all[all.len() / 2].created;
		for (part, since, until) in [
			("before a payment", since, middle),
			("from a payment on", middle, until),
		] {
			let listed = checks.listing("list", list(since, until)).await?;
			let expected = all
				.iter()
				.filter(|payment| {
					payment.created >= since && payment.created < until
				})
				.map(|payment| payment.id.clone())
				.collect::<Vec<_>>();
			Self::is_whole(
				&format!("list` of the range {part}, `list"),
				&expected,
				&listed,
			)?;
		}
		checks.read("list", || list(since, until)(None)).await?;
		// a listing and a read are of one payment
		let listed = all.iter().find(|payment| payment.id == ids.paid);
		let read = self.read(&ids.paid).await?;
		self.expect("list", "payment as it reads", listed == Some(&read))
	}

	/// The payments toward an order, and no others.
	async fn by_order(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let list = |order: OrderId| {
			move |page| handle.list(PaymentScope::Order(order.clone()), page)
		};
		let is_supported = handle.supports(PaymentAbility::ListByOrder);
		match &ids.order {
			Some((order, payments)) if is_supported => {
				let list = list(order.clone());
				let listed = checks.listing("list by order", &list).await?;
				Self::is_whole("list by order", payments, &listed)?;
				self.expect(
					"list by order",
					"order",
					listed
						.iter()
						.all(|payment| payment.order.as_ref() == Some(order)),
				)?;
				checks.read("list by order", || list(None)).await?;
				checks.missing_parent("list by order", || list(None)).await
			}
			None if !is_supported => {
				let order = OrderId::parse("conformance")?;
				checks
					.ability("list by order", false, list(order)(None))
					.await?;
				OK
			}
			_ => bevybail!(
				"give the mock an order where its product has `ListByOrder`, \
				 and none where it lacks it"
			),
		}
	}

	/// One payment, met by every way a vendor refuses a read.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let get = || handle.get(ids.paid.clone());
		checks.read("get", get).await?;
		checks.missing("get", get).await?;
		for payment in &ids.payments {
			let read = self.read(payment).await?;
			self.expect("get", "payment by its id", read.id == *payment)?;
			self.expect(
				"get",
				"one currency",
				read.amount.currency() == read.refunded.currency(),
			)?;
		}
		let Some(held) = &ids.held else {
			return OK;
		};
		let status = self.read(held).await?.status;
		self.expect(
			"get",
			"`Authorized` for money held",
			status == PaymentStatus::Authorized,
		)
	}

	/// Money goes back once for each decision, however often it is asked and
	/// whatever becomes of the reply.
	async fn refunds(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let paid = self.read(&ids.paid).await?;
		let currency = paid.amount.currency();
		let money = |minor| Money::from_minor_units(minor, currency);
		let ask = |amount: i64, before: i64| {
			let handle = handle.clone();
			let refund = RefundRequest {
				payment: ids.paid.clone(),
				amount: money(amount),
				refunded_before: money(before),
			};
			Box::pin(async move { handle.refund(refund).await })
				as Reply<Refund>
		};
		if !handle.supports(PaymentAbility::Refund) {
			checks.ability("refund", false, ask(Self::PART, 0)).await?;
			return OK;
		}
		self.expect(
			"get",
			"payment to refund, paid and never refunded",
			paid.status == PaymentStatus::Paid
				&& paid.refunded == money(0)
				&& paid.amount.minor_units() >= 1_000,
		)?;

		// 1. a part of it, which the payment then says
		let sent = checks.ok("refund", ask(Self::PART, 0).await)?;
		self.expect("refund", "amount", sent.amount == money(Self::PART))?;
		self.expect("refund", "state", sent.status != RefundStatus::Failed)?;
		self.is_refunded(&paid, Self::PART).await?;
		// and the same decision again, once the bank has turned that one away
		let is_kept = handle.supports(PaymentAbility::KeepsRefunds);
		match (
			&ids.fail_refund,
			handle.supports(PaymentAbility::ReadRefund),
		) {
			// one gone for good is the last asked for, as 6 has it
			(Some(_), true) if !is_kept => {}
			(Some(FailMockRefund(fail)), true) => {
				fail(&sent.id);
				self.is_refunded(&paid, 0).await?;
				let anew = checks.ok("refund", ask(Self::PART, 0).await)?;
				if anew.id == sent.id {
					bevybail!(
						"`refund` asked for again after it failed was answered \
						 with the one that failed, and none was sent"
					);
				}
				self.is_refunded(&paid, Self::PART).await?;
			}
			(None, false) => {}
			_ => bevybail!(
				"give the mock its `fail_refund` where its product has \
				 `ReadRefund`, and none where it lacks it"
			),
		}

		// 2. the same decision again, the payment having changed since
		match ask(Self::PART, 0).await {
			Err(err)
				if matches!(
					err.downcast_ref::<CommerceError>(),
					Some(CommerceError::RefundedChanged { .. })
				) => {}
			_ => bevybail!(
				"`refund` was asked twice for one decision and answered no \
				 `RefundedChanged`"
			),
		}
		self.is_refunded(&paid, Self::PART).await?;

		// 3. two at once under one decision
		let before = Self::PART;
		let both =
			async_ext::join_all([ask(before, before), ask(before, before)])
				.await;
		if both.iter().all(Result::is_err) {
			bevybail!("`refund` asked for twice at once was never sent");
		}
		self.is_refunded(&paid, Self::PART * 2).await?;

		// 4. any one of its replies lost or malformed
		let tally = Arc::new(Mutex::new(RefundTally {
			now: Self::PART * 2,
			..default()
		}));
		checks
			.spoiled(
				"refund",
				handle.supports(PaymentAbility::Keyed),
				|act, _| {
					let before = {
						let mut tally = Self::lock(&tally);
						let now = tally.now;
						tally.before.insert(act, now);
						now
					};
					let (refund, tally) =
						(ask(Self::PART, before), tally.clone());
					Box::pin(async move {
						let sent = refund.await?;
						Self::lock(&tally).now = before + Self::PART;
						sent.xok()
					})
				},
				|act| {
					let payment = handle.get(ids.paid.clone());
					let tally = tally.clone();
					Box::pin(async move {
						let payment = payment
							.await?
							.ok_or_else(|| bevyhow!("the payment is gone"))?;
						let mut tally = Self::lock(&tally);
						tally.now = payment.refunded.minor_units();
						let sent = tally.now - tally.before[&act];
						((sent / Self::PART) as usize).xok()
					})
				},
			)
			.await?;

		// 5. all that is left, after which it is still a payment that was paid
		let refunded = self.read(&ids.paid).await?.refunded.minor_units();
		let whole = paid.amount.minor_units();
		let left = whole - refunded;
		let last = checks.ok("refund", ask(left, refunded).await)?;
		self.is_refunded(&paid, whole).await?;

		// 6. one that has gone, which may have paid the buyer, is not sent
		// again, whether as the same decision or as another
		let Some(FailMockRefund(forget)) =
			ids.fail_refund.as_ref().filter(|_| !is_kept)
		else {
			return OK;
		};
		forget(&last.id);
		for amount in [left, Self::PART] {
			match ask(amount, refunded).await {
				Err(err)
					if err.downcast_ref::<ApiError>().is_some_and(|err| {
						err.failure.kind == ApiFailureKind::OutcomeUnknown
					}) => {}
				_ => bevybail!(
					"`refund` was asked for after one that has gone and \
					 answered no `OutcomeUnknown`"
				),
			}
			self.is_refunded(&paid, refunded).await?;
		}
		OK
	}

	/// A link is made as asked, once for each request.
	async fn links(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let currency = self.read(&ids.paid).await?.amount.currency();
		let request = |act: usize| LinkRequest {
			name: format!("Conformance {act}").into(),
			// whole units, which is all some currencies have
			price: Money::from_minor_units(4_200, currency),
			reference: format!("conformance-{act}").into(),
		};
		let ask = |act: usize| {
			let (handle, link) = (handle.clone(), request(act));
			Box::pin(async move { handle.create_link(link).await })
				as Reply<PaymentLink>
		};
		let is_supported = handle.supports(PaymentAbility::CreateLink);
		let links = match &ids.links {
			Some(links) if is_supported => links,
			None if !is_supported => {
				checks
					.ability("create link", false, ask(checks.next_act()))
					.await?;
				return OK;
			}
			_ => bevybail!(
				"give the mock its links where its product has `CreateLink`, \
				 and none where it lacks it"
			),
		};
		// 1. as asked, and the same one for the same request
		let act = checks.next_act();
		let link = checks.ok("create link", ask(act).await)?;
		let again = checks.ok("create link", ask(act).await)?;
		self.expect("create link", "same link again", link == again)?;
		self.expect(
			"create link",
			"address to be paid at",
			link.url.to_string().starts_with("https://"),
		)?;
		let made = (links.made)(&request(act));
		self.expect("create link", "reference and price", made > 0)?;
		// 2. once
		checks
			.act(
				"create link",
				links.is_keyed,
				|act, _| ask(act),
				|act| {
					let made = (links.made)(&request(act));
					Box::pin(async move { made.xok() })
				},
			)
			.await
	}

	// ---- what the checks are made of ----

	/// `paid` is as it was, but that this much of it is refunded.
	async fn is_refunded(&self, paid: &Payment, minor_units: i64) -> Result {
		let expected = Payment {
			refunded: Money::from_minor_units(
				minor_units,
				paid.amount.currency(),
			),
			..paid.clone()
		};
		let read = self.read(&paid.id).await?;
		if read.refunded != expected.refunded {
			bevybail!(
				"after `refund`, {} of the payment reads as refunded, not {}",
				read.refunded,
				expected.refunded
			);
		}
		self.expect("refund", "payment, otherwise unchanged", read == expected)
	}

	/// The payment as it reads now, which must be there.
	async fn read(&self, payment: &PaymentId) -> Result<Payment> {
		let read = self.handle.get(payment.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) => read.xok(),
			None => bevybail!("`get` finds no payment `{payment}`"),
		}
	}

	/// `listed` is all of `held`, each once.
	fn is_whole(what: &str, held: &[PaymentId], listed: &[Payment]) -> Result {
		match listed.len() == held.len()
			&& held
				.iter()
				.all(|held| listed.iter().any(|listed| listed.id == *held))
		{
			true => OK,
			false => bevybail!(
				"`{what}` listed {} of the {} payments its mock holds, or \
				 others",
				listed.len(),
				held.len()
			),
		}
	}

	fn lock(
		tally: &Mutex<RefundTally>,
	) -> std::sync::MutexGuard<'_, RefundTally> {
		tally.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::MutexGuard;

	// ---- the adapter ----

	/// Its till, which does all a till may, its vendor honoring no key.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeTill>)]
	struct OfficeTill {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: OfficeFlaw,
		/// Whether its vendor lets go of a refund that failed.
		#[reflect(default)]
		forgets: bool,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for OfficeTill {
		const ID: &'static str = "office_till";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(Payments::new(OfficeTakings {
				api: OfficeApi(api),
				flaw: self.flaw,
				forgets: self.forgets,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeTakings {
		api: OfficeApi,
		flaw: OfficeFlaw,
		forgets: bool,
	}

	impl ProductProvider for OfficeTakings {
		fn id(&self) -> &'static str { "office_till" }
		fn describe(&self) -> String { "office till".into() }
	}

	impl PaymentProvider for OfficeTakings {
		fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
			match ability {
				PaymentAbility::Keyed => Some("no key is documented"),
				PaymentAbility::KeepsRefunds => {
					self.forgets.then_some("look in the till")
				}
				_ => None,
			}
		}
		fn list(
			&self,
			scope: PaymentScope,
			page: Option<PageCursor>,
		) -> Reply<Paged<Payment>> {
			let scope = match (self.flaw, scope) {
				// the day it ends on, not the instant
				(OfficeFlaw::ForgetsFilters, PaymentScope::Made(range)) => {
					PaymentScope::Made(TimeRange {
						until: range.until + Duration::from_secs(86_400),
						..range
					})
				}
				(_, scope) => scope,
			};
			self.api
				.call("payments", json!([scope, page]), Resend::Safe)
		}
		fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
			self.api.find("payment", json!(payment))
		}
		fn send_refund(
			&self,
			refund: RefundRequest,
			_: CallToken,
		) -> Reply<Refund> {
			self.api.call("refund", json!(refund), self.flaw.resend())
		}
		fn get_refund(
			&self,
			_: PaymentId,
			refund: SmolStr,
		) -> Reply<Option<Refund>> {
			match self.flaw {
				OfficeFlaw::Drops => Box::pin(async { None.xok() }),
				_ => self.api.find("refunded", json!(refund)),
			}
		}
		fn held_refunds(&self, payment: PaymentId) -> Reply<Vec<SmolStr>> {
			self.api.call("held", json!(payment), Resend::Safe)
		}
		fn send_link(
			&self,
			link: LinkRequest,
			_: CallToken,
		) -> Reply<PaymentLink> {
			self.api.call("link", json!(link), self.flaw.resend())
		}
	}

	// ---- its mock ----

	/// Seven payments a day apart, two toward one order and one only held.
	#[derive(Clone)]
	struct TillMock(Arc<Mutex<TillState>>);

	struct TillState {
		payments: Vec<Payment>,
		links: Vec<LinkRequest>,
		/// Each, and the payment it is of.
		refunds: Vec<(PaymentId, Refund)>,
		/// Whether one turned away is held no longer.
		forgets: bool,
	}

	impl TillMock {
		fn new(forgets: bool) -> Self {
			let usd = |minor| {
				Money::from_minor_units(minor, Currency::parse("USD").unwrap())
			};
			let payment = |index: u64| Payment {
				id: PaymentId::parse(&format!("pay-{index}")).unwrap(),
				created: Timestamp::now() - Duration::from_secs(index * 86_400),
				status: match index {
					5 => PaymentStatus::Authorized,
					_ => PaymentStatus::Paid,
				},
				amount: usd(5_000),
				refunded: usd(0),
				buyer: default(),
				order: (index < 3).then(|| OrderId::parse("order-1").unwrap()),
				is_test: false,
			};
			Self(Arc::new(Mutex::new(TillState {
				payments: (1..=7).map(payment).collect(),
				links: Vec::new(),
				refunds: Vec::new(),
				forgets,
			})))
		}

		fn state(&self) -> MutexGuard<'_, TillState> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn ids(&self) -> PaymentMockIds {
			let id = |index: usize| {
				PaymentId::parse(&format!("pay-{index}")).unwrap()
			};
			let (mock, bank) = (self.clone(), self.clone());
			PaymentMockIds {
				payments: (1..=7).map(id).collect(),
				paid: id(1),
				held: Some(id(5)),
				order: Some((OrderId::parse("order-1").unwrap(), vec![
					id(1),
					id(2),
				])),
				fail_refund: Some(FailMockRefund::new(move |id| {
					bank.state().fail_refund(id)
				})),
				links: Some(PaymentMockLinks {
					made: Arc::new(move |asked| {
						let state = mock.state();
						state.links.iter().filter(|link| *link == asked).count()
					}),
					is_keyed: false,
				}),
			}
		}
	}

	impl TillState {
		/// The bank turns it away, and the payment is as it was before.
		fn fail_refund(&mut self, id: &str) {
			let (payment, refund) = self
				.refunds
				.iter_mut()
				.find(|(_, held)| held.id == id)
				.unwrap();
			refund.status = RefundStatus::Failed;
			let payment =
				self.payments.iter_mut().find(|held| held.id == *payment);
			let payment = payment.unwrap();
			payment.refunded =
				payment.refunded.checked_sub(refund.amount).unwrap();
			if self.forgets {
				self.refunds.retain(|(_, held)| held.id != id);
			}
		}

		fn answer(&mut self, action: &str, body: &[u8]) -> Result<Response> {
			match action {
				"payments" => {
					let (scope, page) = serde_json::from_slice::<(
						PaymentScope,
						Option<PageCursor>,
					)>(body)?;
					let listed = self
						.payments
						.iter()
						.filter(|payment| match &scope {
							PaymentScope::Made(range) => {
								payment.created >= range.since
									&& payment.created < range.until
							}
							PaymentScope::Order(order) => {
								payment.order.as_ref() == Some(order)
							}
						})
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				"payment" => {
					let id = serde_json::from_slice::<PaymentId>(body)?;
					match self.payments.iter().find(|held| held.id == id) {
						Some(payment) => Response::with_json(payment),
						None => Response::not_found().xok(),
					}
				}
				"refund" => {
					let refund = serde_json::from_slice::<RefundRequest>(body)?;
					let Some(payment) = self
						.payments
						.iter_mut()
						.find(|held| held.id == refund.payment)
					else {
						return Response::not_found().xok();
					};
					payment.refunded =
						payment.refunded.checked_add(refund.amount)?;
					let sent = Refund {
						id: format!("refund-{}", self.refunds.len()).into(),
						amount: refund.amount,
						status: RefundStatus::Succeeded,
					};
					self.refunds.push((refund.payment, sent.clone()));
					Response::with_json(&sent)
				}
				"refunded" => {
					let id = serde_json::from_slice::<SmolStr>(body)?;
					match self.refunds.iter().find(|(_, held)| held.id == id) {
						Some((_, refund)) => Response::with_json(refund),
						None => Response::not_found().xok(),
					}
				}
				"held" => {
					let payment = serde_json::from_slice::<PaymentId>(body)?;
					let held = self
						.refunds
						.iter()
						.filter(|(refunded, _)| *refunded == payment)
						.map(|(_, held)| held.id.clone())
						.collect::<Vec<_>>();
					Response::with_json(&held)
				}
				"link" => {
					self.links.push(serde_json::from_slice(body)?);
					let id = format!("link-{}", self.links.len());
					Response::with_json(&PaymentLink {
						url: Url::parse(format!(
							"https://office.example.com/{id}"
						))?,
						id: id.into(),
					})
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for TillMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeTill>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.state().answer(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: OfficeFlaw, forgets: bool) -> Result {
		let mock = TillMock::new(forgets);
		let ids = mock.ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeTill account=$entity:office flaw={flaw:?} forgets={forgets} verbs=["payments"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let payments = scene.handle::<Payments>().await?;
				Payments::run(payments, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: OfficeFlaw) -> String {
		run(flaw, false).await.unwrap_err().to_string()
	}

	/// A till that does everything, and honors no key.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(OfficeFlaw::Absent, false).await.unwrap(); }

	/// One whose vendor lets go of a refund that failed.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_though_refunds_go() {
		run(OfficeFlaw::Absent, true).await.unwrap();
	}

	/// One that sends a refund again when its reply is lost is found out.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_money_sent_twice() {
		found(OfficeFlaw::Resends)
			.await
			.xpect_contains("`refund`")
			.xpect_contains("happened 2 times");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_range_overrun() {
		found(OfficeFlaw::ForgetsFilters)
			.await
			.xpect_contains("before a payment");
	}

	/// One that cannot find a refund that failed leaves the buyer unpaid.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_failed_refund_unsaid() {
		found(OfficeFlaw::Drops)
			.await
			.xpect_contains("none was sent");
	}
}
