//! What has changed among a [`MomenceClient`]'s bookings.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const BOOKINGS: &str = "bookings";

/// How many days of appointments are listed, from yesterday on.
const APPOINTMENTS: i64 = 60;
/// The same of classes, each a call the first time.
const CLASSES: i64 = 14;

impl MomenceClient {
	/// The changes of its bookings, Momence saying of none when it changed.
	///
	/// Who is at a class is a call for each class, so it is asked of one whose
	/// count of bookings moved, of one a webhook told of, and of every one from
	/// yesterday through tomorrow: one member leaving as another joins moves no
	/// count, and neither does checking in.
	pub(crate) fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		SnapshotFeed {
			product: self.shared(),
			resource: BOOKINGS.into(),
			scope: FeedScope::Known("studio".into()),
			interval: SnapshotFeed::<()>::INTERVAL,
			look: move |was| {
				let this = this.clone();
				Box::pin(async move {
					// one told of while this looks is looked at the next time,
					// and so is every one where this fails
					let told = core::mem::take(&mut *this.told());
					let ahead = this.look(&was, &told).await;
					if ahead.is_err() {
						this.told().extend(told);
					}
					ahead
				}) as Reply<_>
			},
		}
	}

	/// How everything ahead is, a class as it `was` being taken for the same but
	/// for one `told` of.
	async fn look(
		&self,
		was: &Snapshot,
		told: &HashSet<i64>,
	) -> Result<Snapshot> {
		let today = self.day(Timestamp::now())?;
		let first = today.add_days(-1);
		let mut ahead = Snapshot::new(first);
		// 1. appointments, and everybody each is for
		let request = self.appointments(first, first.add_days(APPOINTMENTS))?;
		let appointments = self
			.all::<WireReservation>("list appointments", request)
			.await?;
		for mut held in appointments {
			let day = self.day(held.starts_at)?;
			let attendees = core::mem::take(&mut held.appointment_attendees);
			for attendee in WireAttendee::standing(attendees) {
				let Some(member) = attendee.member_id else {
					continue;
				};
				let id = BookingRef::Appointment {
					member,
					reservation: held.id,
				}
				.id()?;
				ahead.hold(id.as_str(), day, &(&held, &attendee));
			}
		}
		// 2. classes, and who is at each that may have moved
		let request = self.sessions(first, first.add_days(CLASSES))?;
		let classes = self.all::<WireSession>("list classes", request).await?;
		for class in classes.iter().filter(|class| !class.is_series()) {
			let day = self.day(class.starts_at)?;
			// what is true of every place at it, and what tells of any
			let shared = (
				class.starts_at,
				class.ends_at,
				class.is_cancelled,
				class.teacher.as_ref().map(|teacher| teacher.id),
			);
			let is_near = day <= today.add_days(1);
			let nothing = Snapshot::default();
			let was = match is_near || told.contains(&class.id) {
				true => &nothing,
				false => was,
			};
			let numbers = (&shared, class.booking_count);
			if ahead.hold_group(was, class.id.to_string(), day, &numbers) {
				continue;
			}
			for place in self.places(class.id).await? {
				let id = BookingRef::Place {
					class: class.id,
					booking: place.id,
				}
				.id()?;
				ahead.hold(id.as_str(), day, &(&place, &shared));
			}
		}
		ahead.xok()
	}
}
