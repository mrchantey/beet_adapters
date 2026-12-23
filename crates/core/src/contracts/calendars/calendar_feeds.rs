//! Calendars kept in step by `.ics` feeds, for a place whose API offers no more.
use crate::prelude::*;
use beet::prelude::*;

/// Another place's taken nights from its secret `.ics` url, a
/// [`CalendarProvider`] with one calendar, only read. Beet's own, no product.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
pub struct IcsFeed {
	/// The name of the secret holding the url.
	pub url: SmolStr,
	/// The least time between two fetches, an hour by default.
	#[reflect(default = "IcsFeed::hourly")]
	pub refresh: Duration,
}

impl IcsFeed {
	fn hourly() -> Duration { Duration::from_secs(60 * 60) }
}

/// Serves the busy time beneath it as `feeds/<secret>.ics`, to one subscriber.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
pub struct ServeBusyFeed {
	/// The place that reads it, whose own nights are left out.
	pub subscriber: SmolStr,
	/// The name of the secret in its path.
	pub secret: SmolStr,
	/// How long the subscriber's own export may lag.
	pub grace: Duration,
}

/// A night a subscriber was served, and when it fetched it, a row of the
/// package's tables, so a block coming back is known for an echo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ServedNight {
	pub subscriber: SmolStr,
	pub calendar: CalendarId,
	pub night: Date,
	/// Where the night was taken, ie another product's name.
	pub origin: SmolStr,
	pub fetched: Timestamp,
}
