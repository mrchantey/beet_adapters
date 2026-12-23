//! The suite of [`Stays`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// What a mock holds for the suite of [`Stays`].
#[derive(Clone)]
pub struct StaysMockIds {
	/// The bookings of the same product, which tell what became of a stay.
	pub bookings: Bookings,
	/// Every unit there is, `unit` and `other` among them.
	pub units: Vec<Unit>,
	pub unit: UnitId,
	pub other: UnitId,
	/// Two hundred nights or more on which both units are for sale at a price
	/// and under no rule, nobody having booked either.
	pub free: DateRange,
	/// A unit and nights of it with no room left.
	pub taken: RoomStay,
	/// What the business sells in.
	pub currency: Currency,
	/// A new guest with every detail the product stores, a name of two words
	/// among them.
	pub guest: BookFor,
	/// Where that guest lives, `None` where the product keeps no address.
	pub home: Option<GuestHome>,
	/// A guest the product knows, `None` where it lacks
	/// [`BookingAbility::KnownGuests`].
	pub known: Option<ContactId>,
	/// How often the mock has told the guest of a booking, which no method
	/// answers.
	pub told: Arc<dyn Fn(&BookingId) -> usize + Send + Sync>,
}

impl ContractSuite for Stays {
	type MockIds = StaysMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = StaysSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.units().await?;
			suite.nights().await?;
			suite.prices().await?;
			suite.sales().await?;
			suite.books().await?;
			suite.clashes().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct StaysSuite {
	checks: ContractChecks,
	handle: Stays,
	ids: StaysMockIds,
}

impl StaysSuite {
	/// How many nights each act has to itself.
	const ACT: i64 = 4;

	/// Every unit is answered as it is.
	async fn units(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let sorted = |mut units: Vec<Unit>| {
			units.sort_by(|left, right| left.id.cmp(&right.id));
			units
		};
		let units = checks.ok("units", handle.units().await)?;
		let is_whole = sorted(units) == sorted(ids.units.clone());
		self.expect("units", "units, each as it is", is_whole)?;
		checks.read("units", || handle.units()).await
	}

	/// Each night of a range is answered in order, the last included, sold out
	/// ones as having no room.
	async fn nights(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. free ones, one by one
		let range = self.act(checks.next_act(), 3)?;
		let nights = self.read(&ids.unit, range).await?;
		let (first, _) = range.to_days()?;
		let is_in_order = nights.len() == 3
			&& (0..)
				.zip(&nights)
				.all(|(day, night)| night.date == first.add_days(day));
		self.expect("nights", "each night, in order", is_in_order)?;
		let is_free = nights.iter().all(|night| {
			night.rooms_left > 0
				&& night
					.price
					.is_some_and(|price| price.currency() == ids.currency)
				&& night.min_nights.is_none()
				&& night.max_nights.is_none()
				&& !night.no_arrival
				&& !night.no_departure
		});
		self.expect("nights", "price of nights under no rule", is_free)?;
		// 2. what they come to, and no more
		let stay = RoomStay {
			unit: ids.unit.clone(),
			nights: range,
		};
		let quoted = checks.ok("quote", handle.quote(stay).await)?;
		let total = Self::sum(&nights)?;
		self.expect("quote", "sum of its nights", quoted == total)?;
		// 3. sold out ones
		let taken = self.read(&ids.taken.unit, ids.taken.nights).await?;
		let is_taken = !taken.is_empty()
			&& taken.iter().all(|night| night.rooms_left == 0);
		self.expect("nights", "nights with no room left", is_taken)?;
		let quoted = handle.quote(ids.taken.clone()).await;
		let is_refused = checks.ok("quote", quoted)?.is_none();
		self.expect("quote", "`None` for nights taken", is_refused)?;
		// 4. every way a vendor refuses
		let ask = || handle.nights(ids.unit.clone(), range);
		checks.read("nights", ask).await?;
		checks.missing_parent("nights", ask).await
	}

