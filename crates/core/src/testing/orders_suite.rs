//! The suite of [`Orders`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a mock holds for the suite of [`Orders`].
#[derive(Debug, Clone)]
pub struct OrderMockIds {
	/// Every order last changed within a year, or within what the product can
	/// reach, over at least three pages, no two changed in the same second and
	/// none in the last minute. The mock makes another at
	/// [`MockEvent::Arrives`] of `orders`, and changes one of these at
	/// [`MockEvent::Changes`].
	pub orders: Vec<OrderId>,
	/// One of `orders` as it should read, of several lines where the product
	/// has [`OrderAbility::Lines`].
	pub order: Order,
	/// Others of `orders`, one in each state the vendor tells apart.
	pub states: Vec<(OrderId, OrderStatus, OrderPayment)>,
	/// One of `orders` with more lines than one reply holds, and how many,
	/// `None` where a reply holds them all.
	pub long: Option<(OrderId, usize)>,
	/// The one order last changed more than a year ago, `None` where the product
	/// lacks [`OrderAbility::WholeHistory`].
	pub old: Option<OrderId>,
}

impl ContractSuite for Orders {
	type MockIds = OrderMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = OrdersSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			let reaches = suite.history().await?;
			suite.ranges(reaches).await?;
			suite.reads().await?;
			suite.states().await?;
			suite.lines().await?;
			suite.changed().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct OrdersSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: Orders,
	ids: OrderMockIds,
}

impl OrdersSuite {
	const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

	/// How far back a list may begin, an old order being there or said to be
	/// beyond reach.
	async fn history(&self) -> Result<Timestamp> {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let year_ago = Timestamp::now() - Self::YEAR;
		let list = self.list(year_ago - Self::YEAR, year_ago);
		match (&ids.old, handle.supports(OrderAbility::WholeHistory)) {
			(Some(old), true) => {
				let listed = checks.listing("list", list).await?;
				let old = core::slice::from_ref(old);
				Self::is_whole("of a year long past", old, &listed)?;
				year_ago.xok()
			}
			(None, false) => {
				let answer = list(None).await;
				match answer.as_ref().err().and_then(|err| {
					err.downcast_ref::<CommerceError>().cloned()
				}) {
					// a moment within it, the limit moving as time does
					Some(CommerceError::HistoryLimit { reaches }) => {
						(reaches + Duration::from_secs(60)).xok()
					}
					_ => bevybail!(
						"`list` of a range beyond what the product reaches \
						 answered no `HistoryLimit`"
					),
				}
			}
			_ => bevybail!(
				"give the mock an old order where its product has \
				 `WholeHistory`, and none where it lacks it"
			),
		}
	}

	/// Every order is listed once, and a range holds its first instant and not
	/// its last.
	async fn ranges(&self, since: Timestamp) -> Result {
		let Self { checks, ids, .. } = self;
		// the clock of what was changed a moment ago is not ours
		let until = Timestamp::now() + Duration::from_secs(60);
		let mut all = checks.pages("list", self.list(since, until)).await?;
		Self::is_whole("of them all", &ids.orders, &all)?;
		all.sort_by_key(|order| order.changed);
		let middle = all[all.len() / 2].changed;
		for (part, since, until) in [
			("before a change", since, middle),
			("from a change on", middle, until),
		] {
			let listed =
				checks.listing("list", self.list(since, until)).await?;
			let expected = all
				.iter()
				.filter(|order| order.changed >= since && order.changed < until)
				.map(|order| order.id.clone())
				.collect::<Vec<_>>();
			Self::is_whole(part, &expected, &listed)?;
		}
		let list = self.list(since, until);
		checks.read("list", || list(None)).await?;
		// a listing and a read are of one order
		let known = ids.states.iter().map(|(order, ..)| order);
		let long = ids.long.iter().map(|(order, _)| order);
		for order in [&ids.order.id].into_iter().chain(known).chain(long) {
			let read = self.read(order).await?;
			let listed = all.iter().find(|listed| listed.id == *order);
			self.expect("list", "order as it reads", listed == Some(&read))?;
		}
		OK
	}

