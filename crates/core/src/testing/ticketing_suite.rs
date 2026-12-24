//! The suite of [`TicketingClient`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a mock holds for the suite of [`TicketingClient`].
#[derive(Debug, Clone)]
pub struct TicketingMockIds {
	/// Every event, over at least three pages, some over by now and some not.
	pub events: Vec<TicketedEventId>,
	/// Some of `events` as they should read: one of several sessions where the
	/// vendor has them, a draft, and one at each [`EventPlace`] the vendor
	/// tells apart.
	pub known: Vec<TicketedEvent>,
	/// One of `events`, which every id below is of.
	pub event: TicketedEventId,
	/// Every type of ticket it has or had, one withdrawn, and one at each
	/// [`TicketPrice`] the vendor tells apart.
	pub ticket_types: Vec<TicketType>,
	/// Every completed purchase, over at least three pages, none changed in the
	/// last minute. The mock makes another, of one ticket, at
	/// [`MockEvent::Arrives`] of `orders`.
	pub orders: Vec<OrderId>,
	/// One of `orders` as it should read.
	pub order: TicketOrder,
	/// A purchase begun and not completed, `None` where the vendor never
	/// answers one.
	pub unfinished: Option<OrderId>,
	/// Every ticket, over at least three pages, none changed in the last
	/// minute. The mock changes one of these at [`MockEvent::Changes`] of
	/// `attendees`.
	pub attendees: Vec<AttendeeId>,
	/// Some of `attendees` as they should read: one who has arrived, one
	/// canceled, one naming nobody, and one of no order or type where the
	/// vendor has such.
	pub holders: Vec<TicketAttendee>,
	/// One of its sessions, and how many are expected there and have arrived,
	/// fewer than its tickets.
	pub attendance: (EventSessionId, Attendance),
}

impl ContractSuite for TicketingClient {
	type MockIds = TicketingMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = TicketingSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			suite.events().await?;
			suite.ticket_types().await?;
			suite.orders().await?;
			suite.attendees().await?;
			suite.attendance().await?;
			suite.changed().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct TicketingSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: TicketingClient,
	ids: TicketingMockIds,
}

impl TicketingSuite {
	/// Every event is listed once and as it then reads, or those alone that end
	/// after a moment.
	async fn events(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. all of them
		let list = |page| handle.events(None, page);
		let all = checks.pages("events", list).await?;
		Self::is_whole("events", &ids.events, &all, |event| &event.id)?;
		checks.read("events", || list(None)).await?;
		// 2. each as it is
		for known in &ids.known {
			let read = checks
				.ok("event", handle.event(known.id.clone()).await)?
				.ok_or_else(|| bevyhow!("`event` finds no `{}`", known.id))?;
			if read != *known {
				bevybail!("`event` answered {read:?}, not {known:?}");
			}
			let is_same = all.iter().any(|listed| listed == known);
			self.expect("events", "event as it reads by itself", is_same)?;
		}
		let event = || handle.event(ids.event.clone());
		checks.read("event", event).await?;
		checks.missing("event", event).await?;
		// 3. those with a session ending after a moment, one ending on it not
		let mut ends = all
			.iter()
			.filter_map(|event| {
				event
					.sessions
					.iter()
					.map(|session| session.span.end.at)
					.max()
			})
			.collect::<Vec<_>>();
		ends.sort();
		let Some(after) = ends.get(ends.len() / 2).copied() else {
			bevybail!("give the mock events of some date");
		};
		let expected = all
			.iter()
			.filter(|event| {
				event
					.sessions
					.iter()
					.any(|session| session.span.end.at > after)
			})
			.map(|event| event.id.clone())
			.collect::<Vec<_>>();
		if expected.is_empty() {
			bevybail!("give the mock events that end at different times");
		}
		let listed = checks
			.listing("events", |page| handle.events(Some(after), page))
			.await?;
		Self::is_whole("events ending after", &expected, &listed, |event| {
			&event.id
		})
	}

	/// Every type a ticket may be of, one withdrawn among them.
	async fn ticket_types(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let ask = || handle.ticket_types(ids.event.clone());
		let types = checks.ok("ticket types", ask().await)?;
		let is_whole = types.len() == ids.ticket_types.len()
			&& ids.ticket_types.iter().all(|known| types.contains(known));
		if !is_whole {
			bevybail!(
				"`ticket types` answered {types:?}, not {:?}",
				ids.ticket_types
			);
		}
		checks.read("ticket types", ask).await?;
		checks.missing_parent("ticket types", ask).await
	}