	/// A price and a rule are each written alone, on the nights named alone.
	async fn prices(&self) -> Result {
		let Self { checks, ids, .. } = self;
		let act = checks.next_act();
		let around = self.act(act, 4)?;
		let (first, _) = around.to_days()?;
		let middle = DateRange::days(first.add_days(1), first.add_days(2))?;
		let mut held = self.read(&ids.unit, around).await?;
		let update = |unit: &UnitId| NightsUpdate {
			unit: unit.clone(),
			nights: middle,
			on_sale: None,
			price: None,
			min_nights: None,
		};
		let price = Money::from_minor_units(123_400, ids.currency);
		// 1. the price, of two units together
		self.write(
			[&ids.unit, &ids.other]
				.map(|unit| NightsUpdate {
					price: Some(price),
					..update(unit)
				})
				.into(),
		)
		.await?;
		for night in &mut held[1..=2] {
			night.price = Some(price);
		}
		self.reads(&ids.unit, around, "price", &held).await?;
		let is_other = self
			.read(&ids.other, middle)
			.await?
			.iter()
			.all(|night| night.price == Some(price));
		self.expect("set nights", "price of a second unit", is_other)?;
		// 2. the shortest stay, the price kept
		self.write(vec![NightsUpdate {
			min_nights: Some(3),
			..update(&ids.unit)
		}])
		.await?;
		for night in &mut held[1..=2] {
			night.min_nights = Some(3);
		}
		self.reads(&ids.unit, around, "shortest stay", &held)
			.await?;
		let quoted = self
			.handle
			.quote(RoomStay {
				unit: ids.unit.clone(),
				nights: middle,
			})
			.await;
		let is_short = checks.ok("quote", quoted)?.is_none();
		self.expect("quote", "`None` for too short a stay", is_short)?;
		// 3. the price again, the rule kept
		self.write(vec![NightsUpdate {
			price: Some(price),
			..update(&ids.unit)
		}])
		.await?;
		self.reads(&ids.unit, around, "rules, kept", &held).await
	}

	/// Nights are taken off sale and put back, or said to be the vendor's to
	/// close.
	async fn sales(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let nights = self.act(checks.next_act(), 2)?;
		let update = |on_sale| {
			vec![NightsUpdate {
				unit: ids.unit.clone(),
				nights,
				on_sale: Some(on_sale),
				price: None,
				min_nights: None,
			}]
		};
		if !handle.supports(BookingAbility::CloseNights) {
			let refused = handle.set_nights(update(false));
			checks.ability("set nights", false, refused).await?;
			return OK;
		}
		let held = self.read(&ids.unit, nights).await?;
		self.write(update(false)).await?;
		let closed = self.read(&ids.unit, nights).await?;
		let is_closed = closed.iter().all(|night| night.rooms_left == 0);
		self.expect("set nights", "nights off sale", is_closed)?;
		self.write(update(true)).await?;
		self.reads(&ids.unit, nights, "nights back on sale", &held)
			.await
	}