	/// One order as it is, met by every way a vendor refuses a read.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let read = self.read(&ids.order.id).await?;
		if read != ids.order {
			bevybail!("`get` answered {read:?}, not {:?}", ids.order);
		}
		let get = || handle.get(ids.order.id.clone());
		checks.read("get", get).await?;
		checks.missing("get", get).await
	}

	/// Whether an order is done, and how much of it is paid, are two things.
	async fn states(&self) -> Result {
		for (order, status, payment) in &self.ids.states {
			let read = self.read(order).await?;
			if (&read.status, &read.payment) != (status, payment) {
				bevybail!(
					"`get` answered an order {:?} and {:?} that is {status:?} \
					 and {payment:?}",
					read.status,
					read.payment
				);
			}
		}
		OK
	}

	/// Every line of an order, or none where the product does not say them.
	async fn lines(&self) -> Result {
		let lines = self.read(&self.ids.order.id).await?.lines.len();
		if !self.handle.supports(OrderAbility::Lines) {
			return self.expect("get", "lines it lacks, empty", lines == 0);
		}
		self.expect("get", "lines", lines > 1)?;
		let Some((order, count)) = &self.ids.long else {
			return OK;
		};
		let lines = self.read(order).await?.lines.len();
		match lines == *count {
			true => OK,
			false => {
				bevybail!("`get` gave {lines} of an order's {count} lines")
			}
		}
	}

	/// A range is of when an order changed, never of when it was made.
	async fn changed(&self) -> Result {
		let Self {
			checks, mock, ids, ..
		} = self;
		// a vendor may keep whole seconds
		let since = Timestamp::now() - Duration::from_secs(1);
		let until = since + Duration::from_secs(60);
		let resource = SmolStr::from("orders");
		// 1. one just made, and no other
		mock.happen(MockEvent::Arrives {
			resource: resource.clone(),
		});
		let listed = checks.listing("list", self.list(since, until)).await?;
		let is_known = |order: &Order| ids.orders.contains(&order.id);
		self.expect("list", "order just made", !listed.is_empty())?;
		self.expect("list", "changes alone", !listed.iter().any(is_known))?;
		// 2. one made long ago and changed since
		mock.happen(MockEvent::Changes { resource });
		let listed = checks.listing("list", self.list(since, until)).await?;
		self.expect(
			"list",
			"order just changed, made before the range",
			listed.iter().any(is_known),
		)
	}

	// ---- what the checks are made of ----

	/// A page of the orders changed in a range.
	fn list(
		&self,
		since: Timestamp,
		until: Timestamp,
	) -> impl Fn(Option<PageCursor>) -> Reply<Paged<Order>> + use<'_> {
		move |page| self.handle.list(TimeRange { since, until }, page)
	}

	/// The order as it reads now, which must be there.
	async fn read(&self, order: &OrderId) -> Result<Order> {
		let read = self.handle.get(order.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) if read.id == *order => read.xok(),
			Some(_) => bevybail!("`get` found another order"),
			None => bevybail!("`get` finds no order `{order}`"),
		}
	}

	/// Whether `listed` is `expected`, each once.
	fn is_whole(range: &str, expected: &[OrderId], listed: &[Order]) -> Result {
		let is_whole = listed.len() == expected.len()
			&& expected
				.iter()
				.all(|order| listed.iter().any(|listed| listed.id == *order));
		match is_whole {
			true => OK,
			false => bevybail!(
				"`list` of the range {range} listed {} orders where its mock \
				 holds {}, or others",
				listed.len(),
				expected.len()
			),
		}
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
	use std::sync::Arc;
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// Its shop's orders, `is_short` where it hides those past two months.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeOrders>)]
	struct OfficeOrders {
		#[entities]
		account: Entity,
		#[reflect(default)]
		is_short: bool,
		#[reflect(default)]
		flaw: OrdersFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Reflect)]
	#[reflect(Default)]
	enum OrdersFlaw {
		#[default]
		Absent,
		/// Lists by when an order was made.
		ByCreated,
		/// Keeps the first page of an order's lines.
		DropsLines,
		/// Says nothing of what is past its reach.
		HidesItsLimit,
		/// Takes an order that is closed for one that is paid.
		MixesStates,
	}

	impl ProductTag for OfficeOrders {
		const ID: &'static str = "office_orders";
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
			mount.contract(Orders::new(OfficeTill {
				api: OfficeApi(api),
				is_short: self.is_short,
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeTill {
		api: OfficeApi,
		is_short: bool,
		flaw: OrdersFlaw,
	}

	impl OfficeTill {
		const REACH: Duration = Duration::from_secs(60 * 24 * 60 * 60);
		/// How many lines the mock's vendor answers at once.
		const LINES: usize = 3;

		fn whole(&self, mut order: Order) -> Order {
			match self.flaw {
				OrdersFlaw::DropsLines => order.lines.truncate(Self::LINES),
				OrdersFlaw::MixesStates
					if order.status == OrderStatus::Completed =>
				{
					order.payment = OrderPayment::Paid;
				}
				_ => {}
			}
			order
		}
	}

	impl ProductProvider for OfficeTill {
		fn id(&self) -> &'static str { "office_orders" }
		fn describe(&self) -> String { "office orders".into() }
	}

	impl OrderProvider for OfficeTill {
		fn lacks(&self, ability: OrderAbility) -> Option<&'static str> {
			match ability {
				OrderAbility::WholeHistory if self.is_short => {
					Some("two months are kept")
				}
				_ => None,
			}
		}
		fn list(
			&self,
			changed: TimeRange,
			page: Option<PageCursor>,
		) -> Reply<Paged<Order>> {
			let this = self.clone();
			Box::pin(async move {
				let reaches = Timestamp::now() - Self::REACH;
				if this.is_short
					&& changed.since < reaches
					&& this.flaw != OrdersFlaw::HidesItsLimit
				{
					return Err(CommerceError::HistoryLimit { reaches }.into());
				}
				let by_created = this.flaw == OrdersFlaw::ByCreated;
				this.api
					.call::<Paged<Order>>(
						"orders",
						json!([changed.since, changed.until, by_created, page]),
						Resend::Safe,
					)
					.await?
					.map(|order| this.whole(order))
					.xok()
			})
		}
		fn get(&self, order: OrderId) -> Reply<Option<Order>> {
			let this = self.clone();
			Box::pin(async move {
				this.api
					.find::<Order>("order", json!(order))
					.await?
					.map(|order| this.whole(order))
					.xok()
			})
		}
	}

	// ---- its mock ----

	/// Seven orders a day apart, and one of two years ago.
	#[derive(Clone)]
	struct TillMock {
		orders: Arc<Mutex<Vec<Order>>>,
		is_short: bool,
	}

	impl TillMock {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);

		fn new(is_short: bool) -> Self {
			let now = Timestamp::now();
			let mut orders = (1..=7)
				.map(|index| Self::order(index, now - Self::DAY * index as u32))
				.collect::<Vec<_>>();
			if !is_short {
				orders.push(Self::order(8, now - Self::DAY * 500));
			}
			Self {
				orders: Arc::new(Mutex::new(orders)),
				is_short,
			}
		}

		fn id(index: usize) -> OrderId {
			OrderId::parse(&format!("order-{index}")).unwrap()
		}

		fn order(index: usize, time: Timestamp) -> Order {
			let count = if index == 2 { 7 } else { 2 };
			Order {
				id: Self::id(index),
				number: format!("#{index}").into(),
				created: time,
				changed: time,
				status: match index {
					3 => OrderStatus::Completed,
					4 => OrderStatus::Canceled,
					_ => OrderStatus::Open,
				},
				payment: match index {
					3 => OrderPayment::PartlyRefunded,
					4 => OrderPayment::Unpaid,
					_ => OrderPayment::Paid,
				},
				total: Money::parse("9.00 USD").unwrap(),
				buyer: Buyer {
					name: Some("Wren Hill".into()),
					..default()
				},
				is_test: false,
				lines: (1..=count)
					.map(|line| OrderLine {
						name: format!("Notebook {line}").into(),
						variant: None,
						quantity: Decimal::parse("1").unwrap(),
					})
					.collect(),
			}
		}

		fn orders(&self) -> MutexGuard<'_, Vec<Order>> {
			self.orders.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn ids(&self) -> OrderMockIds {
			let orders = self.orders();
			let state = |index: usize| {
				let order = &orders[index - 1];
				(
					order.id.clone(),
					order.status.clone(),
					order.payment.clone(),
				)
			};
			OrderMockIds {
				orders: (1..=7).map(Self::id).collect(),
				order: orders[0].clone(),
				states: vec![state(3), state(4)],
				long: Some((Self::id(2), 7)),
				old: (!self.is_short).then(|| Self::id(8)),
			}
		}

		fn reply(&self, action: &str, body: &[u8]) -> Result<Response> {
			match action {
				"orders" => {
					let (since, until, by_created, page) =
						serde_json::from_slice::<(
							Timestamp,
							Timestamp,
							bool,
							Option<PageCursor>,
						)>(body)?;
					let listed = self
						.orders()
						.iter()
						.filter(|order| {
							let time = match by_created {
								true => order.created,
								false => order.changed,
							};
							time >= since && time < until
						})
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				"order" => {
					let id = serde_json::from_slice::<OrderId>(body)?;
					match self.orders().iter().find(|order| order.id == id) {
						Some(order) => Response::with_json(order),
						None => Response::not_found().xok(),
					}
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for TillMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeOrders>();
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
				this.reply(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, event: MockEvent) {
			let mut orders = self.orders();
			match event {
				MockEvent::Changes { .. } => {
					orders[4].changed = Timestamp::now();
				}
				_ => {
					let index = orders.len() + 1;
					orders.push(Self::order(index, Timestamp::now()));
				}
			}
		}
	}

	// ---- its suite ----

	async fn run(is_short: bool, flaw: OrdersFlaw) -> Result {
		let mock = TillMock::new(is_short);
		let ids = mock.ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeOrders account=$entity:office is_short={is_short} flaw={flaw:?} verbs=["orders"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let orders = scene.handle::<Orders>().await?;
				Orders::run(orders, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(is_short: bool, flaw: OrdersFlaw) -> String {
		run(is_short, flaw).await.unwrap_err().to_string()
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(false, OrdersFlaw::Absent).await.unwrap(); }

	/// One that keeps two months says so of a range before them.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_with_a_limit() {
		run(true, OrdersFlaw::Absent).await.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_limit_unsaid() {
		found(true, OrdersFlaw::HidesItsLimit)
			.await
			.xpect_contains("no `HistoryLimit`");
	}

	/// An order made last month and paid today changed today.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_list_by_when_made() {
		found(false, OrdersFlaw::ByCreated)
			.await
			.xpect_contains("order just changed");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_lines_dropped() {
		found(false, OrdersFlaw::DropsLines)
			.await
			.xpect_contains("3 of an order's 7 lines");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_states_mixed() {
		found(false, OrdersFlaw::MixesStates)
			.await
			.xpect_contains("PartlyRefunded");
	}
}
