//! The wire types, each the fields the adapter reads of a schema of the
//! [discovery document](https://www.googleapis.com/discovery/v1/apis/calendar/v3/rest).
use beet::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;

/// One page of `CalendarList` or `Events`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GooglePage<T> {
	#[serde(default = "Vec::new")]
	pub items: Vec<T>,
	pub next_page_token: Option<SmolStr>,
	/// On the last page of what may be read on from.
	pub next_sync_token: Option<SmolStr>,
	/// The calendar's own.
	pub time_zone: Option<SmolStr>,
}

/// `CalendarListEntry`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleCalendarEntry {
	pub id: SmolStr,
	pub summary: Option<SmolStr>,
	/// What this person calls it.
	pub summary_override: Option<SmolStr>,
	pub time_zone: Option<SmolStr>,
	pub access_role: SmolStr,
}

/// `Event`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleEvent {
	pub id: SmolStr,
	pub etag: Option<SmolStr>,
	pub status: Option<SmolStr>,
	pub recurring_event_id: Option<SmolStr>,
	#[serde(rename = "iCalUID")]
	pub ical_uid: Option<SmolStr>,
	pub summary: Option<String>,
	pub description: Option<String>,
	pub location: Option<String>,
	pub start: Option<GoogleMoment>,
	pub end: Option<GoogleMoment>,
	pub transparency: Option<SmolStr>,
	#[serde(default)]
	pub attendees: Vec<GoogleAttendee>,
	/// `RRULE`, `EXRULE`, `RDATE` and `EXDATE` lines.
	#[serde(default)]
	pub recurrence: Vec<String>,
	pub hangout_link: Option<SmolStr>,
	pub conference_data: Option<GoogleConference>,
}

/// `EventDateTime`, a day or an instant.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleMoment {
	pub date: Option<SmolStr>,
	pub date_time: Option<SmolStr>,
	pub time_zone: Option<SmolStr>,
}

/// `EventAttendee`, written back whole where the others of an event change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleAttendee {
	/// None for one who is known by a profile alone.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub email: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub display_name: Option<SmolStr>,
	#[serde(default, skip_serializing_if = "core::ops::Not::not")]
	pub optional: bool,
	#[serde(default, skip_serializing_if = "core::ops::Not::not")]
	pub resource: bool,
	/// The person whose copy of the event this is.
	#[serde(
		default,
		rename = "self",
		skip_serializing_if = "core::ops::Not::not"
	)]
	pub is_self: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub response_status: Option<SmolStr>,
	/// The rest, ie a comment.
	#[serde(flatten)]
	pub rest: Map<String, Json>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleConference {
	#[serde(default)]
	pub entry_points: Vec<GoogleEntryPoint>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GoogleEntryPoint {
	pub entry_point_type: Option<SmolStr>,
	pub uri: Option<SmolStr>,
}

/// `FreeBusyResponse`.
#[derive(Deserialize)]
pub(super) struct GoogleFreeBusy {
	#[serde(default)]
	pub calendars: HashMap<SmolStr, GoogleBusyCalendar>,
	/// The addresses that were of many people.
	#[serde(default)]
	pub groups: HashMap<SmolStr, GoogleBusyGroup>,
}

#[derive(Default, Deserialize)]
pub(super) struct GoogleBusyCalendar {
	#[serde(default)]
	pub busy: Vec<GooglePeriod>,
	#[serde(default)]
	pub errors: Vec<GoogleBusyError>,
}

#[derive(Default, Deserialize)]
pub(super) struct GoogleBusyGroup {
	#[serde(default)]
	pub calendars: Vec<SmolStr>,
	#[serde(default)]
	pub errors: Vec<GoogleBusyError>,
}

#[derive(Deserialize)]
pub(super) struct GoogleBusyError {
	pub reason: SmolStr,
}

/// `TimePeriod`.
#[derive(Deserialize)]
pub(super) struct GooglePeriod {
	pub start: SmolStr,
	pub end: SmolStr,
}