	/// A stay is booked as asked, its last night included, once for each token.
	async fn books(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. as asked, and as it then reads
		let act = checks.next_act();
		let nights = self.act(act, Self::ACT)?;
		let (first, _) = nights.to_days()?;
		let room = RoomStay {
			unit: ids.unit.clone(),
			nights: DateRange::days(first, first.add_days(1))?,
		};
		let before = self.read(&ids.unit, nights).await?;
		let stay = self.stay(vec![room.clone()]);
		let booked = handle.book(stay.clone(), CallToken::mint()).await;
		let booked = checks.ok("book", booked)?;
		let made = booked.booking;
		let is_as_asked = made.reserved
			== Reserved::Stay {
				rooms: vec![room],
				adults: stay.adults,
				children: stay.children,
			} && made.status.holds_space();
		self.expect("book", "rooms, nights and guests", is_as_asked)?;
		let read = self.booking(&made.id).await?;
		self.expect("book", "booking as it then reads", read == made)?;
		if let BookFor::New { name, email, phone } = &ids.guest {
			let guest = &made.guest;
			let is_guest = guest.name.as_ref() == Some(name)
				&& guest.email.as_ref() == Some(email)
				&& guest.phone == *phone;
			self.expect("book", "guest", is_guest)?;
		}
		let is_alone = booked.clashes == Some(Vec::new());
		self.expect("book", "clashes, there being none", is_alone)?;
		// 2. the nights slept are taken, and the day of leaving is not
		let after = self.read(&ids.unit, nights).await?;
		let taken = before
			.iter()
			.zip(&after)
			.map(|(before, after)| before.rooms_left - after.rooms_left)
			.collect::<Vec<_>>();
		self.expect("book", "nights and no other", taken == [1, 1, 0, 0])?;
		// 3. two rooms together
		let nights = self.act(checks.next_act(), 1)?;
		let rooms = [&ids.unit, &ids.other]
			.map(|unit| RoomStay {
				unit: unit.clone(),
				nights,
			})
			.to_vec();
		let booked = handle
			.book(self.stay(rooms.clone()), CallToken::mint())
			.await;
		if let Some(booked) = Self::unless_unsupported(booked)? {
			let Reserved::Stay {
				rooms: mut held,
				adults,
				..
			} = self.booking(&booked.booking.id).await?.reserved
			else {
				bevybail!("`book` made a stay that reads as no stay");
			};
			held.sort_by_key(|room| *room != rooms[0]);
			self.expect(
				"book",
				"both rooms, and guests counted once",
				held == rooms && adults == stay.adults,
			)?;
		}
		// 4. once
		let is_keyed = handle.supports(BookingAbility::Keyed);
		checks
			.act(
				"book",
				is_keyed,
				|act, token| {
					let (this, handle) = (self.clone(), handle.clone());
					Box::pin(async move {
						let room = this.act_room(act)?;
						handle.book(this.stay(vec![room]), token).await
					})
				},
				|act| {
					let this = self.clone();
					Box::pin(
						async move { this.count(this.act_room(act)?).await },
					)
				},
			)
			.await
	}