	/// Every completed purchase and no other.
	async fn orders(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. all of them
		let list = |page| handle.orders(ids.event.clone(), None, page);
		let all = checks.pages("orders", list).await?;
		Self::is_whole("orders", &ids.orders, &all, |order| &order.id)?;
		checks.read("orders", || list(None)).await?;
		checks.missing_parent("orders", || list(None)).await?;
		// 2. one as it is
		let order = || handle.order(ids.order.id.clone());
		match checks.ok("order", order().await)? {
			Some(read) if read == ids.order => {}
			read => {
				bevybail!("`order` answered {read:?}, not {:?}", ids.order)
			}
		}
		let is_same = all.contains(&ids.order);
		self.expect("orders", "order as it reads by itself", is_same)?;
		checks.read("order", order).await?;
		checks.missing("order", order).await?;
		// 3. one never completed is none
		if let Some(unfinished) = &ids.unfinished {
			let read = handle.order(unfinished.clone()).await;
			let is_none = checks.ok("order", read)?.is_none();
			self.expect(
				"order",
				"purchases, one unfinished being none",
				is_none,
			)?;
		}
		OK
	}

	/// Every ticket, canceled ones too, each of an order and a type there is
	/// where it names one.
	async fn attendees(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. all of them
		let list = |page| handle.attendees(ids.event.clone(), None, page);
		let all = checks.pages("attendees", list).await?;
		Self::is_whole("attendees", &ids.attendees, &all, |held| &held.id)?;
		checks.read("attendees", || list(None)).await?;
		checks.missing_parent("attendees", || list(None)).await?;
		let is_known = all.iter().all(|held| {
			held.ticket_type.as_ref().is_none_or(|kind| {
				ids.ticket_types.iter().any(|known| known.id == *kind)
			}) && held
				.order
				.as_ref()
				.is_none_or(|order| ids.orders.contains(order))
				&& held.event == ids.event
		});
		self.expect("attendees", "order, event and type of ticket", is_known)?;
		// 2. each as it is
		for known in &ids.holders {
			let read = handle.attendee(known.id.clone()).await;
			match checks.ok("attendee", read)? {
				Some(read) if read == *known => {}
				read => {
					bevybail!("`attendee` answered {read:?}, not {known:?}")
				}
			}
			self.expect(
				"attendees",
				"attendee as it reads by itself",
				all.contains(known),
			)?;
		}
		let Some(first) = ids.holders.first() else {
			bevybail!("give the mock a ticket as it should read");
		};
		let attendee = || handle.attendee(first.id.clone());
		checks.read("attendee", attendee).await?;
		checks.missing("attendee", attendee).await
	}

	/// Those expected at one session, a ticket canceled or of another left out.
	async fn attendance(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let (session, expected) = &ids.attendance;
		if expected.arrived == 0
			|| expected.expected as usize >= ids.attendees.len()
		{
			bevybail!(
				"give the mock a session some have come to, and tickets that do \
				 not count toward it"
			);
		}
		let counted =
			handle.attendance(ids.event.clone(), session.clone()).await;
		let counted = checks.ok("attendance", counted)?;
		match counted == *expected {
			true => OK,
			false => {
				bevybail!("`attendance` counted {counted:?}, not {expected:?}")
			}
		}
	}

	/// What is asked for since a moment is what changed after it, whenever it
	/// was bought.
	async fn changed(&self) -> Result {
		let Self {
			checks,
			mock,
			handle,
			ids,
		} = self;
		// a vendor may keep whole seconds
		let since = Some(Timestamp::now() - Duration::from_secs(1));
		// 1. a purchase just made, and no other
		mock.happen(MockEvent::Arrives {
			resource: "orders".into(),
		});
		let orders = checks
			.listing("orders", |page| {
				handle.orders(ids.event.clone(), since, page)
			})
			.await?;
		let is_new = !orders.is_empty()
			&& orders.iter().all(|order| !ids.orders.contains(&order.id));
		self.expect("orders", "one just made, alone", is_new)?;
		let attendees = async || {
			checks
				.listing("attendees", |page| {
					handle.attendees(ids.event.clone(), since, page)
				})
				.await
		};
		let before = attendees().await?;
		let is_new = !before.is_empty()
			&& before.iter().all(|held| !ids.attendees.contains(&held.id));
		self.expect("attendees", "one just made, alone", is_new)?;
		// 2. a ticket bought long ago and changed since
		mock.happen(MockEvent::Changes {
			resource: "attendees".into(),
		});
		let after = attendees().await?;
		let is_told = after.len() == before.len() + 1
			&& after.iter().any(|held| ids.attendees.contains(&held.id));
		self.expect("attendees", "one just changed", is_told)
	}

