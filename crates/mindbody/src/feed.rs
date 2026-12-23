//! What has changed among a [`MindbodyDesk`]'s bookings.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const BOOKINGS: &str = "bookings";

/// How many days of appointments are listed, from yesterday on.
const APPOINTMENTS: i64 = 60;
/// The same of classes, each a call the first time.
const CLASSES: i64 = 14;

impl MindbodyDesk {
	/// The changes of its bookings, Mindbody saying of no appointment when it
	/// changed.
	///
	/// Who is at a class is a call for each class, so it is asked only of one
	/// whose own numbers moved. Where one client leaves and another joins
	/// between two polls neither may have, and both are told as it next
	/// changes.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		SnapshotFeed {
			product: self.shared(),
			resource: BOOKINGS.into(),
			scope: FeedScope::Known(self.site.to_string().into()),
			interval: SnapshotFeed::<()>::INTERVAL,
			look: move |was| {
				let this = this.clone();
				Box::pin(async move { this.look(&was).await }) as Reply<_>
			},
		}
	}

	/// How everything ahead is, a class as it `was` being taken for the same.
	async fn look(&self, was: &Snapshot) -> Result<Snapshot> {
		let zone = self.zone().await?;
		let first = ZonedTime::new(Timestamp::now(), zone.clone())
			.date()?
			.add_days(-1);
		let mut ahead = Snapshot::new(first);
		// 1. appointments
		let request =
			Self::appointments_between(first, first.add_days(APPOINTMENTS));
		let appointments = self
			.all::<WireAppointment>("list appointments", request)
			.await?;
		for held in appointments.iter().filter(|held| !held.is_waiting()) {
			let day = WireTime::read(&held.start_date_time, &zone)?.date()?;
			let id = BookingRef::Appointment(held.id).id()?;
			ahead.hold(id.as_str(), day, held);
		}
		// 2. classes, and who is at each that moved
		let request = Self::classes_between(first, first.add_days(CLASSES));
		let classes = self.all::<WireClass>("list classes", request).await?;
		for class in classes {
			let day = WireTime::read(&class.start_date_time, &zone)?.date()?;
			// what is true of every place at it, and what tells of any
			let shared = (
				&class.start_date_time,
				&class.end_date_time,
				class.is_canceled,
				class.with()?,
			);
			let numbers = (
				&shared,
				&class.last_modified_date_time,
				class.total_booked,
				class.total_signed_in,
			);
			if ahead.hold_group(was, class.id.to_string(), day, &numbers) {
				continue;
			}
			let held = self.class("list visits", class.id).await?;
			for visit in held.and_then(|class| class.visits).unwrap_or_default()
			{
				let booking = BookingRef::Class {
					class: class.id,
					visit: visit.id,
				};
				ahead.hold(booking.id()?.as_str(), day, &(&visit, &shared));
			}
		}
		ahead.xok()
	}
}
