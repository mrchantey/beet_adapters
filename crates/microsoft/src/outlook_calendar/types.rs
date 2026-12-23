//! What Graph writes of calendars, as its
//! [event](https://learn.microsoft.com/en-us/graph/api/resources/event),
//! [calendar](https://learn.microsoft.com/en-us/graph/api/resources/calendar)
//! and
//! [scheduleInformation](https://learn.microsoft.com/en-us/graph/api/resources/scheduleinformation)
//! have it. Only what `$select` names is answered.
use beet::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookEvent {
	pub id: SmolStr,
	#[serde(rename = "iCalUId")]
	pub ical_uid: Option<SmolStr>,
	pub change_key: Option<SmolStr>,
	/// Of an occurrence, the series it is of.
	pub series_master_id: Option<SmolStr>,
	pub transaction_id: Option<SmolStr>,
	pub subject: Option<String>,
	pub body: Option<OutlookBody>,
	pub location: Option<OutlookPlace>,
	pub start: Option<OutlookMoment>,
	pub end: Option<OutlookMoment>,
	/// The zone it was written in, whichever `start` is answered in.
	pub original_start_time_zone: Option<SmolStr>,
	pub original_end_time_zone: Option<SmolStr>,
	pub is_all_day: Option<bool>,
	pub is_cancelled: Option<bool>,
	/// Whether the calendar's owner called it.
	pub is_organizer: Option<bool>,
	/// `free`, `tentative`, `busy`, `oof` for out of office,
	/// `workingElsewhere` or `unknown`.
	pub show_as: Option<SmolStr>,
	pub is_online_meeting: Option<bool>,
	pub online_meeting: Option<OutlookOnlineMeeting>,
	pub online_meeting_url: Option<SmolStr>,
	/// Of a series, a
	/// [patternedRecurrence](https://learn.microsoft.com/en-us/graph/api/resources/patternedrecurrence).
	pub recurrence: Option<Json>,
	/// The owner's own answer.
	pub response_status: Option<OutlookResponse>,
	pub attendees: Option<Vec<OutlookAttendee>>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct OutlookBody {
	pub content: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookPlace {
	pub display_name: Option<String>,
}

/// A wall clock's reading and its zone, a
/// [dateTimeTimeZone](https://learn.microsoft.com/en-us/graph/api/resources/datetimetimezone).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookMoment {
	pub date_time: SmolStr,
	pub time_zone: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookOnlineMeeting {
	pub join_url: Option<SmolStr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct OutlookResponse {
	/// `none`, `organizer`, `tentativelyAccepted`, `accepted`, `declined` or
	/// `notResponded`.
	pub response: Option<SmolStr>,
	#[serde(flatten)]
	pub rest: Map<String, Json>,
}

/// Kept whole, since the list is written back whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookAttendee {
	pub email_address: OutlookPerson,
	/// `required`, `optional` or `resource`.
	#[serde(rename = "type")]
	pub role: Option<SmolStr>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status: Option<OutlookResponse>,
	#[serde(flatten)]
	pub rest: Map<String, Json>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct OutlookPerson {
	/// The address again where its writer gave none.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub name: Option<SmolStr>,
	pub address: Option<SmolStr>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookCalendarEntry {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
	pub can_edit: Option<bool>,
}

/// Whose calendar it is.
#[derive(Debug, Deserialize)]
pub(super) struct OutlookCalendarOwner {
	pub owner: Option<OutlookPerson>,
}

/// The
/// [mailboxSettings](https://learn.microsoft.com/en-us/graph/api/resources/mailboxsettings)
/// that tell when a day begins.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookSettings {
	pub time_zone: Option<SmolStr>,
}

/// When somebody is busy.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookSchedule {
	/// The address it was asked for by.
	pub schedule_id: Option<SmolStr>,
	#[serde(default)]
	pub schedule_items: Vec<OutlookScheduleItem>,
	pub error: Option<OutlookScheduleError>,
}

#[derive(Debug, Deserialize)]
pub(super) struct OutlookScheduleItem {
	/// As an event's `showAs`.
	pub status: Option<SmolStr>,
	pub start: Option<OutlookMoment>,
	pub end: Option<OutlookMoment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookScheduleError {
	pub response_code: Option<SmolStr>,
}