	// ---- what the checks are made of ----

	/// Whether `listed` is `expected`, each once.
	fn is_whole<T, Id: PartialEq>(
		what: &str,
		expected: &[Id],
		listed: &[T],
		id: impl Fn(&T) -> &Id,
	) -> Result {
		let is_whole = listed.len() == expected.len()
			&& expected
				.iter()
				.all(|known| listed.iter().any(|listed| id(listed) == known));
		match is_whole {
			true => OK,
			false => bevybail!(
				"`{what}` listed {} where its mock holds {}, or others",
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

	/// A hall that sells tickets.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<Hall>)]
	struct Hall {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: HallFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Reflect)]
	#[reflect(Default)]
	enum HallFlaw {
		#[default]
		Absent,
		/// Takes an event for over once its first session is.
		EndsEarly,
		/// Answers the types on sale and no other.
		HidesWithdrawn,
		/// Answers a purchase nobody finished.
		ListsUnfinished,
		/// Leaves a canceled ticket out.
		HidesCanceled,
		/// Answers all there is, whatever moment is asked from.
		ForgetsSince,
	}

	impl ProductTag for Hall {
		const ID: &'static str = "hall";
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
			mount.contract(TicketingClient::new(HallDesk {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct HallDesk {
		api: OfficeApi,
		flaw: HallFlaw,
	}

	impl HallDesk {
		fn since(&self, since: Option<Timestamp>) -> Option<Timestamp> {
			since.filter(|_| self.flaw != HallFlaw::ForgetsSince)
		}
	}

	impl ProductProvider for HallDesk {
		fn id(&self) -> &'static str { "hall" }
		fn describe(&self) -> String { "hall".into() }
	}

	impl TicketingProvider for HallDesk {
		fn events(
			&self,
			ending_after: Option<Timestamp>,
			page: Option<PageCursor>,
		) -> Reply<Paged<TicketedEvent>> {
			let this = self.clone();
			Box::pin(async move {
				let mut listed = this
					.api
					.call::<Paged<TicketedEvent>>(
						"events",
						json!(page),
						Resend::Safe,
					)
					.await?;
				if let Some(after) = ending_after {
					let count = match this.flaw {
						HallFlaw::EndsEarly => 1,
						_ => usize::MAX,
					};
					listed.items.retain(|event| {
						let mut sessions = event.sessions.iter().take(count);
						sessions.any(|session| session.span.end.at > after)
					});
				}
				listed.xok()
			})
		}
		fn event(
			&self,
			event: TicketedEventId,
		) -> Reply<Option<TicketedEvent>> {
			self.api.find("event", json!(event))
		}
		fn ticket_types(
			&self,
			event: TicketedEventId,
		) -> Reply<Vec<TicketType>> {
			let on_sale = self.flaw == HallFlaw::HidesWithdrawn;
			self.api
				.call("types", json!([event, on_sale]), Resend::Safe)
		}
		fn orders(
			&self,
			event: TicketedEventId,
			since: Option<Timestamp>,
			page: Option<PageCursor>,
		) -> Reply<Paged<TicketOrder>> {
			let arguments = json!([event, self.since(since), page]);
			self.api.call("orders", arguments, Resend::Safe)
		}
		fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>> {
			let any = self.flaw == HallFlaw::ListsUnfinished;
			self.api.find("order", json!([order, any]))
		}
		fn attendees(
			&self,
			event: TicketedEventId,
			since: Option<Timestamp>,
			page: Option<PageCursor>,
		) -> Reply<Paged<TicketAttendee>> {
			let this = self.clone();
			Box::pin(async move {
				let mut listed = this
					.api
					.call::<Paged<TicketAttendee>>(
						"attendees",
						json!([event, this.since(since), page]),
						Resend::Safe,
					)
					.await?;
				if this.flaw == HallFlaw::HidesCanceled {
					listed
						.items
						.retain(|held| held.state == TicketState::Valid);
				}
				listed.xok()
			})
		}
		fn attendee(
			&self,
			attendee: AttendeeId,
		) -> Reply<Option<TicketAttendee>> {
			self.api.find("attendee", json!(attendee))
		}
	}

	// ---- its mock ----

	/// Eight events a day apart, the fifth over today, one of them sold out of.
	#[derive(Clone)]
	struct HallMock(Arc<Mutex<HallState>>);

	struct HallState {
		events: Vec<TicketedEvent>,
		/// Each with when it changed, and whether it was completed.
		orders: Vec<(TicketOrder, Timestamp, bool)>,
		attendees: Vec<(TicketAttendee, Timestamp)>,
	}

	impl HallState {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		/// How many completed orders, each of one ticket.
		const SOLD: usize = 8;

		fn new() -> Self {
			let mut state = Self {
				events: (1..=8).map(Self::event).collect(),
				orders: Vec::new(),
				attendees: Vec::new(),
			};
			let old = Timestamp::now() - Self::DAY;
			for index in 1..=Self::SOLD {
				state.sell(index, old);
			}
			let mut unfinished = state.orders[0].clone();
			unfinished.0.id = OrderId::parse("order-0").unwrap();
			unfinished.2 = false;
			state.orders.push(unfinished);
			state
		}

		fn event_id(index: usize) -> TicketedEventId {
			TicketedEventId::parse(&format!("event-{index}")).unwrap()
		}

		fn session(event: usize, index: usize) -> EventSessionId {
			EventSessionId::parse(&format!("{event}-{index}")).unwrap()
		}

		/// Every event has a second session, two days on.
		fn event(index: usize) -> TicketedEvent {
			let zone = TimeZoneId::parse("UTC").unwrap();
			let first =
				Timestamp::now() + Self::DAY * index as u32 - Self::DAY * 5;
			let is_draft = index == 2;
			TicketedEvent {
				id: Self::event_id(index),
				name: format!("Recital {index}").into(),
				url: (!is_draft).then(|| {
					Url::parse(format!("https://hall.example.com/{index}"))
						.unwrap()
				}),
				state: match is_draft {
					true => TicketedEventState::Draft,
					false => TicketedEventState::Published,
				},
				place: EventPlace::Online,
				sessions: [0, 2]
					.into_iter()
					.enumerate()
					.map(|(session, days)| {
						let start = first + Self::DAY * days;
						let end = start + Duration::from_secs(60 * 60);
						EventSession {
							id: Self::session(index, session),
							span: TimeSpan::new(
								ZonedTime::new(start, zone.clone()),
								ZonedTime::new(end, zone.clone()),
							)
							.unwrap(),
						}
					})
					.collect(),
			}
		}

		fn types() -> Vec<TicketType> {
			["Seat", "Early seat"]
				.map(|name| TicketType {
					id: TicketTypeId::parse(name).unwrap(),
					name: name.into(),
					price: TicketPrice::Fixed(
						Money::parse("9.00 USD").unwrap(),
					),
					quantity: Some(40),
				})
				.to_vec()
		}

		/// Sell the first event a ticket. The second is canceled, the third has
		/// arrived and the fourth comes to the other session.
		fn sell(&mut self, index: usize, changed: Timestamp) {
			let order = OrderId::parse(&format!("order-{index}")).unwrap();
			let kind = Self::types().remove(1);
			self.orders.push((
				TicketOrder {
					id: order.clone(),
					event: Self::event_id(1),
					buyer: Buyer {
						name: Some("Wren Hill".into()),
						..default()
					},
					total: Money::parse("9.00 USD").unwrap(),
					placed: changed,
				},
				changed,
				true,
			));
			self.attendees.push((
				TicketAttendee {
					id: AttendeeId::parse(&format!("ticket-{index}")).unwrap(),
					order: Some(order),
					event: Self::event_id(1),
					session: Self::session(1, usize::from(index == 4)),
					ticket_type: Some(kind.id),
					ticket_type_name: kind.name,
					name: (index != 5).then(|| "Wren Hill".into()),
					state: match index {
						2 => TicketState::Canceled,
						_ => TicketState::Valid,
					},
					checked_in: index == 3,
				},
				changed,
			));
		}

		fn ids(&self) -> TicketingMockIds {
			TicketingMockIds {
				events: (1..=8).map(Self::event_id).collect(),
				known: vec![self.events[0].clone(), self.events[1].clone()],
				event: Self::event_id(1),
				ticket_types: Self::types(),
				orders: self
					.orders
					.iter()
					.filter(|(.., is_done)| *is_done)
					.map(|(order, ..)| order.id.clone())
					.collect(),
				order: self.orders[0].0.clone(),
				unfinished: Some(OrderId::parse("order-0").unwrap()),
				attendees: self
					.attendees
					.iter()
					.map(|(held, _)| held.id.clone())
					.collect(),
				holders: [2, 1, 4]
					.map(|index: usize| self.attendees[index].0.clone())
					.to_vec(),
				attendance: (Self::session(1, 0), Attendance {
					expected: 6,
					arrived: 1,
				}),
			}
		}

		fn answer(&self, action: &str, body: &[u8]) -> Result<Response> {
			type Asked =
				(TicketedEventId, Option<Timestamp>, Option<PageCursor>);
			let is_since = |since: Option<Timestamp>, changed: Timestamp| {
				since.is_none_or(|since| changed >= since)
			};
			match action {
				"events" => Response::with_json(&OfficeReplies::page(
					self.events.clone(),
					serde_json::from_slice(body)?,
				)),
				"event" => {
					let id = serde_json::from_slice::<TicketedEventId>(body)?;
					Self::one(self.events.iter().find(|event| event.id == id))
				}
				"types" => {
					let (_, on_sale) = serde_json::from_slice::<(
						TicketedEventId,
						bool,
					)>(body)?;
					let count = if on_sale { 1 } else { 2 };
					Response::with_json(
						&Self::types()
							.into_iter()
							.take(count)
							.collect::<Vec<_>>(),
					)
				}
				"orders" => {
					let (_, since, page) =
						serde_json::from_slice::<Asked>(body)?;
					let listed = self
						.orders
						.iter()
						.filter(|(_, changed, is_done)| {
							*is_done && is_since(since, *changed)
						})
						.map(|(order, ..)| order.clone())
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				"order" => {
					let (id, any) =
						serde_json::from_slice::<(OrderId, bool)>(body)?;
					Self::one(
						self.orders
							.iter()
							.find(|(order, _, is_done)| {
								order.id == id && (*is_done || any)
							})
							.map(|(order, ..)| order),
					)
				}
				"attendees" => {
					let (_, since, page) =
						serde_json::from_slice::<Asked>(body)?;
					let listed = self
						.attendees
						.iter()
						.filter(|(_, changed)| is_since(since, *changed))
						.map(|(held, _)| held.clone())
						.collect();
					Response::with_json(&OfficeReplies::page(listed, page))
				}
				"attendee" => {
					let id = serde_json::from_slice::<AttendeeId>(body)?;
					Self::one(
						self.attendees
							.iter()
							.map(|(held, _)| held)
							.find(|held| held.id == id),
					)
				}
				_ => Response::not_found().xok(),
			}
		}

		fn one(found: Option<&impl Serialize>) -> Result<Response> {
			match found {
				Some(found) => Response::with_json(found),
				None => Response::not_found().xok(),
			}
		}
	}

	impl HallMock {
		fn state(&self) -> MutexGuard<'_, HallState> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}
	}

	impl VendorMock for HallMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>().register_type::<Hall>();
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
		fn happen(&self, event: MockEvent) {
			let mut state = self.state();
			match event {
				MockEvent::Changes { .. } => {
					state.attendees[0].1 = Timestamp::now();
				}
				_ => {
					let index = state.attendees.len() + 1;
					state.sell(index, Timestamp::now());
				}
			}
		}
	}

	// ---- its suite ----

	async fn run(flaw: HallFlaw) -> Result {
		let mock = HallMock(Arc::new(Mutex::new(HallState::new())));
		let ids = mock.state().ids();
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<Hall account=$entity:office flaw={flaw:?} verbs=["ticketing"]/>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| async move {
				let hall = scene.handle::<TicketingClient>().await?;
				TicketingClient::run(hall, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: HallFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(HallFlaw::Absent).await.unwrap(); }

	/// An event is over with its last session.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_event_ended_early() {
		found(HallFlaw::EndsEarly)
			.await
			.xpect_contains("events ending after");
	}

	/// A ticket may be of a type sold no more.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_type_hidden() {
		found(HallFlaw::HidesWithdrawn)
			.await
			.xpect_contains("`ticket types` answered");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_unfinished_order() {
		found(HallFlaw::ListsUnfinished)
			.await
			.xpect_contains("one unfinished being none");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_canceled_ticket_hidden() {
		found(HallFlaw::HidesCanceled)
			.await
			.xpect_contains("`attendees` listed 7 where its mock holds 8");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_moment_forgotten() {
		found(HallFlaw::ForgetsSince)
			.await
			.xpect_contains("one just made, alone");
	}
}
