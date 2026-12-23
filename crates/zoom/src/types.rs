//! The wire types, each the fields the adapter reads of a schema of the
//! [calendar](https://developers.zoom.us/docs/api/calendar/) and
//! [meetings](https://developers.zoom.us/docs/api/meetings/) references.
use beet::prelude::*;

/// `GET /users/me`.
#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub id: SmolStr,
	pub email: Option<SmolStr>,
}

/// One page of calendars, events or the occurrences of one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePage<T> {
	#[serde(default = "Vec::new")]
	pub items: Vec<T>,
	#[serde(default)]
	next_page_token: Option<SmolStr>,
	/// On the last page of what may be read on from.
	#[serde(default)]
	pub next_sync_token: Option<SmolStr>,
	/// The calendar's own.
	#[serde(default)]
	pub time_zone: Option<SmolStr>,
}

impl<T> WirePage<T> {
	/// The page after this one, an empty token being none.
	pub fn next(&self) -> Option<SmolStr> {
		self.next_page_token
			.clone()
			.filter(|token| !token.is_empty())
	}
}

/// A calendar in a person's list.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireCalendar {
	pub id: SmolStr,
	pub summary: Option<SmolStr>,
	/// What this person calls it.
	pub summary_override: Option<SmolStr>,
	pub time_zone: Option<SmolStr>,
	pub access_role: SmolStr,
	/// Taken out of the list.
	#[serde(default)]
	pub deleted: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireEvent {
	pub id: SmolStr,
	pub status: Option<SmolStr>,
	/// Not in the reference, and read where it is told.
	pub recurring_event_id: Option<SmolStr>,
	pub summary: Option<String>,
	pub description: Option<String>,
	pub location: Option<String>,
	pub start: Option<WireMoment>,
	pub end: Option<WireMoment>,
	pub transparency: Option<SmolStr>,
	#[serde(default)]
	pub attendees: Vec<WireAttendee>,
	/// `RRULE`, `EXRULE`, `RDATE` and `EXDATE` lines.
	#[serde(default)]
	pub recurrence: Vec<String>,
	pub updated: Option<SmolStr>,
}

/// A day or an instant, one of which is said and never both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireMoment {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub date: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub date_time: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub time_zone: Option<SmolStr>,
}

/// Every field that may be written, so the others of an event are written back
/// as they were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAttendee {
	pub email: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub display_name: Option<SmolStr>,
	#[serde(default)]
	pub optional: bool,
	#[serde(default)]
	pub resource: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub response_status: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub additional_guests: Option<u32>,
}

/// `POST /calendars/freeBusy`.
#[derive(Deserialize)]
pub(crate) struct WireFreeBusy {
	#[serde(default)]
	pub calendars: Vec<WireBusyCalendar>,
	/// The addresses that were of many people.
	#[serde(default)]
	pub groups: Vec<WireBusyGroup>,
}

#[derive(Deserialize)]
pub(crate) struct WireBusyCalendar {
	pub id: SmolStr,
	#[serde(default)]
	pub busy: Vec<WirePeriod>,
	#[serde(default)]
	pub errors: Vec<WireBusyError>,
}

#[derive(Deserialize)]
pub(crate) struct WireBusyGroup {
	pub id: SmolStr,
	#[serde(default)]
	pub calendars: Vec<SmolStr>,
	pub errors: Option<WireBusyError>,
}

#[derive(Deserialize)]
pub(crate) struct WireBusyError {
	/// None in the errors of a group that has none.
	pub reason: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WirePeriod {
	pub start: SmolStr,
	pub end: SmolStr,
}

/// One page of meetings, or of what was recorded of them.
#[derive(Deserialize)]
pub(crate) struct WireMeetings {
	#[serde(default)]
	pub meetings: Vec<WireMeeting>,
	#[serde(default)]
	next_page_token: Option<SmolStr>,
}

impl WireMeetings {
	/// The page after this one, an empty token being none.
	pub fn next(&self) -> Option<SmolStr> {
		self.next_page_token
			.clone()
			.filter(|token| !token.is_empty())
	}
}

/// The link its host starts it by, which is as good as a password, is never
/// read.
#[derive(Deserialize)]
pub(crate) struct WireMeeting {
	/// Its number.
	pub id: u64,
	/// Unlike that of the same meeting held another time.
	pub uuid: Option<SmolStr>,
	#[serde(default)]
	pub topic: String,
	/// None of one that repeats at no fixed time.
	pub start_time: Option<SmolStr>,
	/// In minutes.
	#[serde(default)]
	pub duration: u32,
	pub join_url: Option<SmolStr>,
	/// Where what was recorded of it is seen.
	pub share_url: Option<SmolStr>,
}
