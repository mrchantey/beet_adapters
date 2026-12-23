//! Events, how they repeat, and when a calendar is busy.
use beet::prelude::*;

vendor_ids! {
	pub struct CalendarId;
	/// An event's, a series' or one occurrence's.
	pub struct CalendarEventId;
	/// The state of an event when read.
	pub struct EventRevision;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Calendar {
	pub id: CalendarId,
	pub name: SmolStr,
	pub zone: TimeZoneId,
	pub access: CalendarAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum CalendarAccess {
	/// Only when it is busy, and never with what.
	Busy,
	Read,
	Write,
	Unknown(SmolStr),
}

/// Whole days, the last included, or a span of time, so half of each cannot be
/// written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum EventSpan {
	Days(DateRange),
	Times(TimeSpan),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CalendarEvent {
	pub id: CalendarEventId,
	/// The series this is an occurrence of.
	pub series: Option<CalendarEventId>,
	/// The iCalendar `UID`, not a key.
	pub uid: Option<SmolStr>,
	pub title: String,
	pub description: String,
	pub location: String,
	pub span: EventSpan,
	pub status: EventStatus,
	/// Takes up its time.
	pub is_busy: bool,
	pub attendees: Vec<EventAttendee>,
	pub join_url: Option<Url>,
	/// On the series itself, never on an occurrence.
	pub repeats: Option<Repeats>,
	pub revision: Option<EventRevision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum EventStatus {
	Confirmed,
	Tentative,
	Canceled,
	Unknown(SmolStr),
}

/// `address` is an email.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct EventAttendee {
	pub address: SmolStr,
	pub name: Option<SmolStr>,
	pub role: AttendeeRole,
	pub response: AttendeeResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum AttendeeRole {
	Required,
	Optional,
	Resource,
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum AttendeeResponse {
	Waiting,
	Accepted,
	Tentative,
	Declined,
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Repeats {
	Rule(Recurrence),
	/// A rule [`Recurrence`] cannot hold, as the product wrote it.
	Other(SmolStr),
}

/// A repetition every product can store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Recurrence {
	pub frequency: Frequency,
	pub interval: u32,
	pub ends: RecurrenceEnd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Frequency {
	Daily,
	Weekly {
		days: Vec<Weekday>,
	},
	MonthlyOnDay {
		day: u8,
	},
	MonthlyOnWeekday {
		week: WeekOfMonth,
		day: Weekday,
	},
	YearlyOnDay {
		month: u8,
		day: u8,
	},
	YearlyOnWeekday {
		month: u8,
		week: WeekOfMonth,
		day: Weekday,
	},
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Weekday {
	Monday,
	Tuesday,
	Wednesday,
	Thursday,
	Friday,
	Saturday,
	Sunday,
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum WeekOfMonth {
	First,
	Second,
	Third,
	Fourth,
	Last,
}

/// `On` is the last day one may start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RecurrenceEnd {
	Never,
	On(Date),
	After { occurrences: u32 },
}

/// An event to put in a calendar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewEvent {
	pub title: String,
	#[serde(default)]
	pub description: String,
	#[serde(default)]
	pub location: String,
	pub span: EventSpan,
	/// Takes up its time, as it does unless said otherwise.
	#[serde(default = "NewEvent::takes_time")]
	pub is_busy: bool,
	#[serde(default)]
	pub attendees: Vec<EventAttendee>,
	#[serde(default)]
	pub repeats: Option<Recurrence>,
}

impl NewEvent {
	fn takes_time() -> bool { true }
}

/// Each `None` left as it is.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default)]
pub struct EventUpdate {
	pub title: Option<String>,
	pub description: Option<String>,
	pub location: Option<String>,
	pub span: Option<EventSpan>,
	pub is_busy: Option<bool>,
	pub invite: Vec<EventAttendee>,
	/// Addresses, the rest keeping their answers.
	pub uninvite: Vec<SmolStr>,
}

/// Whether the people involved are told. Never defaulted.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Notice {
	Send,
	Silent,
}

/// Merged and in order. `as_of` is now, or a feed's last good fetch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BusyTimes {
	pub times: Vec<TimeRange>,
	pub as_of: Timestamp,
}

/// `None` where the product may not look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AddressBusy {
	pub address: SmolStr,
	pub busy: Option<BusyTimes>,
}

impl BusyTimes {
	/// `times` put in order, those touching joined into one, empty ones
	/// dropped.
	pub fn merged(mut times: Vec<TimeRange>, as_of: Timestamp) -> Self {
		times.retain(|time| time.since < time.until);
		times.sort_by_key(|time| time.since);
		let mut merged = Vec::<TimeRange>::new();
		for time in times {
			match merged.last_mut() {
				Some(last) if time.since <= last.until => {
					last.until = last.until.max(time.until);
				}
				_ => merged.push(time),
			}
		}
		Self {
			times: merged,
			as_of,
		}
	}

	/// Whether nothing busy touches `during`.
	pub fn is_free(&self, during: &TimeRange) -> bool {
		self.times.iter().all(|time| {
			time.until <= during.since || time.since >= during.until
		})
	}
}

impl core::str::FromStr for Notice {
	type Err = BevyError;
	fn from_str(text: &str) -> Result<Self> {
		match text {
			"send" => Self::Send.xok(),
			"silent" => Self::Silent.xok(),
			_ => bevybail!(
				"`{text}` is no notice: `send` tells the people involved, \
				 `silent` does not"
			),
		}
	}
}

impl core::str::FromStr for AttendeeResponse {
	type Err = BevyError;
	/// An answer a person may give, so never `waiting` nor a vendor's own.
	fn from_str(text: &str) -> Result<Self> {
		match text {
			"accepted" => Self::Accepted.xok(),
			"tentative" => Self::Tentative.xok(),
			"declined" => Self::Declined.xok(),
			_ => bevybail!(
				"`{text}` is no answer: `accepted`, `tentative` or `declined`"
			),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn range(since: i64, until: i64) -> TimeRange {
		TimeRange {
			since: Timestamp::from_secs(since),
			until: Timestamp::from_secs(until),
		}
	}

	/// An end is excluded, so a time beginning as another ends is free.
	#[beet::test]
	fn busy_times_merge() {
		let busy = BusyTimes::merged(
			vec![range(50, 60), range(10, 20), range(20, 30), range(15, 18)],
			Timestamp::from_secs(0),
		);
		(&busy.times).xpect_eq(vec![range(10, 30), range(50, 60)]);
		busy.is_free(&range(30, 50)).xpect_true();
		busy.is_free(&range(29, 31)).xpect_false();
	}
}
