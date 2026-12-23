//! What has changed among an [`EmploymentHeroRoster`]'s shifts.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const SHIFTS: &str = "shifts";

/// How many days of shifts are listed, from yesterday on.
const DAYS: i64 = 35;

/// A poll is a call for each hundred shifts, of the hundred calls a minute
/// there are.
const INTERVAL: Duration = Duration::from_secs(5 * 60);

impl EmploymentHeroRoster {
	/// The changes of its shifts, Employment Hero saying of none when it
	/// changed, and having no webhook that tells of one.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		SnapshotFeed {
			product: self.shared(),
			resource: SHIFTS.into(),
			scope: FeedScope::Tenant(self.organization.clone()),
			interval: INTERVAL,
			look: move |_| {
				let this = this.clone();
				Box::pin(async move { this.look().await }) as Reply<_>
			},
		}
	}

	/// How every shift ahead is.
	async fn look(&self) -> Result<Snapshot> {
		let zone = self.zone().await?;
		let first = ZonedTime::new(Timestamp::now(), zone.clone())
			.date()?
			.add_days(-1);
		let midnight = |day: Date| {
			ZonedTime::start_of_day(day, zone.clone())
				.map(|midnight| midnight.at)
		};
		let range =
			TimeRange::new(midnight(first)?, midnight(first.add_days(DAYS))?)?;
		let mut ahead = Snapshot::new(first);
		for shift in self
			.all::<WireShift>(
				"list shifts",
				"rostered_shifts",
				&Self::overlapping(range),
			)
			.await?
		{
			// all that a `Shift` says
			let held = (
				&shift.start_time,
				&shift.end_time,
				&shift.status,
				&shift.notes,
				&shift.member_id,
				shift.area(),
			);
			let day = shift.start_time.get(..10).unwrap_or_default();
			ahead.hold(shift.id.clone(), Date::parse(day)?, &held);
		}
		ahead.xok()
	}
}
