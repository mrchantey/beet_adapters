//! The suite of [`Appointments`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// What a mock holds for the suite of [`Appointments`].
#[derive(Clone)]
pub struct AppointmentsMockIds {
	/// The same product's, by which a booking is read back.
	pub bookings: Bookings,
	/// Every service that can be booked without paying first.
	pub services: Vec<Service>,
	/// One of `services`, sold to one guest at a time.
	pub service: ServiceId,
	/// More days than the product answers at once, `service` open within them
	/// 60 times or more, on the first and the last too.
	pub days: DateRange,
	/// Every time `service` is open within `days`, in order.
	pub open: Vec<TimeSpan>,
	/// A service several guests share, open within `days`, `None` where the
	/// product sells none.
	pub class: Option<ServiceId>,
	/// Whom to book for, every detail given one the product stores.
	pub guest: BookFor,
	/// A guest it knows, `None` where the product lacks
	/// [`BookingAbility::KnownGuests`].
	pub known: Option<ContactId>,
	/// How often the mock has told the guest of a booking, which no method
	/// answers.
	pub told: Arc<dyn Fn(&BookingId) -> usize + Send + Sync>,
	/// The note the mock keeps of a booking, which no method answers.
	pub noted: Arc<dyn Fn(&BookingId) -> String + Send + Sync>,
}

impl ContractSuite for Appointments {
	type MockIds = AppointmentsMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let mut suite = AppointmentsSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
				slots: default(),
			};
			suite.services().await?;
			suite.slots = suite.slots().await?;
			suite.books().await?;
			suite.classes().await?;
			suite.clashes().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

#[derive(Clone)]
struct AppointmentsSuite {
	checks: ContractChecks,
	handle: Appointments,
	ids: AppointmentsMockIds,
	/// Every open time of the service, as they were before any was booked.
	slots: Vec<OpenSlot>,
}

impl AppointmentsSuite {
	/// Every service is answered as it is.
	async fn services(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let sorted = |mut services: Vec<Service>| {
			services.sort_by(|left, right| left.id.cmp(&right.id));
			services
		};
		let services = checks.ok("services", handle.services().await)?;
		let is_whole = sorted(services) == sorted(ids.services.clone());
		self.expect("services", "services, each as it is", is_whole)?;
		checks.read("services", || handle.services()).await
	}

	/// Every open time of a range is answered in order, however long it is, and
	/// none of another day.
	async fn slots(&self) -> Result<Vec<OpenSlot>> {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. all of them
		let slots = self.open(&ids.service, ids.days).await?;
		let is_whole = slots.iter().map(|slot| &slot.span).eq(&ids.open);
		self.expect("open slots", "times, each once and in order", is_whole)?;
		let is_private = slots
			.iter()
			.all(|slot| slot.service == ids.service && slot.places_left == 1);
		self.expect("open slots", "service, sold to one", is_private)?;
		// 2. of a day alone, the last of a range being within it
		let (first, last) = ids.days.to_days()?;
		for day in [first, last] {
			let on_day = self
				.open(&ids.service, DateRange::days(day, day)?)
				.await?
				.into_iter()
				.map(|slot| slot.span)
				.collect::<Vec<_>>();
			let mut expected = Vec::new();
			for span in &ids.open {
				if span.start.date()? == day {
					expected.push(span.clone());
				}
			}
			if expected.is_empty() {
				bevybail!("give the mock an open time on both ends of `days`");
			}
			self.expect("open slots", "times of one day", on_day == expected)?;
		}
		// 3. every way a vendor refuses
		let ask = || handle.open_slots(ids.service.clone(), ids.days);
		checks.read("open slots", ask).await?;
		checks.missing_parent("open slots", ask).await?;
		slots.xok()
	}

