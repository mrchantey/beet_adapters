//! Which nights each place was served, by which a block of ours coming back is
//! told from a booking of its own.
//!
//! A night booked at one place is published to a second, which blocks it and
//! may export that block as its own. Were that believed, each would go on
//! holding the night because the other does, long after its guest canceled. No
//! file says where a night came from, so what was served is written down:
//!
//! ```mermaid
//! flowchart TD
//! 	Night[A night held at place P] --> Served{Was P served it?}
//! 	Served -->|no| Own[P's own, published to all but P]
//! 	Served -->|yes| Held{Is it still in P's feed?}
//! 	Held -->|yes| Echo[Taken for an echo, published on P's word nowhere]
//! 	Held -->|no| Grace{Was P's calendar read<br/>since it had the grace to catch up?}
//! 	Grace -->|no| Echo
//! 	Grace -->|yes| Own
//! ```
use crate::prelude::*;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// A night a subscriber was served, a row of the package's tables, so that its
/// block coming back is known for an echo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ServedNight {
	pub subscriber: SmolStr,
	/// The subscriber's own calendar, where the block would come back.
	pub calendar: CalendarId,
	pub night: Date,
	/// Where the night was taken, ie another place.
	pub origin: SmolStr,
	/// When it was first served.
	pub fetched: Timestamp,
	/// Once it is served no longer, when the subscriber's calendar is to have
	/// caught up: a block still in it later than this is its own.
	pub settles: Option<Timestamp>,
}

impl TableStoreRow for ServedNight {
	fn table_name() -> SmolStr { "served_night".into() }
	fn key(&self) -> TableKey {
		format!("{}/{}/{}", self.subscriber, self.calendar, self.night).into()
	}
}

impl ServedNight {
	/// Whether the night, held by a calendar read at `as_of`, is held for no
	/// more than having been served.
	fn is_echo(&self, as_of: Timestamp) -> bool {
		self.settles.is_none_or(|settles| as_of <= settles)
	}
}

/// The nights one calendar holds, as of when.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct HeldNights {
	/// Which place's it is, ie an [`IcsFeed`]'s.
	pub place: SmolStr,
	pub calendar: CalendarId,
	pub nights: BTreeSet<Date>,
	pub as_of: Timestamp,
}

impl HeldNights {
	/// The nights of `busy` from `first` to `last`, by the clocks of `zone`: a
	/// night is taken by what lasts to the midnight ending its day, so a stay
	/// leaves the day it checks out free, and a meeting takes none.
	pub fn nights(
		busy: &BusyTimes,
		zone: &TimeZoneId,
		first: Date,
		last: Date,
	) -> Result<BTreeSet<Date>> {
		let mut nights = BTreeSet::new();
		for time in &busy.times {
			let mut night =
				ZonedTime::new(time.since, zone.clone()).date()?.max(first);
			while night <= last
				&& ZonedTime::start_of_day(night.add_days(1), zone.clone())?.at
					<= time.until
			{
				nights.insert(night);
				night = night.add_days(1);
			}
		}
		nights.xok()
	}
}

/// The rows of [`ServedNight`], by whose calendar they are about.
#[derive(Debug, Default)]
pub(super) struct BusyLedger(
	BTreeMap<(SmolStr, CalendarId), BTreeMap<Date, ServedNight>>,
);

/// What a subscriber is served now, and the rows that makes of it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ServedNights {
	pub nights: BTreeSet<Date>,
	pub written: Vec<ServedNight>,
	pub removed: Vec<ServedNight>,
}

impl BusyLedger {
	pub fn new(rows: impl IntoIterator<Item = ServedNight>) -> Self {
		let mut ledger = Self::default();
		for row in rows {
			ledger
				.0
				.entry((row.subscriber.clone(), row.calendar.clone()))
				.or_default()
				.insert(row.night, row);
		}
		ledger
	}