	/// Nights already taken are refused, or booked and the clash named.
	async fn clashes(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let stay = self.stay(vec![ids.taken.clone()]);
		let answer = handle.book(stay, CallToken::mint()).await;
		let is_taken = |err: &BevyError| {
			matches!(
				err.downcast_ref::<BookingError>(),
				Some(BookingError::Taken)
			)
		};
		match answer {
			Err(err) if is_taken(&err) => OK,
			Ok(_) if handle.supports(BookingAbility::RefuseClashes) => {
				bevybail!("`book` sold a night twice, with `RefuseClashes`")
			}
			answer => {
				let clashes = checks.ok("book", answer)?.clashes;
				let is_named = clashes.is_some_and(|ids| !ids.is_empty());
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
		} = self;
		let room =
			|| -> Result<_> { vec![self.act_room(checks.next_act())?].xok() };
		// 1. telling the guest or not
		let can_choose = handle.supports(BookingAbility::ChooseNotice);
		for (notice, expected) in [(Notice::Silent, 0), (Notice::Send, 1)] {
			let stay = NewStay {
				notice: Some(notice),
				..self.stay(room()?)
			};
			let answer = self.book(stay);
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
		let answer = self.book(NewStay {
			guest: BookFor::Known(contact.clone()),
			..self.stay(room()?)
		});
		let booked = checks.ability("book", is_known, answer).await?;
		if let Some(booked) = booked {
			let is_theirs = booked.booking.guest.contact == Some(contact);
			self.expect("book", "known guest", is_theirs)?;
		}
		// 3. a price of the business' own, written or refused and never dropped
		let total = Money::from_minor_units(4_200, ids.currency);
		let answer = self
			.book(NewStay {
				total: Some(total),
				..self.stay(room()?)
			})
			.await;
		if let Some(booked) = Self::unless_unsupported(answer)? {
			let is_asked = booked.booking.total == Some(total);
			self.expect("book", "total, as asked", is_asked)?;
		}
		OK
	}

	// ---- what the checks are made of ----

	/// The first `count` of the nights the act of this number has to itself.
	fn act(&self, act: usize, count: i64) -> Result<DateRange> {
		let (first, last) = self.ids.free.to_days()?;
		let first = first.add_days(act as i64 * Self::ACT);
		if first.add_days(Self::ACT) > last {
			bevybail!("give the mock more `free` nights");
		}
		DateRange::days(first, first.add_days(count - 1))
	}

	/// One night of the act of this number.
	fn act_room(&self, act: usize) -> Result<RoomStay> {
		RoomStay {
			unit: self.ids.unit.clone(),
			nights: self.act(act, 1)?,
		}
		.xok()
	}

	fn stay(&self, rooms: Vec<RoomStay>) -> NewStay {
		NewStay {
			rooms,
			adults: 2,
			children: 0,
			guest: self.ids.guest.clone(),
			home: self.ids.home.clone(),
			total: None,
			notice: None,
		}
	}

	fn book(&self, stay: NewStay) -> Reply<Booked> {
		let handle = self.handle.clone();
		Box::pin(async move { handle.book(stay, CallToken::mint()).await })
	}

	async fn write(&self, updates: Vec<NightsUpdate>) -> Result {
		let written = self.handle.set_nights(updates).await;
		self.checks.ok("set nights", written)?;
		OK
	}

	async fn read(
		&self,
		unit: &UnitId,
		nights: DateRange,
	) -> Result<Vec<Night>> {
		let nights = self.handle.nights(unit.clone(), nights).await;
		self.checks.ok("nights", nights)
	}

	/// The nights must now read as `held`.
	async fn reads(
		&self,
		unit: &UnitId,
		nights: DateRange,
		field: &str,
		held: &[Night],
	) -> Result {
		let read = self.read(unit, nights).await?;
		self.expect("set nights", field, read == held)
	}

	fn sum(nights: &[Night]) -> Result<Option<Money>> {
		let mut total = None::<Money>;
		for price in nights.iter().filter_map(|night| night.price) {
			total = match total {
				Some(total) => total.checked_add(price)?,
				None => price,
			}
			.xmap(Some);
		}
		total.xok()
	}

	/// How many bookings standing hold this room.
	async fn count(&self, room: RoomStay) -> Result<usize> {
		self.checks
			.listing("list", |page| self.ids.bookings.list(room.nights, page))
			.await?
			.iter()
			.filter(|booking| {
				booking.status.holds_space()
					&& matches!(
						&booking.reserved,
						Reserved::Stay { rooms, .. } if rooms.contains(&room)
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

	/// The answer, `None` where the product said it cannot do that.
	fn unless_unsupported<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err) if err.is::<Unsupported>() => None.xok(),
			answer => answer.map(Some),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

impl Clone for StaysSuite {
	fn clone(&self) -> Self {
		Self {
			checks: self.checks.clone(),
			handle: self.handle.clone(),
			ids: self.ids.clone(),
		}
	}
}

#[cfg(test)]
pub(super) mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::Mutex;
	use std::sync::MutexGuard;
	use std::sync::PoisonError;

	// ---- the adapter ----

	/// An adapter's mistake a suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	pub enum InnFlaw {
		#[default]
		Absent,
		/// An act is sent again whenever its reply is lost, so happens twice.
		Resends,
		/// The days asked for are not told to the vendor.
		ForgetsFilters,
		/// A booking made on a channel is changed as any other.
		ForgetsChannels,
		/// A notice it was asked for is not sent.
		DropsNotice,
		/// The last night is written as the day of leaving.
		LosesLastNight,
		/// What an update leaves alone is written as nothing.
		ClearsRules,
	}

	/// The rooms of an inn, which knows no guest and honors no key.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<InnRooms>)]
	pub struct InnRooms {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: InnFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for InnRooms {
		const ID: &'static str = "inn_rooms";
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
			let desk = InnDesk {
				api: OfficeApi(api),
				flaw: self.flaw,
			};
			mount.contract(Bookings::new(desk.clone()))?;
			mount.contract(Stays::new(desk))
		}
	}

	#[derive(Clone)]
	struct InnDesk {
		api: OfficeApi,
		flaw: InnFlaw,
	}

	impl InnDesk {
		/// The nights to write for those asked.
		fn written(&self, nights: DateRange) -> Result<DateRange> {
			let (first, last) = nights.to_days()?;
			match self.flaw {
				InnFlaw::LosesLastNight if last > first => {
					DateRange::days(first, last.add_days(-1))
				}
				_ => nights.xok(),
			}
		}

		fn told(&self, notice: Option<Notice>) -> bool {
			notice == Some(Notice::Send) && self.flaw != InnFlaw::DropsNotice
		}

		/// Do `action` to a booking no channel made.
		fn change<T: 'static + Send + DeserializeOwned>(
			&self,
			action: &'static str,
			booking: BookingId,
			change: serde_json::Value,
		) -> Reply<T> {
			let this = self.clone();
			Box::pin(async move {
				let held =
					this.get(booking.clone()).await?.ok_or_else(|| {
						bevyhow!("there is no booking `{booking}`")
					})?;
				if let Some(channel) = held.channel
					&& this.flaw != InnFlaw::ForgetsChannels
				{
					return Err(BookingError::MadeElsewhere { channel }.into());
				}
				let arguments = json!([booking, change]);
				this.api.call(action, arguments, Resend::Safe).await
			})
		}
	}

	impl ProductProvider for InnDesk {
		fn id(&self) -> &'static str { "inn_rooms" }
		fn describe(&self) -> String { "inn rooms".into() }
	}

	impl BookingProvider for InnDesk {
		fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
			match ability {
				BookingAbility::KnownGuests => Some("it keeps no guests"),
				BookingAbility::Keyed => Some("no key is documented"),
				_ => None,
			}
		}
		fn list(
			&self,
			days: DateRange,
			page: Option<PageCursor>,
		) -> Reply<Paged<Booking>> {
			let days = (self.flaw != InnFlaw::ForgetsFilters).then_some(days);
			self.api.call("list", json!([days, page]), Resend::Safe)
		}
		fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
			self.api.find("get", json!(booking))
		}
		fn answer(
			&self,
			booking: BookingId,
			answer: RequestAnswer,
		) -> Reply<Booking> {
			let arguments = json!([booking, answer]);
			self.api.call("answer", arguments, Resend::Safe)
		}
		fn reschedule(
			&self,
			booking: BookingId,
			to: EventSpan,
		) -> Reply<Booking> {
			let nights = match to {
				EventSpan::Days(nights) => self.written(nights),
				EventSpan::Times(_) => Err(bevyhow!("a stay is of nights")),
			};
			match nights {
				Ok(nights) => self.change("move", booking, json!(nights)),
				Err(err) => Box::pin(async move { Err(err) }),
			}
		}
		fn cancel(
			&self,
			booking: BookingId,
			cancellation: Cancellation,
		) -> Reply {
			let told = self.told(cancellation.notice);
			self.change("cancel", booking, json!(told))
		}
	}

	impl StayProvider for InnDesk {
		fn units(&self) -> Reply<Vec<Unit>> {
			self.api.call("units", json!(null), Resend::Safe)
		}
		fn nights(&self, unit: UnitId, nights: DateRange) -> Reply<Vec<Night>> {
			self.api.call("nights", json!([unit, nights]), Resend::Safe)
		}
		fn set_nights(
			&self,
			mut updates: Vec<NightsUpdate>,
		) -> Reply<NightsWrite> {
			if self.flaw == InnFlaw::ClearsRules {
				for update in &mut updates {
					update.min_nights.get_or_insert(1);
				}
			}
			self.api.call("set-nights", json!(updates), Resend::Safe)
		}
		fn book(&self, stay: NewStay, _: CallToken) -> Reply<Booking> {
			let told = self.told(stay.notice);
			let resend = match self.flaw {
				InnFlaw::Resends => OfficeFlaw::Resends.resend(),
				_ => OfficeFlaw::Absent.resend(),
			};
			let booked = self.api.call("book", json!([stay, told]), resend);
			Box::pin(async move {
				match booked.await {
					Err(err)
						if err.downcast_ref::<ApiError>().is_some_and(
							|err| err.failure.kind == ApiFailureKind::Conflict,
						) =>
					{
						Err(BookingError::Taken.into())
					}
					booked => booked,
				}
			})
		}
	}

	// ---- its mock ----

	#[derive(Clone)]
	pub struct InnMock(Arc<Mutex<InnState>>);

	struct InnState {
		bookings: Vec<Booking>,
		/// Each night written, as it was last.
		written: HashMap<(UnitId, Date), Night>,
		/// Those off sale.
		closed: HashSet<(UnitId, Date)>,
		/// The booking of each message to a guest.
		told: Vec<BookingId>,
	}

	impl Default for InnMock {
		/// Eight bookings of the loft in March, two requests, one canceled and
		/// one from a channel among them, and one in April. The barn is taken
		/// for a night in May.
		fn default() -> Self {
			let bookings = (1..=10)
				.map(|index: u32| {
					let (unit, month, day) = match index {
						// the last of March, then the first of April
						7 => ("loft", 3, 31),
						9 => ("loft", 4, 1),
						10 => ("barn", 5, 1),
						_ => ("loft", 3, index * 3 - 2),
					};
					let day = Date::from_civil(2027, month, day).unwrap();
					let nights = DateRange::days(day, day.add_days(1)).unwrap();
					Booking {
						id: Self::id(index),
						status: match index {
							4 => BookingStatus::Canceled,
							5 | 6 => BookingStatus::Requested { until: None },
							_ => BookingStatus::Confirmed,
						},
						reserved: Reserved::Stay {
							rooms: vec![RoomStay {
								unit: UnitId::parse(unit).unwrap(),
								nights,
							}],
							adults: 2,
							children: 1,
						},
						guest: Self::guest(),
						channel: (index == 7).then(|| "airbnb".into()),
						total: None,
					}
				})
				.collect();
			Self(Arc::new(Mutex::new(InnState {
				bookings,
				written: default(),
				closed: default(),
				told: default(),
			})))
		}
	}

	impl InnMock {
		fn id(index: u32) -> BookingId {
			BookingId::parse(&index.to_string()).unwrap()
		}

		fn guest() -> Guest {
			Guest {
				contact: None,
				name: Some("Wren Hill".into()),
				email: Some("wren@example.com".into()),
				phone: Some("5550 1234".into()),
			}
		}

		fn state(&self) -> MutexGuard<'_, InnState> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		pub fn transport(&self) -> MockTransport {
			MockTransport::new(self.clone())
		}

		pub fn scene(flaw: InnFlaw) -> String {
			format!(
				r#"
<OfficeAccount bx:ref="office" name="office"/>
<InnRooms account=$entity:office flaw={flaw:?} verbs=["bookings", "stays"]/>
"#
			)
		}

		fn told(&self) -> Arc<dyn Fn(&BookingId) -> usize + Send + Sync> {
			let this = self.clone();
			Arc::new(move |id| {
				this.state().told.iter().filter(|told| *told == id).count()
			})
		}

		pub fn booking_ids(&self) -> BookingsMockIds {
			let day = |day: u32| Date::from_civil(2027, 3, day).unwrap();
			BookingsMockIds {
				days: DateRange::days(day(1), day(31)).unwrap(),
				bookings: (1..=8).map(Self::id).collect(),
				outside: Self::id(9),
				canceled: Some(Self::id(4)),
				open: [1, 2, 3, 8].map(Self::id).into(),
				guest: Self::guest(),
				channel: Some(Self::id(7)),
				requests: [5, 6].map(Self::id).into(),
				free: EventSpan::Days(
					DateRange::days(day(25), day(26)).unwrap(),
				),
				missing: BookingId::parse("no-such").unwrap(),
				told: self.told(),
			}
		}

		fn stay_ids(&self, bookings: Bookings) -> StaysMockIds {
			let unit = |id: &str| UnitId::parse(id).unwrap();
			let may = Date::from_civil(2027, 5, 1).unwrap();
			let free = Date::from_civil(2028, 1, 1).unwrap();
			let guest = Self::guest();
			StaysMockIds {
				bookings,
				units: InnState::units(),
				unit: unit("loft"),
				other: unit("barn"),
				free: DateRange::days(free, free.add_days(365)).unwrap(),
				taken: RoomStay {
					unit: unit("barn"),
					nights: DateRange::days(may, may).unwrap(),
				},
				currency: InnState::currency(),
				guest: BookFor::New {
					name: guest.name.unwrap(),
					email: guest.email.unwrap(),
					phone: guest.phone,
				},
				home: None,
				known: None,
				told: self.told(),
			}
		}
	}