	/// A time is booked as asked, is then open to nobody, and is booked once
	/// for each token.
	async fn books(&self) -> Result {
		const NOTE: &str = "Bringing \"both\" dogs & a cat";
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. as asked, and as it then reads
		let slot = self.slot(checks.next_act())?;
		let appointment = NewAppointment {
			note: NOTE.into(),
			..self.appointment(slot.clone())
		};
		let booked = handle.book(appointment, CallToken::mint()).await;
		let Booked { booking, clashes } = checks.ok("book", booked)?;
		let is_as_asked = matches!(
			&booking.reserved,
			Reserved::Appointment { service, span, with }
				if *service == slot.service
					&& *span == slot.span
					&& slot.with.iter().all(|person| with.contains(person))
		) && booking.status.holds_space();
		self.expect("book", "service, time and person", is_as_asked)?;
		let read = self.booking(&booking.id).await?;
		self.expect("book", "booking as it then reads", read == booking)?;
		if let BookFor::New { name, email, phone } = &ids.guest {
			let guest = &booking.guest;
			let is_guest = guest.name.as_ref() == Some(name)
				&& guest.email.as_ref() == Some(email)
				&& guest.phone == *phone;
			self.expect("book", "guest", is_guest)?;
		}
		let is_noted = (ids.noted)(&booking.id) == NOTE;
		self.expect("book", "note, to the letter", is_noted)?;
		let is_alone = clashes == Some(Vec::new());
		self.expect("book", "clashes, there being none", is_alone)?;
		// 2. that time is sold, and those beside it are not
		let left = self.on_day_of(&slot).await?;
		let is_sold = left.iter().all(|other| other.span != slot.span);
		self.expect("book", "time, open to nobody else", is_sold)?;
		// 3. once
		let is_keyed = handle.supports(BookingAbility::Keyed);
		checks
			.act(
				"book",
				is_keyed,
				|act, token| {
					let this = self.clone();
					Box::pin(async move {
						let slot = this.slot(act)?;
						this.handle.book(this.appointment(slot), token).await
					})
				},
				|act| {
					let this = self.clone();
					Box::pin(async move { this.count(act).await })
				},
			)
			.await
	}

	/// A place in a class is one of many, and those sharing it do not clash.
	async fn classes(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let Some(class) = &ids.class else {
			return OK;
		};
		let slots = self.open(class, ids.days).await?;
		let Some(slot) = slots.into_iter().find(|slot| slot.places_left > 2)
		else {
			bevybail!("give the mock a class with three places left");
		};
		for taken in 1..=2 {
			let appointment = self.appointment(slot.clone());
			let booked = handle.book(appointment, CallToken::mint()).await;
			let clashes = checks.ok("book", booked)?.clashes;
			let is_shared = clashes == Some(Vec::new());
			self.expect("book", "clashes, a class having none", is_shared)?;
			let is_fewer = self.on_day_of(&slot).await?.iter().any(|left| {
				left.span == slot.span
					&& left.places_left == slot.places_left - taken
			});
			self.expect("open slots", "places left", is_fewer)?;
		}
		OK
	}

	/// A time already sold is refused, or booked and the clash named.
	async fn clashes(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let slot = self.slot(checks.next_act())?;
		let book = || {
			let appointment = self.appointment(slot.clone());
			handle.book(appointment, CallToken::mint())
		};
		let first = checks.ok("book", book().await)?.booking.id;
		let is_taken = |err: &BevyError| {
			matches!(
				err.downcast_ref::<BookingError>(),
				Some(BookingError::Taken)
			)
		};
		match book().await {
			Err(err) if is_taken(&err) => OK,
			Ok(_) if handle.supports(BookingAbility::RefuseClashes) => {
				bevybail!("`book` sold a time twice, with `RefuseClashes`")
			}
			answer => {
				let clashes = checks.ok("book", answer)?.clashes;
				let is_named = clashes.is_some_and(|ids| ids.contains(&first));
				self.expect("book", "clash with who was there", is_named)
			}
		}
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. telling the guest or not
		let can_choose = handle.supports(BookingAbility::ChooseNotice);
		for (notice, expected) in [(Notice::Silent, 0), (Notice::Send, 1)] {
			let slot = self.slot(checks.next_act())?;
			let answer = self.book(NewAppointment {
				notice: Some(notice),
				..self.appointment(slot)
			});
			let booked = checks.ability("book", can_choose, answer).await?;
			if let Some(booked) = booked {
				let told = (ids.told)(&booked.booking.id);
				self.expect("book", "notice, as chosen", told == expected)?;
			}
		}
		// 2. a guest it knows
		let is_known = handle.supports(BookingAbility::KnownGuests);
		if is_known != ids.known.is_some() {
			bevybail!(
				"give the mock a known guest where its product has \
				 `KnownGuests`, and none where it lacks them"
			);
		}
		let contact = match &ids.known {
			Some(known) => known.clone(),
			None => ContactId::parse("conformance")?,
		};
		let slot = self.slot(checks.next_act())?;
		let answer = self.book(NewAppointment {
			guest: BookFor::Known(contact.clone()),
			..self.appointment(slot)
		});
		if let Some(booked) = checks.ability("book", is_known, answer).await? {
			let is_theirs = booked.booking.guest.contact == Some(contact);
			self.expect("book", "known guest", is_theirs)?;
		}
		OK
	}