	/// Each night `held` holds on its own word.
	fn own<'a>(
		&'a self,
		held: &'a HeldNights,
	) -> impl Iterator<Item = Date> + 'a {
		let served = self.0.get(&(held.place.clone(), held.calendar.clone()));
		held.nights.iter().copied().filter(move |night| {
			!served
				.and_then(|served| served.get(night))
				.is_some_and(|row| row.is_echo(held.as_of))
		})
	}

	/// What `subscriber` is served at `now` of the calendars `held`, whose
	/// nights begin at `first`, it being given `grace` to catch up with a night
	/// it is served no longer.
	pub fn serve(
		&self,
		subscriber: &SmolStr,
		grace: Duration,
		held: &[HeldNights],
		first: Date,
		now: Timestamp,
	) -> ServedNights {
		// 1. what every other place holds on its own word, and who said so first
		let (own, others) = held
			.iter()
			.partition::<Vec<_>, _>(|held| held.place == *subscriber);
		let mut taken = BTreeMap::<Date, SmolStr>::new();
		for other in others {
			for night in self.own(other) {
				taken.entry(night).or_insert_with(|| other.place.clone());
			}
		}
		// 2. less what the subscriber held before anybody told it to
		for calendar in &own {
			for night in self.own(calendar) {
				taken.remove(&night);
			}
		}
		// 3. what that makes of each of its calendars
		let mut answer = ServedNights::default();
		let none = BTreeMap::new();
		for calendar in own {
			let served = self
				.0
				.get(&(subscriber.clone(), calendar.calendar.clone()))
				.unwrap_or(&none);
			for (night, origin) in &taken {
				match served.get(night) {
					Some(row) if row.settles.is_none() => {}
					Some(row) => answer.written.push(ServedNight {
						settles: None,
						origin: origin.clone(),
						..row.clone()
					}),
					None => answer.written.push(ServedNight {
						subscriber: subscriber.clone(),
						calendar: calendar.calendar.clone(),
						night: *night,
						origin: origin.clone(),
						fetched: now,
						settles: None,
					}),
				}
			}
			for (night, row) in served {
				if taken.contains_key(night) {
					continue;
				}
				if *night < first || !row.is_echo(calendar.as_of) {
					answer.removed.push(row.clone());
				} else if row.settles.is_none() {
					answer.written.push(ServedNight {
						settles: Some(now + grace),
						..row.clone()
					});
				}
			}
		}
		answer.nights = taken.into_keys().collect();
		answer
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const GRACE: Duration = Duration::from_secs(3 * 60 * 60);

	fn day(day: u32) -> Date { Date::from_civil(2027, 3, day).unwrap() }

	/// So many hours into the test.
	fn hour(hour: i64) -> Timestamp {
		day(1).timestamp() + Duration::from_secs(hour as u64 * 60 * 60)
	}

	/// Three places, each of whose calendars is what it booked and what it was
	/// last served, as a place exporting its imports has it.
	struct Places {
		rows: Vec<ServedNight>,
		booked: BTreeMap<&'static str, BTreeSet<Date>>,
		imported: BTreeMap<&'static str, BTreeSet<Date>>,
	}

	impl Places {
		fn new() -> Self {
			Self {
				rows: default(),
				booked: ["lets", "stays", "rooms"]
					.map(|place| (place, default()))
					.into(),
				imported: default(),
			}
		}

		fn book(&mut self, place: &'static str, nights: &[u32]) {
			self.booked.insert(
				place,
				nights.iter().map(|night| day(*night)).collect(),
			);
		}

		fn held(&self, now: Timestamp) -> Vec<HeldNights> {
			self.booked
				.iter()
				.map(|(place, booked)| HeldNights {
					place: (*place).into(),
					calendar: CalendarId::parse("house").unwrap(),
					nights: booked
						.iter()
						.chain(self.imported.get(place).into_iter().flatten())
						.copied()
						.collect(),
					as_of: now,
				})
				.collect()
		}

		/// `place` reads its feed and blocks what is in it.
		fn fetch(&mut self, place: &'static str, now: Timestamp) -> Vec<u32> {
			let served = BusyLedger::new(self.rows.clone()).serve(
				&place.into(),
				GRACE,
				&self.held(now),
				day(1),
				now,
			);
			self.rows.retain(|row| {
				!served
					.removed
					.iter()
					.chain(&served.written)
					.any(|other| other.key() == row.key())
			});
			self.rows.extend(served.written);
			self.imported.insert(place, served.nights.clone());
			served.nights.iter().map(|night| night.civil().2).collect()
		}

		fn fetch_all(&mut self, now: Timestamp) -> [Vec<u32>; 3] {
			["lets", "stays", "rooms"].map(|place| self.fetch(place, now))
		}
	}

	/// A night canceled where it was booked is let go of everywhere, though
	/// every place exports what it imported.
	#[beet::test]
	fn an_echo_dies_out() {
		let mut places = Places::new();
		places.book("lets", &[10, 11]);
		for now in 0..4 {
			places
				.fetch_all(hour(now))
				.xpect_eq([vec![], vec![10, 11], vec![10, 11]]);
		}
		places.book("lets", &[11]);
		for now in 4..20 {
			places
				.fetch_all(hour(now))
				.xpect_eq([vec![], vec![11], vec![11]]);
		}
		places.book("lets", &[]);
		places
			.fetch_all(hour(20))
			.xpect_eq([(); 3].map(|_| Vec::<u32>::new()));
		places
			.fetch_all(hour(30))
			.xpect_eq([(); 3].map(|_| Vec::<u32>::new()));
		places.rows.xpect_empty();
	}

	/// A place that sold the night itself meanwhile holds it on its own word
	/// once it has had time to catch up, and not before.
	#[beet::test]
	fn a_block_that_stays_is_its_own() {
		let mut places = Places::new();
		places.book("lets", &[10]);
		places.fetch_all(hour(0));
		places.book("stays", &[10]);
		places.book("lets", &[]);
		for now in 1..=4 {
			places
				.fetch_all(hour(now))
				.xpect_eq([(); 3].map(|_| Vec::<u32>::new()));
		}
		places
			.fetch_all(hour(5))
			.xpect_eq([vec![10], vec![], vec![10]]);
	}

	/// A night two places sold is each one's own, whichever cancels.
	#[beet::test]
	fn a_night_held_before_it_was_served_is_its_own() {
		let mut places = Places::new();
		places.book("lets", &[10]);
		places.book("stays", &[10]);
		places
			.fetch_all(hour(0))
			.xpect_eq([vec![], vec![], vec![10]]);
		places.book("lets", &[]);
		places
			.fetch_all(hour(1))
			.xpect_eq([vec![10], vec![], vec![10]]);
	}

	/// A subscriber whose calendar has stopped being read is not taken to have
	/// caught up.
	#[beet::test]
	fn an_old_calendar_proves_nothing() {
		let stays = SmolStr::new("stays");
		let night = ServedNight {
			subscriber: stays.clone(),
			calendar: CalendarId::parse("house").unwrap(),
			night: day(10),
			origin: "lets".into(),
			fetched: hour(0),
			settles: Some(hour(5)),
		};
		let held = |as_of| HeldNights {
			place: stays.clone(),
			calendar: night.calendar.clone(),
			nights: [day(10)].into(),
			as_of,
		};
		let ledger = BusyLedger::new([night.clone()]);
		let serve = |as_of, first| {
			ledger.serve(&"lets".into(), GRACE, &[held(as_of)], first, hour(90))
		};
		serve(hour(5), day(1)).nights.is_empty().xpect_true();
		serve(hour(6), day(1)).nights.xpect_eq([day(10)].into());
		// its row goes once settled, or once the night is past
		for (as_of, first, removed) in [
			(hour(5), day(1), vec![]),
			(hour(6), day(1), vec![night.clone()]),
			(hour(5), day(11), vec![night.clone()]),
		] {
			ledger
				.serve(&stays, GRACE, &[held(as_of)], first, hour(90))
				.removed
				.xpect_eq(removed);
		}
	}

	#[beet::test]
	fn nights_end_at_midnight() {
		let zone = TimeZoneId::parse("Australia/Sydney").unwrap();
		let time = |clock: &str| {
			ZonedTime::from_local(clock, zone.clone()).unwrap().at
		};
		let nights = |since: &str, until: &str| {
			let range = TimeRange::new(time(since), time(until)).unwrap();
			let busy = BusyTimes::merged(vec![range], hour(0));
			HeldNights::nights(&busy, &zone, day(2), day(20))
				.unwrap()
				.iter()
				.map(|night| night.civil().2)
				.collect::<Vec<_>>()
		};
		// whole days, a stay with a check in, and a meeting
		nights("2027-03-10T00:00:00", "2027-03-12T00:00:00")
			.xpect_eq(vec![10, 11]);
		nights("2027-03-10T15:00:00", "2027-03-12T10:00:00")
			.xpect_eq(vec![10, 11]);
		nights("2027-03-10T09:00:00", "2027-03-10T17:00:00").xpect_empty();
		// no further than is asked for, whichever way
		nights("2027-01-01T00:00:00", "2027-03-04T00:00:00")
			.xpect_eq(vec![2, 3]);
		nights("2027-03-19T00:00:00", "2028-03-01T00:00:00")
			.xpect_eq(vec![19, 20]);
	}
}