	impl InnState {
		fn currency() -> Currency { Currency::parse("AUD").unwrap() }

		fn units() -> Vec<Unit> {
			[("loft", 2), ("barn", 1)]
				.map(|(id, rooms)| Unit {
					id: UnitId::parse(id).unwrap(),
					name: id.into(),
					rooms,
					max_guests: 4,
				})
				.into()
		}

		/// Each night of `range`, its last included.
		fn dates(range: DateRange) -> Result<Vec<Date>> {
			let (first, last) = range.to_days()?;
			(0..=first.days_until(last))
				.map(|day| first.add_days(day))
				.collect::<Vec<_>>()
				.xok()
		}

		/// How many rooms of `unit` are booked on `date`.
		fn held(&self, unit: &UnitId, date: Date) -> Result<u32> {
			let mut held = 0;
			for booking in &self.bookings {
				let Reserved::Stay { rooms, .. } = &booking.reserved else {
					continue;
				};
				for room in rooms.iter().filter(|room| {
					booking.status.holds_space() && room.unit == *unit
				}) {
					held += Self::dates(room.nights)?.contains(&date) as u32;
				}
			}
			held.xok()
		}

		fn night(&self, unit: &Unit, date: Date) -> Result<Night> {
			let key = (unit.id.clone(), date);
			let is_closed = self.closed.contains(&key);
			let night =
				self.written.get(&key).cloned().unwrap_or_else(|| Night {
					date,
					rooms_left: 0,
					price: Some(Money::from_minor_units(
						10_000,
						Self::currency(),
					)),
					min_nights: None,
					max_nights: None,
					no_arrival: false,
					no_departure: false,
				});
			let left = unit.rooms.saturating_sub(self.held(&unit.id, date)?);
			Night {
				rooms_left: if is_closed { 0 } else { left },
				..night
			}
			.xok()
		}