	// ---- what the checks are made of ----

	/// The time the act of this number has to itself, as it was while open.
	fn slot(&self, act: usize) -> Result<OpenSlot> {
		self.slots
			.get(act)
			.cloned()
			.ok_or_else(|| bevyhow!("give the mock more `open` times"))
	}

	fn appointment(&self, slot: OpenSlot) -> NewAppointment {
		NewAppointment {
			slot,
			guest: self.ids.guest.clone(),
			note: String::new(),
			notice: None,
		}
	}

	fn book(&self, appointment: NewAppointment) -> Reply<Booked> {
		let handle = self.handle.clone();
		Box::pin(
			async move { handle.book(appointment, CallToken::mint()).await },
		)
	}

	async fn open(
		&self,
		service: &ServiceId,
		days: DateRange,
	) -> Result<Vec<OpenSlot>> {
		let slots = self.handle.open_slots(service.clone(), days).await;
		self.checks.ok("open slots", slots)
	}

	/// What is still open of the service and the day of `slot`.
	async fn on_day_of(&self, slot: &OpenSlot) -> Result<Vec<OpenSlot>> {
		let day = slot.span.start.date()?;
		self.open(&slot.service, DateRange::days(day, day)?).await
	}

	/// How many bookings standing hold the time of the act of this number.
	async fn count(&self, act: usize) -> Result<usize> {
		let span = self.slot(act)?.span;
		let day = span.start.date()?;
		let days = DateRange::days(day, day)?;
		self.checks
			.listing("list", |page| self.ids.bookings.list(days, page))
			.await?
			.iter()
			.filter(|booking| {
				booking.status.holds_space()
					&& matches!(
						&booking.reserved,
						Reserved::Appointment { span: held, .. } if *held == span
					)
			})
			.count()
			.xok()
	}

