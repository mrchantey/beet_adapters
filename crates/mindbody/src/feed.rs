//! What has changed among a [`MindbodyDesk`]'s bookings.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// What a tag watches.
pub(crate) const BOOKINGS: &str = "bookings";

/// Mindbody says of no appointment when it changed, so those of the days ahead
/// are listed and compared with how each last was.
///
/// Who is at a class is a call for each class, so it is asked only of one whose
/// own numbers moved. Where one client leaves and another joins between two
/// polls neither may have, and both are told as it next changes.
pub(crate) struct MindbodyFeed {
	desk: MindbodyDesk,
}

/// How everything ahead was, which is the feed's cursor. It holds ids and
/// digests, nothing of what anybody booked.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Ahead {
	/// Tells a change from any before it, from when the feed began on.
	version: i64,
	bookings: BTreeMap<SmolStr, HeldMark>,
	classes: BTreeMap<SmolStr, HeldMark>,
}

/// The day something is on, since the epoch, and a digest of how it was.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct HeldMark(i64, u32);

impl HeldMark {
	fn new(day: Date, held: &impl core::fmt::Debug) -> Self {
		let digest = digest_ext::stable_u64(format!("{held:?}").as_bytes());
		Self(day.days(), digest as u32)
	}
}

impl MindbodyDesk {
	pub fn feed(&self) -> MindbodyFeed { MindbodyFeed { desk: self.clone() } }
}

impl MindbodyFeed {
	/// How many days of appointments are listed, from yesterday on.
	const APPOINTMENTS: i64 = 60;
	/// The same of classes, each a call the first time.
	const CLASSES: i64 = 14;

	/// How everything ahead is, a class as it `was` being taken for the same.
	async fn look(&self, was: &Ahead) -> Result<Ahead> {
		let zone = self.desk.zone().await?;
		let first = ZonedTime::new(Timestamp::now(), zone.clone())
			.date()?
			.add_days(-1);
		let mut ahead = Ahead {
			version: was.version,
			..default()
		};
		// 1. appointments
		let request = MindbodyDesk::appointments_between(
			first,
			first.add_days(Self::APPOINTMENTS),
		);
		let appointments = self
			.desk
			.all::<WireAppointment>("list appointments", request)
			.await?;
		for held in appointments.iter().filter(|held| !held.is_waiting()) {
			let day = WireTime::read(&held.start_date_time, &zone)?.date()?;
			let id = BookingRef::Appointment(held.id).id()?;
			ahead
				.bookings
				.insert(id.as_str().into(), HeldMark::new(day, held));
		}
		// 2. classes, and who is at each that moved
		let request =
			MindbodyDesk::classes_between(first, first.add_days(Self::CLASSES));
		let classes =
			self.desk.all::<WireClass>("list classes", request).await?;
		for class in classes {
			let day = WireTime::read(&class.start_date_time, &zone)?.date()?;
			let id = SmolStr::from(class.id.to_string());
			// what is true of every place at it, and what tells of any
			let shared = (
				&class.start_date_time,
				&class.end_date_time,
				class.is_canceled,
				class.with()?,
			);
			let mark = HeldMark::new(
				day,
				&(
					&shared,
					&class.last_modified_date_time,
					class.total_booked,
					class.total_signed_in,
				),
			);
			match was.classes.get(&id) == Some(&mark) {
				true => {
					let at = format!("{id}:");
					let same = was
						.bookings
						.iter()
						.filter(|(booking, _)| booking.starts_with(&at))
						.map(|(booking, mark)| (booking.clone(), *mark));
					ahead.bookings.extend(same);
				}
				false => {
					let held = self.desk.class("list visits", class.id).await?;
					let visits =
						held.and_then(|class| class.visits).unwrap_or_default();
					for visit in visits {
						let booking = BookingRef::Class {
							class: class.id,
							visit: visit.id,
						};
						ahead.bookings.insert(
							booking.id()?.as_str().into(),
							HeldMark::new(day, &(&visit, &shared)),
						);
					}
				}
			}
			ahead.classes.insert(id, mark);
		}
		ahead.xok()
	}

	/// The bookings of `was` and `now` that differ, one gone being told as
	/// changed, since it may have moved past what is listed. One whose day has
	/// passed is told no more.
	fn changed(was: &Ahead, now: &Ahead, first: Date) -> Vec<SmolStr> {
		let new = now
			.bookings
			.iter()
			.filter(|(id, mark)| was.bookings.get(*id) != Some(mark))
			.map(|(id, _)| id.clone());
		let gone = was
			.bookings
			.iter()
			.filter(|(id, HeldMark(day, _))| {
				!now.bookings.contains_key(*id) && *day >= first.days()
			})
			.map(|(id, _)| id.clone());
		new.chain(gone).collect()
	}
}

impl Ahead {
	fn read(cursor: &ChangeCursor) -> Option<Self> {
		serde_json::from_str(cursor.as_str()).ok()
	}
	fn write(&self) -> Result<ChangeCursor> {
		ChangeCursor::new(serde_json::to_string(self)?).xok()
	}
}

impl ProductProvider for MindbodyFeed {
	fn id(&self) -> &'static str { self.desk.id() }
	fn describe(&self) -> String { self.desk.describe() }
}

impl ChangeFeedProvider for MindbodyFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Removals => Some(
				"one gone from the days listed may have been moved past them, \
				 so it is told as changed",
			),
			ChangeAbility::Lists => {
				Some("the days are listed that are near, and no others")
			}
			ChangeAbility::Acknowledges | ChangeAbility::Waits => {
				Some("a listing is only asked")
			}
		}
	}
	fn resource(&self) -> SmolStr { BOOKINGS.into() }
	fn scope(&self) -> Reply<SmolStr> {
		let site = self.desk.site.to_string();
		Box::pin(async move { SmolStr::from(site).xok() })
	}
	fn interval(&self) -> Duration { Duration::from_secs(30 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let this = Self {
			desk: self.desk.clone(),
		};
		Box::pin(async move {
			let began = Ahead {
				version: Timestamp::now().millis(),
				..default()
			};
			this.look(&began).await?.write()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = Self {
			desk: self.desk.clone(),
		};
		Box::pin(async move {
			let Some(was) = Ahead::read(&cursor) else {
				return ChangePoll::Expired.xok();
			};
			let mut now = this.look(&was).await?;
			let zone = this.desk.zone().await?;
			let first =
				ZonedTime::new(Timestamp::now(), zone).date()?.add_days(-1);
			let ids = Self::changed(&was, &now, first);
			if !ids.is_empty() {
				now.version += 1;
			}
			let changes = ids
				.into_iter()
				.map(|id| Change::changed(BOOKINGS, id, now.version))
				.collect();
			ChangePoll::last(changes, now.write()?).xok()
		})
	}
}