		fn unit(id: &UnitId) -> Option<Unit> {
			Self::units().into_iter().find(|unit| unit.id == *id)
		}

		fn set_nights(&mut self, updates: Vec<NightsUpdate>) -> Result {
			for update in updates {
				let unit = Self::unit(&update.unit)
					.ok_or_else(|| bevyhow!("no such unit"))?;
				for date in Self::dates(update.nights)? {
					let mut night = self.night(&unit, date)?;
					night.price = update.price.or(night.price);
					night.min_nights = update
						.min_nights
						.or(night.min_nights)
						.filter(|nights| *nights > 1);
					let key = (unit.id.clone(), date);
					match update.on_sale {
						Some(true) => {
							self.closed.remove(&key);
						}
						Some(false) => {
							self.closed.insert(key.clone());
						}
						None => {}
					}
					self.written.insert(key, night);
				}
			}
			OK
		}

		/// Refused where a room is taken, at its price or the one asked.
		fn book(&mut self, stay: NewStay, is_told: bool) -> Result<Response> {
			let mut total = Money::from_minor_units(0, Self::currency());
			for room in &stay.rooms {
				let Some(unit) = Self::unit(&room.unit) else {
					return Response::not_found().xok();
				};
				for date in Self::dates(room.nights)? {
					let night = self.night(&unit, date)?;
					if night.rooms_left == 0 {
						return Response::from_status(StatusCode::CONFLICT)
							.xok();
					}
					if let Some(price) = night.price {
						total = total.checked_add(price)?;
					}
				}
			}
			let BookFor::New { name, email, phone } = stay.guest else {
				return Response::from_status(StatusCode::BAD_REQUEST).xok();
			};
			let booking = Booking {
				id: InnMock::id(self.bookings.len() as u32 + 1),
				status: BookingStatus::Confirmed,
				reserved: Reserved::Stay {
					rooms: stay.rooms,
					adults: stay.adults,
					children: stay.children,
				},
				guest: Guest {
					contact: None,
					name: Some(name),
					email: Some(email),
					phone,
				},
				channel: None,
				total: Some(stay.total.unwrap_or(total)),
			};
			if is_told {
				self.told.push(booking.id.clone());
			}
			self.bookings.push(booking.clone());
			Response::with_json(&booking)
		}