	/// The booking as it reads now, which must be there.
	async fn booking(&self, id: &BookingId) -> Result<Booking> {
		let read = self.ids.bookings.get(id.clone()).await;
		match self.checks.ok("get", read)? {
			Some(read) => read.xok(),
			None => bevybail!("`get` finds no booking `{id}`"),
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
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// An adapter's mistake the suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum SalonFlaw {
		#[default]
		Absent,
		/// An act is sent again whenever its reply is lost, so happens twice.
		Resends,
		/// Days past what the vendor answers at once are passed over.
		StopsShort,
		/// A note it was given is not sent.
		DropsNote,
		/// A time sold again is said to be the product's to refuse.
		PromisesClashes,
	}

	/// The chairs of a salon, which knows no guest, honors no key and tells
	/// every guest.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<SalonChairs>)]
	struct SalonChairs {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: SalonFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for SalonChairs {
		const ID: &'static str = "salon_chairs";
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
			let desk = SalonDesk {
				api: OfficeApi(api),
				flaw: self.flaw,
			};
			mount.contract(Bookings::new(desk.clone()))?;
			mount.contract(Appointments::new(desk))
		}
	}

	#[derive(Clone)]
	struct SalonDesk {
		api: OfficeApi,
		flaw: SalonFlaw,
	}

	impl ProductProvider for SalonDesk {
		fn id(&self) -> &'static str { "salon_chairs" }
		fn describe(&self) -> String { "salon chairs".into() }
	}

	impl BookingProvider for SalonDesk {
		fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
			match ability {
				BookingAbility::RefuseClashes
					if self.flaw == SalonFlaw::PromisesClashes =>
				{
					None
				}
				_ => Some("the salon has a chair and a pencil"),
			}
		}
		fn list(
			&self,
			days: DateRange,
			page: Option<PageCursor>,
		) -> Reply<Paged<Booking>> {
			self.api.call("list", json!([days, page]), Resend::Safe)
		}
		fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
			self.api.find("get", json!(booking))
		}
	}

	impl AppointmentProvider for SalonDesk {
		fn services(&self) -> Reply<Vec<Service>> {
			self.api.call("services", json!(null), Resend::Safe)
		}
		fn open_slots(
			&self,
			service: ServiceId,
			days: DateRange,
		) -> Reply<Vec<OpenSlot>> {
			let this = self.clone();
			Box::pin(async move {
				let (mut first, last) = days.to_days()?;
				let mut slots = Vec::new();
				while first <= last {
					let until = first.add_days(SalonBook::DAYS - 1).min(last);
					let days = DateRange::days(first, until)?;
					slots.extend(
						this.api
							.call::<Vec<OpenSlot>>(
								"slots",
								json!([service, days]),
								Resend::Safe,
							)
							.await?,
					);
					if this.flaw == SalonFlaw::StopsShort {
						break;
					}
					first = until.add_days(1);
				}
				slots.xok()
			})
		}
		fn book(
			&self,
			mut appointment: NewAppointment,
			_: CallToken,
		) -> Reply<Booking> {
			if self.flaw == SalonFlaw::DropsNote {
				appointment.note.clear();
			}
			let resend = match self.flaw {
				SalonFlaw::Resends => OfficeFlaw::Resends.resend(),
				_ => OfficeFlaw::Absent.resend(),
			};
			self.api.call("book", json!(appointment), resend)
		}
	}

	// ---- its mock ----

	#[derive(Clone, Default)]
	struct SalonMock(Arc<Mutex<SalonBook>>);

	#[derive(Default)]
	struct SalonBook {
		/// Each with its note.
		bookings: Vec<(Booking, String)>,
	}

	impl SalonMock {
		fn state(&self) -> MutexGuard<'_, SalonBook> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn scene(flaw: SalonFlaw) -> String {
			format!(
				r#"
<OfficeAccount bx:ref="office" name="office"/>
<SalonChairs account=$entity:office flaw={flaw:?} verbs=["bookings", "appointments"]/>
"#
			)
		}

		fn ids(&self, bookings: Bookings) -> AppointmentsMockIds {
			let this = self.clone();
			let services = SalonBook::services();
			AppointmentsMockIds {
				bookings,
				service: services[0].id.clone(),
				class: Some(services[1].id.clone()),
				days: SalonBook::days(),
				open: SalonBook::spans(SalonBook::days(), &services[0])
					.unwrap(),
				services,
				guest: BookFor::New {
					name: "Wren Hill".into(),
					email: "wren@example.com".into(),
					phone: Some("5550 1234".into()),
				},
				known: None,
				told: Arc::new(|_| 1),
				noted: Arc::new(move |id| {
					this.state()
						.bookings
						.iter()
						.find(|(held, _)| held.id == *id)
						.map(|(_, note)| note.clone())
						.unwrap_or_default()
				}),
			}
		}
	}

	impl SalonBook {
		/// How many days the vendor answers at once.
		const DAYS: i64 = 7;
		/// How many a class holds.
		const CLASS: usize = 5;

		/// Ten days, open at eight times on each.
		fn days() -> DateRange {
			let first = Date::from_civil(2027, 3, 1).unwrap();
			DateRange::days(first, first.add_days(9)).unwrap()
		}

		fn services() -> Vec<Service> {
			[("cut", 30), ("braiding", 60)]
				.map(|(id, minutes)| Service {
					id: ServiceId::parse(id).unwrap(),
					name: id.into(),
					duration: Duration::from_secs(minutes * 60),
				})
				.into()
		}

		/// From nine o'clock on each day, by the hour.
		fn spans(days: DateRange, service: &Service) -> Result<Vec<TimeSpan>> {
			let zone = TimeZoneId::parse("Australia/Sydney")?;
			let (first, last) = days.to_days()?;
			let mut spans = Vec::new();
			for day in 0..=first.days_until(last) {
				for hour in 9..17 {
					let start = ZonedTime::from_local(
						&format!("{}T{hour:02}:00", first.add_days(day)),
						zone.clone(),
					)?;
					let end = start.at + service.duration;
					spans.push(TimeSpan::new(
						start,
						ZonedTime::new(end, zone.clone()),
					)?);
				}
			}
			spans.xok()
		}

		/// How many places of a time are left.
		fn left(&self, service: &ServiceId, span: &TimeSpan) -> usize {
			let held = self
				.bookings
				.iter()
				.filter(|(held, _)| {
					matches!(
						&held.reserved,
						Reserved::Appointment { service: of, span: at, .. }
							if of == service && at == span
					)
				})
				.count();
			let places = match service.as_str() {
				"braiding" => Self::CLASS,
				_ => 1,
			};
			places.saturating_sub(held)
		}

		fn with(service: &ServiceId) -> Vec<PractitionerId> {
			let person = match service.as_str() {
				"braiding" => "grace",
				_ => "ada",
			};
			vec![PractitionerId::parse(person).unwrap()]
		}

		fn slots(
			&self,
			service: &Service,
			days: DateRange,
		) -> Result<Vec<OpenSlot>> {
			let (first, last) = days.to_days()?;
			if first.days_until(last) >= Self::DAYS {
				bevybail!("a week at a time");
			}
			let id = &service.id;
			Self::spans(days, service)?
				.into_iter()
				.map(|span| OpenSlot {
					service: id.clone(),
					with: Self::with(id),
					places_left: self.left(id, &span) as u32,
					reference: span.start.at.format_iso8601().into(),
					span,
				})
				.filter(|slot| slot.places_left > 0)
				.collect::<Vec<_>>()
				.xok()
		}

		/// Written down whoever has the time already.
		fn book(&mut self, asked: NewAppointment) -> Result<Booking> {
			let BookFor::New { name, email, phone } = asked.guest else {
				bevybail!("the salon knows nobody");
			};
			let booking = Booking {
				id: BookingId::parse(&format!("b{}", self.bookings.len()))?,
				status: BookingStatus::Confirmed,
				reserved: Reserved::Appointment {
					with: asked.slot.with,
					service: asked.slot.service,
					span: asked.slot.span,
				},
				guest: Guest {
					contact: None,
					name: Some(name),
					email: Some(email),
					phone,
				},
				channel: None,
				total: None,
			};
			self.bookings.push((booking.clone(), asked.note));
			booking.xok()
		}

		fn answer(&mut self, action: &str, body: &[u8]) -> Result<Response> {
			match action {
				"services" => Response::with_json(&Self::services()),
				"slots" => {
					let (service, days) = serde_json::from_slice(body)?;
					match Self::services()
						.into_iter()
						.find(|held| held.id == service)
					{
						Some(service) => {
							Response::with_json(&self.slots(&service, days)?)
						}
						None => Response::not_found().xok(),
					}
				}
				"book" => Response::with_json(
					&self.book(serde_json::from_slice(body)?)?,
				),
				"list" => {
					let (days, page) = serde_json::from_slice::<(
						DateRange,
						Option<PageCursor>,
					)>(body)?;
					let (first, last) = days.to_days()?;
					let mut held = Vec::new();
					for (booking, _) in &self.bookings {
						let Reserved::Appointment { span, .. } =
							&booking.reserved
						else {
							continue;
						};
						if (first..=last).contains(&span.start.date()?) {
							held.push(booking.clone());
						}
					}
					Response::with_json(&OfficeReplies::page(held, page))
				}
				_ => {
					let id = serde_json::from_slice::<BookingId>(body)?;
					match self.bookings.iter().find(|(held, _)| held.id == id) {
						Some((held, _)) => Response::with_json(held),
						None => Response::not_found().xok(),
					}
				}
			}
		}
	}

	impl VendorMock for SalonMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<SalonChairs>();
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

	async fn run(flaw: SalonFlaw) -> Result {
		let mock = SalonMock::default();
		let held = mock.clone();
		MockTransport::new(mock)
			.run(&SalonMock::scene(flaw), move |scene| async move {
				let ids = held.ids(scene.handle::<Bookings>().await?);
				let appointments = scene.handle::<Appointments>().await?;
				Appointments::run(appointments, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: SalonFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// A salon that writes down whom it told what.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(SalonFlaw::Absent).await.unwrap(); }

	/// One that books again when its reply is lost.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_act_done_twice() {
		found(SalonFlaw::Resends)
			.await
			.xpect_contains("happened 2 times");
	}

	/// Days past the first the vendor answers are asked for too.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_days_passed_over() {
		found(SalonFlaw::StopsShort)
			.await
			.xpect_contains("times, each once and in order");
	}

	/// A note nobody will read is no note.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_note_dropped() {
		found(SalonFlaw::DropsNote)
			.await
			.xpect_contains("note, to the letter");
	}

	/// A product said to refuse a clash is held to it.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_time_sold_twice() {
		found(SalonFlaw::PromisesClashes)
			.await
			.xpect_contains("sold a time twice");
	}
}