		fn starts_within(booking: &Booking, days: DateRange) -> Result<bool> {
			let Reserved::Stay { rooms, .. } = &booking.reserved else {
				return false.xok();
			};
			let Some(room) = rooms.first() else {
				return false.xok();
			};
			let (start, _) = room.nights.to_days()?;
			Self::dates(days)?.contains(&start).xok()
		}

		fn answer(&mut self, action: &str, body: &[u8]) -> Result<Response> {
			match action {
				"units" => return Response::with_json(&Self::units()),
				"nights" => {
					let (unit, nights) =
						serde_json::from_slice::<(UnitId, DateRange)>(body)?;
					let Some(unit) = Self::unit(&unit) else {
						return Response::not_found().xok();
					};
					let nights = Self::dates(nights)?
						.into_iter()
						.map(|date| self.night(&unit, date))
						.collect::<Result<Vec<_>>>()?;
					return Response::with_json(&nights);
				}
				"set-nights" => {
					self.set_nights(serde_json::from_slice(body)?)?;
					return Response::with_json(&NightsWrite::Applied);
				}
				"book" => {
					let (stay, is_told) = serde_json::from_slice(body)?;
					return self.book(stay, is_told);
				}
				"list" => {
					let (days, page) = serde_json::from_slice::<(
						Option<DateRange>,
						Option<PageCursor>,
					)>(body)?;
					let mut held = Vec::new();
					for booking in &self.bookings {
						let is_asked = match days {
							Some(days) => Self::starts_within(booking, days)?,
							None => true,
						};
						if is_asked {
							held.push(booking.clone());
						}
					}
					return Response::with_json(&OfficeReplies::page(
						held, page,
					));
				}
				_ => {}
			}
			// what is left is of one booking, and what becomes of it
			let asked = serde_json::from_slice::<serde_json::Value>(body)?;
			let (id, change) = match asked.as_array() {
				Some(asked) => (asked[0].clone(), asked[1].clone()),
				None => (asked, json!(null)),
			};
			let Some(held) =
				self.bookings.iter_mut().find(|held| json!(held.id) == id)
			else {
				return Response::not_found().xok();
			};
			match action {
				"get" => {}
				"answer" => {
					held.status = match serde_json::from_value(change)? {
						RequestAnswer::Accept => BookingStatus::Confirmed,
						RequestAnswer::Decline => BookingStatus::Declined,
					};
				}
				"move" => {
					let nights = serde_json::from_value(change)?;
					if let Reserved::Stay { rooms, .. } = &mut held.reserved {
						rooms.iter_mut().for_each(|room| room.nights = nights);
					}
				}
				"cancel" => {
					held.status = BookingStatus::Canceled;
					if change == json!(true) {
						self.told.push(held.id.clone());
					}
					return Response::with_json(&());
				}
				_ => return Response::not_found().xok(),
			}
			Response::with_json(held)
		}
	}

	impl VendorMock for InnMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<InnRooms>();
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

	async fn run(flaw: InnFlaw) -> Result {
		let mock = InnMock::default();
		let held = mock.clone();
		mock.transport()
			.run(&InnMock::scene(flaw), move |scene| async move {
				let ids = held.stay_ids(scene.handle::<Bookings>().await?);
				let stays = scene.handle::<Stays>().await?;
				Stays::run(stays, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: InnFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// An inn that sells no night twice.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(InnFlaw::Absent).await.unwrap(); }

	/// One that books again when its reply is lost is found out, the second
	/// room of the loft having been free.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_act_done_twice() {
		found(InnFlaw::Resends)
			.await
			.xpect_contains("happened 2 times");
	}

	/// A price written over a rule it was not asked to touch.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_rule_cleared() {
		found(InnFlaw::ClearsRules)
			.await
			.xpect_contains("rules, kept");
	}

	/// A notice asked for and not honored is said.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_notice_dropped() {
		found(InnFlaw::DropsNotice)
			.await
			.xpect_contains("notice, as chosen");
	}
}
