//! [`GoogleCalendarMock`], Google Calendar as its documentation has it, and the
//! suites run over it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One person's calendars in memory, the events all being of their own.
#[derive(Clone)]
struct GoogleCalendarMock(Arc<Mutex<CalendarState>>);

#[derive(Default)]
struct CalendarState {
	/// Each single event, series and exception to one, deleted ones among them
	/// (<https://developers.google.com/workspace/calendar/api/v3/reference/events>).
	events: Vec<StoredEvent>,
	/// How many writes there were.
	written: u64,
	/// The id, resource, address and token of each that is open.
	channels: Vec<[String; 4]>,
	/// The method of each write to an event, and whom it told.
	told: Vec<(HttpMethod, String)>,
}

#[derive(Clone)]
struct StoredEvent {
	json: Json,
	/// The write that left it so.
	written: u64,
}

/// A refusal as <https://developers.google.com/workspace/calendar/api/guides/errors>
/// has it: its status, domain, reason and message.
#[derive(Clone, Copy)]
struct CalendarRefusal(u16, &'static str, &'static str, &'static str);

impl CalendarRefusal {
	const NOT_FOUND: Self = Self(404, "global", "notFound", "Not Found");
	const INVALID: Self = Self(400, "global", "invalid", "Invalid Value");
	const DELETED: Self =
		Self(410, "global", "deleted", "Resource has been deleted");
	const CHANGED: Self =
		Self(412, "global", "conditionNotMet", "Precondition Failed");
	const DUPLICATE: Self = Self(
		409,
		"global",
		"duplicate",
		"The requested identifier already exists.",
	);
	const EMPTY_RANGE: Self = Self(
		400,
		"calendar",
		"timeRangeEmpty",
		"The specified time range is empty.",
	);
	const EXPIRED: Self = Self(
		410,
		"calendar",
		"fullSyncRequired",
		"Sync token is no longer valid, a full sync is required.",
	);
	/// Of no page.
	const CHANNEL_TAKEN: Self =
		Self(400, "global", "channelIdNotUnique", "Channel id not unique");

	fn body(&self) -> Json {
		let Self(status, domain, reason, message) = self;
		json!({"error": {
			"errors": [
				{"domain": domain, "reason": reason, "message": message},
			],
			"code": status,
			"message": message,
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

/// What a request comes to: a body, or the emptiness of a `204`.
type Answered = Result<Option<Json>, CalendarRefusal>;

impl GoogleCalendarMock {
	const ADDRESS: &'static str = "ann@example.com";
	const GARDEN: &'static str = "garden@group.calendar.google.com";
	const ZONE: &'static str = "Australia/Sydney";
	/// Whose busy times may be seen, whose may not, and a group of the first.
	const SEEN: &'static str = "robin@example.com";
	const UNSEEN: &'static str = "wren@example.com";
	const GROUP: &'static str = "gardeners@example.com";
	/// How long a series is told of, one with no end having no last.
	const LAST: &'static str = "2028-06-30";
	/// Items on a page, however many more are asked for: "may be less than this
	/// value, or none at all, even if there are more".
	const PAGE: usize = 3;

	fn zone() -> TimeZoneId { TimeZoneId::parse(Self::ZONE).unwrap() }

	fn new() -> Self {
		let mut state = CalendarState::default();
		let time = |local: &str| {
			let time = ZonedTime::from_local(local, Self::zone()).unwrap();
			json!({
				"dateTime": time.format_rfc3339().unwrap(),
				"timeZone": Self::ZONE,
			})
		};
		for (id, start, end, more) in [
			// 1. up to the instant asked from, so the whole first page is left out
			("late1", "2027-02-28T20:00", "2027-03-01T00:00", json!({})),
			("late2", "2027-02-28T21:00", "2027-03-01T00:00", json!({})),
			("late3", "2027-02-28T22:00", "2027-03-01T00:00", json!({})),
			// 2. within it
			("night", "2027-02-28T23:00", "2027-03-01T01:00", json!({})),
			("bell0", "2027-03-01T00:00", "2027-03-01T00:00", json!({})),
			(
				"class",
				"2027-02-22T10:00",
				"2027-02-22T11:00",
				json!({"recurrence": [
					"RRULE:FREQ=WEEKLY;WKST=SU;COUNT=4;BYDAY=MO,WE",
				]}),
			),
			// overlapping the first of the class, and touching its end
			("mulch", "2027-03-01T10:30", "2027-03-01T11:30", json!({})),
			(
				"idea0",
				"2027-03-03T14:00",
				"2027-03-03T15:00",
				json!({
					"transparency": "transparent",
					"conferenceData": {"entryPoints": [{
						"entryPointType": "video",
						"uri": "https://meet.example.com/idea",
					}]},
				}),
			),
			(
				"lunch",
				"2027-03-05T12:00",
				"2027-03-05T13:00",
				json!({"attendees": [
					{
						"email": Self::SEEN, "displayName": "Robin Reed",
						"responseStatus": "accepted", "comment": "Yes!",
					},
					{
						"email": Self::ADDRESS, "organizer": true,
						"responseStatus": "accepted",
					},
				]}),
			),
			// 3. the instant it is asked until
			("after", "2027-03-08T00:00", "2027-03-08T01:00", json!({})),
			// 4. somebody else's
			(
				"guest",
				"2027-03-20T18:00",
				"2027-03-20T20:00",
				json!({
					"organizer": {"email": Self::SEEN},
					"attendees": [
						{
							"email": Self::SEEN, "organizer": true,
							"responseStatus": "accepted",
						},
						{
							"email": Self::ADDRESS,
							"responseStatus": "needsAction",
						},
						{
							"email": Self::UNSEEN, "optional": true,
							"responseStatus": "declined",
						},
					],
				}),
			),
		] {
			let mut event = json!({
				"id": id, "summary": format!("The {id}"),
				"start": time(start), "end": time(end),
			});
			CalendarState::merge(&mut event, &more);
			state.insert(event).ok().unwrap();
		}
		state
			.insert(json!({
				"id": "stock", "summary": "Stocktake",
				"start": {"date": "2027-03-02"},
				"end": {"date": "2027-03-04"},
			}))
			.ok()
			.unwrap();
		// in a zone it does not say, "for single events this field is optional"
		state
			.insert(json!({
				"id": "plain", "summary": "Plain",
				"start": {"dateTime": "2027-03-04T09:00:00+11:00"},
				"end": {"dateTime": "2027-03-04T10:00:00+11:00"},
			}))
			.ok()
			.unwrap();
		state.told.clear();
		Self(Arc::new(Mutex::new(state)))
	}

	fn ids() -> CalendarMockIds {
		let id = |id: &str| CalendarEventId::parse(id).unwrap();
		let start = |day: &str| {
			let day = Date::parse(day).unwrap();
			ZonedTime::start_of_day(day, Self::zone()).unwrap().at
		};
		CalendarMockIds {
			calendar: CalendarId::parse(Self::ADDRESS).unwrap(),
			during: TimeRange::new(start("2027-03-01"), start("2027-03-08"))
				.unwrap(),
			events: [
				"night",
				"bell0",
				"class_20270228T230000Z",
				"mulch",
				"stock",
				"class_20270302T230000Z",
				"idea0",
				"plain",
				"lunch",
			]
			.map(id)
			.to_vec(),
			free: Date::parse("2027-08-02").unwrap(),
			address: Self::ADDRESS.into(),
			invited: id("guest"),
			attended: id("lunch"),
			seen: Self::SEEN.into(),
			unseen: Self::UNSEEN.into(),
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, CalendarState> {
		self.0.lock().unwrap()
	}

	fn reply(&self, parts: &RequestParts, body: &str) -> Answered {
		let mut state = self.state();
		let state = &mut *state;
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let json = || {
			serde_json::from_str::<Json>(body)
				.map_err(|_| CalendarRefusal::INVALID)
		};
		let ["calendar", "v3", path @ ..] = path.as_slice() else {
			return match path.as_slice() {
				["oauth2", "v2", "userinfo"] => {
					Ok(Some(json!({"id": "1100", "email": Self::ADDRESS})))
				}
				_ => Err(CalendarRefusal::NOT_FOUND),
			};
		};
		match (*parts.method(), path) {
			// v3/reference/calendarList/list
			(HttpMethod::Get, ["users", "me", "calendarList"]) => {
				let calendars = [
					json!({
						"id": Self::ADDRESS, "summary": Self::ADDRESS,
						"timeZone": Self::ZONE, "accessRole": "owner",
						"primary": true,
					}),
					json!({
						"id": Self::GARDEN, "summary": "Community garden",
						"summaryOverride": "Garden",
						"timeZone": "Europe/Paris", "accessRole": "reader",
					}),
					json!({
						"id": Self::SEEN, "summary": Self::SEEN,
						"timeZone": Self::ZONE,
						"accessRole": "freeBusyReader",
					}),
					json!({
						"id": Self::GROUP, "summary": "Gardeners",
						"accessRole": "gardener",
					}),
				];
				let (items, next) = Self::page(parts, &calendars)?;
				let mut page =
					json!({"kind": "calendar#calendarList", "items": items});
				if let Some(next) = next {
					page["nextPageToken"] = next.into();
				}
				Ok(Some(page))
			}
			// v3/reference/freebusy/query
			(HttpMethod::Post, ["freeBusy"]) => {
				state.free_busy(&json()?).map(Some)
			}
			// v3/reference/channels/stop
			(HttpMethod::Post, ["channels", "stop"]) => {
				let asked = json()?;
				let place = state
					.channels
					.iter()
					.position(|[id, resource, ..]| {
						asked["id"] == **id && asked["resourceId"] == **resource
					})
					.ok_or(CalendarRefusal::NOT_FOUND)?;
				state.channels.remove(place);
				Ok(None)
			}
			(method, ["calendars", calendar, "events", path @ ..]) => {
				let is_own = ["primary", Self::ADDRESS].contains(calendar);
				if !is_own && *calendar != Self::GARDEN {
					return Err(CalendarRefusal::NOT_FOUND);
				}
				match (method, path) {
					// v3/reference/events/watch
					(HttpMethod::Post, ["watch"]) => {
						state.watch(calendar, &json()?).map(Some)
					}
					(HttpMethod::Get, []) if !is_own => {
						Ok(Some(json!({"items": [], "timeZone": "UTC"})))
					}
					(HttpMethod::Get, []) => state.list(parts).map(Some),
					// v3/reference/events/get, which finds one deleted too
					(HttpMethod::Get, [id]) if is_own => state
						.get(id)
						.map(Some)
						.ok_or(CalendarRefusal::NOT_FOUND),
					(_, _) if !is_own => Err(CalendarRefusal(
						403,
						"calendar",
						"requiredAccessLevel",
						"You need to have writer access to this calendar.",
					)),
					// v3/reference/events/insert
					(HttpMethod::Post, []) => {
						state.tell(parts)?;
						state.insert(json()?).map(Some)
					}
					// v3/reference/events/patch
					(HttpMethod::Patch, [id]) => {
						state.tell(parts)?;
						state
							.patch(id, &json()?, Self::condition(parts))
							.map(Some)
					}
					// v3/reference/events/delete
					(HttpMethod::Delete, [id]) => {
						state.tell(parts)?;
						state.delete(id, Self::condition(parts))?;
						Ok(None)
					}
					_ => Err(CalendarRefusal::NOT_FOUND),
				}
			}
			_ => Err(CalendarRefusal::NOT_FOUND),
		}
	}

	fn condition(parts: &RequestParts) -> Option<&str> {
		parts.headers.first_raw("if-match")
	}

	/// A page of `items`, its token opaque to who asks.
	fn page(
		parts: &RequestParts,
		items: &[Json],
	) -> Result<(Vec<Json>, Option<String>), CalendarRefusal> {
		let start = match parts.get_param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|start| start.parse::<usize>().ok())
				.ok_or(CalendarRefusal::INVALID)?,
			None => 0,
		};
		let most = match parts.get_param("maxResults") {
			Some(most) => most
				.parse::<usize>()
				.map_err(|_| CalendarRefusal::INVALID)?,
			None => 250,
		};
		let end = (start + most.min(Self::PAGE)).min(items.len());
		let next = (end < items.len()).then(|| format!("page-{end}"));
		Ok((items[start.min(end)..end].to_vec(), next))
	}
}

impl CalendarState {
	/// The instant an `EventDateTime` is, a day being its first in the
	/// calendar's zone.
	fn instant(moment: &Json) -> Option<Timestamp> {
		match (moment["dateTime"].as_str(), moment["date"].as_str()) {
			(Some(time), None) => Timestamp::parse_rfc3339(time),
			(None, Some(day)) => ZonedTime::start_of_day(
				Date::parse(day).ok()?,
				GoogleCalendarMock::zone(),
			)
			.ok()?
			.at
			.xsome(),
			_ => None,
		}
	}

	/// `more` written over `json`, a null taking away and an array replacing:
	/// "array fields, if specified, overwrite the existing arrays".
	fn merge(json: &mut Json, more: &Json) {
		for (field, value) in more.as_object().unwrap() {
			let known = &mut json[field];
			match value {
				Json::Object(_) if known.is_object() => {
					Self::merge(known, value);
				}
				_ => *known = value.clone(),
			}
		}
		// neither null nor empty text is ever answered
		json.as_object_mut()
			.unwrap()
			.retain(|_, value| !value.is_null() && value.as_str() != Some(""));
	}

	/// Count whom a write tells, `sendUpdates` being one of three.
	fn tell(&mut self, parts: &RequestParts) -> Result<(), CalendarRefusal> {
		let told = parts.get_param("sendUpdates").unwrap_or("externalOnly");
		if !["all", "externalOnly", "none"].contains(&told) {
			return Err(CalendarRefusal::INVALID);
		}
		self.told.push((*parts.method(), told.to_string()));
		Ok(())
	}

	/// Keep `json` in place of what had its id, as Google fills it in.
	fn keep(&mut self, mut json: Json) -> Result<Json, CalendarRefusal> {
		// 1. a time that is one, both ends of a kind
		for end in ["start", "end"] {
			if !json[end].is_object() {
				return Err(CalendarRefusal::INVALID);
			}
			// without the nulls
			Self::merge(&mut json[end], &json!({}));
		}
		let start = Self::instant(&json["start"]);
		let end = Self::instant(&json["end"]);
		let (Some(start), Some(end)) = (start, end) else {
			return Err(CalendarRefusal::INVALID);
		};
		let is_days = |end: &str| json[end]["date"].is_string();
		if is_days("start") != is_days("end") {
			return Err(CalendarRefusal::INVALID);
		}
		// "for recurring events this field is required"
		if json["recurrence"].is_array()
			&& !is_days("start")
			&& ["start", "end"]
				.into_iter()
				.any(|end| !json[end]["timeZone"].is_string())
		{
			return Err(CalendarRefusal(
				400,
				"global",
				"required",
				"Missing time zone definition.",
			));
		}
		if end < start {
			return Err(CalendarRefusal::EMPTY_RANGE);
		}
		// 2. its people, one of them this person
		if let Some(attendees) =
			json.get_mut("attendees").and_then(Json::as_array_mut)
		{
			for attendee in attendees {
				let Some(email) = attendee["email"].as_str() else {
					return Err(CalendarRefusal::INVALID);
				};
				let is_self = email == GoogleCalendarMock::ADDRESS;
				if is_self {
					attendee["self"] = true.into();
				}
				if attendee["responseStatus"].is_null() {
					attendee["responseStatus"] = "needsAction".into();
				}
			}
		}
		// 3. at a new revision
		self.written += 1;
		let updated =
			Timestamp::from_millis(1_790_000_000_000 + self.written as i64);
		let id = json["id"].as_str().unwrap().to_string();
		json["etag"] = format!("\"{}\"", 3_580_000 + self.written * 2).into();
		json["updated"] = updated.format_iso8601().into();
		self.events.retain(|event| event.json["id"] != *id);
		self.events.push(StoredEvent {
			json: json.clone(),
			written: self.written,
		});
		Ok(json)
	}

	/// By an id of the caller's or Google's own.
	fn insert(&mut self, asked: Json) -> Result<Json, CalendarRefusal> {
		let id = match asked["id"].as_str() {
			Some(id) => id.to_string(),
			None => format!("made{}", self.written),
		};
		// "lowercase letters a-v and digits 0-9", "between 5 and 1024"
		let is_id = (5..=1024).contains(&id.len())
			&& id.chars().all(|char| matches!(char, 'a'..='v' | '0'..='9'));
		if !is_id {
			return Err(CalendarRefusal::INVALID);
		}
		if self.get(&id).is_some() {
			return Err(CalendarRefusal::DUPLICATE);
		}
		let own = json!({"email": GoogleCalendarMock::ADDRESS, "self": true});
		let mut event = json!({
			"kind": "calendar#event",
			"status": "confirmed",
			"iCalUID": format!("{id}@google.com"),
			"creator": own,
			"organizer": own,
		});
		Self::merge(&mut event, &asked);
		event["id"] = id.into();
		self.keep(event)
	}

	/// An occurrence that changes becomes an exception to its series.
	fn patch(
		&mut self,
		id: &str,
		body: &Json,
		condition: Option<&str>,
	) -> Result<Json, CalendarRefusal> {
		let mut event = self.get(id).ok_or(CalendarRefusal::NOT_FOUND)?;
		if condition.is_some_and(|etag| event["etag"] != etag) {
			return Err(CalendarRefusal::CHANGED);
		}
		let mut body = body.clone();
		// "this can be used to only update the participant's response"
		if body["attendeesOmitted"] == true {
			let mut attendees = event["attendees"].clone();
			let own = body["attendees"][0].clone();
			let place = attendees
				.as_array_mut()
				.into_iter()
				.flatten()
				.find(|known| known["email"] == own["email"])
				.ok_or(CalendarRefusal::INVALID)?;
			Self::merge(place, &own);
			body = json!({ "attendees": attendees });
		}
		body.as_object_mut().unwrap().remove("attendeesOmitted");
		Self::merge(&mut event, &body);
		self.keep(event)
	}

	/// "Resource has been deleted" where it was.
	fn delete(
		&mut self,
		id: &str,
		condition: Option<&str>,
	) -> Result<(), CalendarRefusal> {
		let mut event = self.get(id).ok_or(CalendarRefusal::NOT_FOUND)?;
		if event["status"] == "cancelled" {
			return Err(CalendarRefusal::DELETED);
		}
		if condition.is_some_and(|etag| event["etag"] != etag) {
			return Err(CalendarRefusal::CHANGED);
		}
		event["status"] = "cancelled".into();
		self.keep(event).map(drop)
	}

	/// One stored, else an occurrence of one.
	fn get(&self, id: &str) -> Option<Json> {
		let stored = self.events.iter().find(|event| event.json["id"] == id);
		if let Some(stored) = stored {
			return stored.json.clone().xsome();
		}
		let (series, _) = id.split_once('_')?;
		let series = self
			.events
			.iter()
			.find(|event| event.json["id"] == series)?;
		Self::occurrences(&series.json)
			.into_iter()
			.find(|event| event["id"] == id)
	}

	/// Each occurrence of a series, as if none were an exception
	/// (<https://developers.google.com/workspace/calendar/api/guides/recurringevents>).
	fn occurrences(series: &Json) -> Vec<Json> {
		let Some(rule) = series["recurrence"][0].as_str() else {
			return Vec::new();
		};
		let is_days = series["start"]["date"].is_string();
		// 1. its first, and the days it is on
		let time = |end: &str| {
			let zone = series[end]["timeZone"].as_str().unwrap_or("UTC");
			ZonedTime::new(
				Self::instant(&series[end]).unwrap(),
				TimeZoneId::parse(zone).unwrap(),
			)
		};
		let day = |end: &str| match series[end]["date"].as_str() {
			Some(day) => Date::parse(day).unwrap(),
			None => time(end).date().unwrap(),
		};
		let first = day("start");
		let span = match is_days {
			true => EventSpan::Days(DateRange::days(first, first).unwrap()),
			false => EventSpan::Times(
				TimeSpan::new(time("start"), time("end")).unwrap(),
			),
		};
		let rule = rule.strip_prefix("RRULE:").unwrap();
		let rule = Recurrence::parse_rrule(rule, &span).unwrap();
		let last = Date::parse(GoogleCalendarMock::LAST).unwrap();
		// 2. each by the clock of its zone
		MockSeries::days(&rule, first, last)
			.into_iter()
			.map(|on| {
				let moment = |end: &str| {
					let on = on.add_days(first.days_until(day(end)));
					if is_days {
						return json!({"date": on.to_string()});
					}
					let time = time(end);
					let local = time.format_local().unwrap();
					let (_, clock) = local.split_once('T').unwrap();
					let zone = time.zone.clone();
					let time =
						ZonedTime::from_local(&format!("{on}T{clock}"), zone)
							.unwrap();
					json!({
						"dateTime": time.format_rfc3339().unwrap(),
						"timeZone": time.zone.to_string(),
					})
				};
				let start = moment("start");
				let mark = match is_days {
					true => on.to_string(),
					false => {
						Self::instant(&start).unwrap().format_iso8601_secs()
					}
				};
				let id = series["id"].as_str().unwrap();
				let mark = mark.replace(['-', ':'], "");
				let mut event = series.clone();
				Self::merge(
					&mut event,
					&json!({
						"id": format!("{id}_{mark}"),
						"recurrence": null,
						"recurringEventId": id,
						"originalStartTime": start,
						"start": start,
						"end": moment("end"),
					}),
				);
				event
			})
			.collect()
	}

	/// Every event there is, each occurrence apart.
	fn single(&self) -> Vec<Json> {
		let is_there = |event: &Json| event["status"] != "cancelled";
		let is_stored = |event: &Json| {
			self.events.iter().any(|one| one.json["id"] == event["id"])
		};
		let mut events = Vec::new();
		for StoredEvent { json, .. } in &self.events {
			// an exception goes with its series
			let is_orphan =
				json["recurringEventId"].as_str().is_some_and(|series| {
					self.get(series).is_none_or(|one| !is_there(&one))
				});
			if !is_there(json) || is_orphan {
				continue;
			}
			match json["recurrence"].is_array() {
				true => events.extend(
					Self::occurrences(json)
						.into_iter()
						.filter(|event| !is_stored(event)),
				),
				false => events.push(json.clone()),
			}
		}
		events
	}

	/// v3/reference/events/list
	fn list(&self, parts: &RequestParts) -> Result<Json, CalendarRefusal> {
		let param = |name: &str| parts.get_param(name);
		let is_single = param("singleEvents") == Some("true");
		// "milliseconds may be provided but are ignored"
		let bound = |name: &str| match param(name) {
			Some(time) => Timestamp::parse_rfc3339(time)
				.map(|time| time.millis().div_euclid(1_000) * 1_000)
				.map(Some)
				.ok_or(CalendarRefusal::INVALID),
			None => Ok(None),
		};
		let (since, until) = (bound("timeMin")?, bound("timeMax")?);
		if since
			.zip(until)
			.is_some_and(|(since, until)| since >= until)
		{
			return Err(CalendarRefusal::EMPTY_RANGE);
		}
		// 1. what is asked for
		let mut events = match param("syncToken") {
			Some(token) => {
				// v3/reference/events/list, `syncToken`
				let clashes = [
					"iCalUID",
					"orderBy",
					"privateExtendedProperty",
					"q",
					"sharedExtendedProperty",
					"timeMin",
					"timeMax",
					"updatedMin",
				]
				.iter()
				.any(|name| param(name).is_some());
				if clashes || param("showDeleted") == Some("false") {
					return Err(CalendarRefusal::INVALID);
				}
				let after = token
					.strip_prefix("sync-")
					.and_then(|token| token.parse::<u64>().ok())
					.ok_or(CalendarRefusal::EXPIRED)?;
				self.events
					.iter()
					.filter(|event| event.written > after)
					.map(|event| event.json.clone())
					.collect::<Vec<_>>()
			}
			None if is_single => self.single(),
			// "cancelled instances of recurring events (but not the underlying
			// recurring event) will still be included"
			None => self
				.events
				.iter()
				.map(|event| event.json.clone())
				.filter(|event| {
					event["status"] != "cancelled"
						|| event["recurringEventId"].is_string()
				})
				.collect(),
		};
		// 2. within a time, both bounds excluded
		events.retain(|event| {
			let millis =
				|end: &str| Self::instant(&event[end]).unwrap().millis();
			since.is_none_or(|since| millis("end") > since)
				&& until.is_none_or(|until| millis("start") < until)
		});
		match param("orderBy") {
			Some("startTime") if is_single => {
				events.sort_by_key(|event| Self::instant(&event["start"]));
			}
			None => {}
			Some(_) => return Err(CalendarRefusal::INVALID),
		}
		// 3. a page of it, one deleted being little but its id
		for event in &mut events {
			if event["status"] == "cancelled" {
				event.as_object_mut().unwrap().retain(|field, _| {
					["id", "status", "etag", "updated"]
						.contains(&field.as_str())
				});
			}
		}
		let (items, next) = GoogleCalendarMock::page(parts, &events)?;
		let mut page = json!({
			"kind": "calendar#events",
			"timeZone": GoogleCalendarMock::ZONE,
			"items": items,
		});
		match next {
			Some(next) => page["nextPageToken"] = next.into(),
			None => {
				page["nextSyncToken"] = format!("sync-{}", self.written).into();
			}
		}
		// 4. the fields wanted of it
		if let Some(fields) = param("fields") {
			let (fields, of_items) = match fields.split_once("items(") {
				Some((fields, items)) => {
					(fields, items.strip_suffix(')').unwrap())
				}
				None => (fields, ""),
			};
			let fields = fields.split(',').collect::<Vec<_>>();
			let of_items = of_items.split(',').collect::<Vec<_>>();
			for item in page["items"].as_array_mut().unwrap() {
				item.as_object_mut()
					.unwrap()
					.retain(|field, _| of_items.contains(&field.as_str()));
			}
			page.as_object_mut().unwrap().retain(|field, _| {
				fields.contains(&field.as_str())
					|| (field == "items" && of_items != [""])
			});
		}
		Ok(page)
	}

	fn free_busy(&self, asked: &Json) -> Result<Json, CalendarRefusal> {
		let bound = |name: &str| {
			asked[name].as_str().and_then(Timestamp::parse_rfc3339)
		};
		let (Some(since), Some(until)) = (bound("timeMin"), bound("timeMax"))
		else {
			return Err(CalendarRefusal::INVALID);
		};
		if until <= since {
			return Err(CalendarRefusal::EMPTY_RANGE);
		}
		let items =
			asked["items"].as_array().ok_or(CalendarRefusal::INVALID)?;
		if items.len() > 50 {
			return Err(CalendarRefusal(
				400,
				"calendar",
				"tooManyCalendarsRequested",
				"The number of calendars requested is too large.",
			));
		}
		// 1. a group's people, each a calendar of the answer
		let mut groups = json!({});
		let mut ids = Vec::new();
		for item in items {
			let id = item["id"].as_str().ok_or(CalendarRefusal::INVALID)?;
			// an address is the same in any case
			let id = id.to_lowercase();
			match id.as_str() {
				GoogleCalendarMock::GROUP => {
					let people =
						[GoogleCalendarMock::SEEN, GoogleCalendarMock::ADDRESS];
					groups[&id] = json!({ "calendars": people });
					ids.extend(people.map(ToString::to_string));
				}
				_ => ids.push(id),
			}
		}
		// 2. when each is busy, within what was asked
		let within = |times: Vec<(Timestamp, Timestamp)>| {
			let times = times
				.into_iter()
				.map(|(start, end)| TimeRange {
					since: start.max(since),
					until: end.min(until),
				})
				.collect();
			let busy = BusyTimes::merged(times, since).times;
			busy.iter()
				.map(|time| {
					json!({
						"start": time.since.format_iso8601_secs(),
						"end": time.until.format_iso8601_secs(),
					})
				})
				.collect::<Vec<_>>()
		};
		let mut calendars = json!({});
		for id in ids {
			let times = match id.as_str() {
				"primary" | GoogleCalendarMock::ADDRESS => self
					.single()
					.iter()
					.filter(|event| event["transparency"] != "transparent")
					.map(|event| {
						let instant =
							|end: &str| Self::instant(&event[end]).unwrap();
						(instant("start"), instant("end"))
					})
					.collect(),
				GoogleCalendarMock::SEEN => {
					let instant =
						|text| Timestamp::parse_rfc3339(text).unwrap();
					vec![(
						instant("2027-03-01T04:00:00Z"),
						instant("2027-03-01T05:00:00Z"),
					)]
				}
				GoogleCalendarMock::GARDEN => Vec::new(),
				_ => {
					calendars[&id] = json!({"errors": [
						{"domain": "global", "reason": "notFound"},
					], "busy": []});
					continue;
				}
			};
			calendars[&id] = json!({ "busy": within(times) });
		}
		Ok(json!({
			"kind": "calendar#freeBusy",
			"timeMin": asked["timeMin"],
			"timeMax": asked["timeMax"],
			"groups": groups,
			"calendars": calendars,
		}))
	}

	/// <https://developers.google.com/workspace/calendar/api/guides/push>
	fn watch(
		&mut self,
		calendar: &str,
		asked: &Json,
	) -> Result<Json, CalendarRefusal> {
		let text = |field: &str| asked[field].as_str().map(ToString::to_string);
		let id = text("id")
			.filter(|id| !id.is_empty() && id.len() <= 64)
			.ok_or(CalendarRefusal::INVALID)?;
		let address = text("address")
			.filter(|address| address.starts_with("https://"))
			.ok_or(CalendarRefusal::INVALID)?;
		let token = text("token").unwrap_or_default();
		if asked["type"] != "web_hook" || token.len() > 256 {
			return Err(CalendarRefusal::INVALID);
		}
		if self.channels.iter().any(|[known, ..]| *known == id) {
			return Err(CalendarRefusal::CHANNEL_TAKEN);
		}
		let resource = format!("resource-of-{calendar}");
		self.channels.push([
			id.clone(),
			resource.clone(),
			address,
			token.clone(),
		]);
		Ok(json!({
			"kind": "api#channel",
			"id": id,
			"resourceId": resource,
			"token": token,
			"expiration": asked["expiration"],
		}))
	}
}

impl VendorMock for GoogleCalendarMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let body = core::str::from_utf8(&body)?;
			match this.reply(&parts, body) {
				Ok(Some(reply)) => Response::with_json(&reply),
				Ok(None) => Response::from_status(StatusCode::NO_CONTENT).xok(),
				Err(refusal) => refusal.respond(&refusal.body()).xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/calendar/api/guides/errors>,
	/// which names no time to wait. A refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it, the reason beside it assumed.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_free_busy = request
			.parts()
			.url()
			.path()
			.last()
			.is_some_and(|last| last == "freeBusy");
		let refused = match refusal {
			MockRefusal::LapsedToken => CalendarRefusal(
				401,
				"global",
				"authError",
				"Invalid Credentials",
			),
			MockRefusal::RefusedScope => CalendarRefusal(
				403,
				"global",
				"insufficientPermissions",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => CalendarRefusal(
				403,
				"calendar",
				"forbiddenForNonOrganizer",
				"Shared properties can only be changed by the organizer of \
				 the event.",
			),
			MockRefusal::Throttled { .. } => CalendarRefusal(
				403,
				"usageLimits",
				"userRateLimitExceeded",
				"User Rate Limit Exceeded",
			),
			MockRefusal::QuotaSpent => CalendarRefusal(
				403,
				"usageLimits",
				"quotaExceeded",
				"Calendar usage limits exceeded.",
			),
			// a calendar that is not there is said beside those that are
			MockRefusal::NotFound if is_free_busy => {
				return Response::with_json(&json!({"calendars": {
					GoogleCalendarMock::ADDRESS: {"errors": [
						{"domain": "global", "reason": "notFound"},
					]},
				}}))
				.unwrap()
				.xsome();
			}
			MockRefusal::NotFound => CalendarRefusal::NOT_FOUND,
			MockRefusal::CursorExpired
				if request.get_param("syncToken").is_some() =>
			{
				CalendarRefusal::EXPIRED
			}
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				CalendarRefusal(500, "global", "backendError", "Backend Error")
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		refused.respond(&body).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let last = state.events.last().unwrap().json["id"].clone();
		let last = last.as_str().unwrap();
		match event {
			MockEvent::Arrives { .. } => state
				.insert(json!({
					"summary": "Another",
					"start": {"date": "2027-04-01"},
					"end": {"date": "2027-04-02"},
				}))
				.map(drop),
			MockEvent::Changes { .. } => state
				.patch(last, &json!({"summary": "Renamed"}), None)
				.map(drop),
			MockEvent::Vanishes { .. } => state.delete(last, None),
		}
		.ok()
		.unwrap();
	}
}

/// Run `test` with the calendars, their account and their tag declaring `tag`
/// too.
async fn with_scene<Fut>(
	mock: &GoogleCalendarMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleCalendar account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	with_scene(&GoogleCalendarMock::new(), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = GoogleCalendarMock::ids();
		Calendars::run(calendars, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let watch = r#"watch=["calendar-events"]"#;
	with_scene(&GoogleCalendarMock::new(), watch, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A change to one occurrence is told as that, and one gone as gone.
#[beet::test]
async fn tells_what_changes() {
	let watch = r#"watch=["calendar-events"]"#;
	with_scene(&GoogleCalendarMock::new(), watch, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		feed.pass().await?.landed.xpect_eq(0);
		let calendars = scene.handle::<Calendars>().await?;
		let primary = CalendarId::parse("primary")?;
		let id = CalendarEventId::parse("class_20270302T230000Z")?;
		calendars
			.remove(primary.clone(), id, None, Notice::Silent)
			.await?;
		feed.pass().await?.landed.xpect_eq(1);
		for event in [
			MockEvent::Arrives {
				resource: feed.resource(),
			},
			MockEvent::Changes {
				resource: feed.resource(),
			},
		] {
			scene.mock.happen(event);
		}
		// what came and changed between two polls is one change
		feed.pass().await?.landed.xpect_eq(2);
		scene.mock.happen(MockEvent::Vanishes {
			resource: feed.resource(),
		});
		feed.pass().await?.landed.xpect_eq(3);
		OK
	})
	.await;
}

/// Its channels are opened, renewed, and ended with nothing kept of them.
#[beet::test]
async fn its_hook_conforms() {
	let mock = GoogleCalendarMock::new();
	let open = mock.clone();
	let tag = r#"watch=["calendar-events"]
		calendars=["primary", "garden@group.calendar.google.com"]"#;
	with_scene(&mock, tag, |scene| async move {
		let hook = scene.hook().await?;
		let base = || Url::parse("https://example.com/");
		// 1. one for each calendar, and again on renewing
		let registration = hook.register(base()?).await?;
		let lasts =
			registration.lapses.unwrap().millis() - Timestamp::now().millis();
		(lasts > 6 * 24 * 60 * 60 * 1_000).xpect_true();
		open.state().channels.len().xpect_eq(2);
		hook.register(base()?).await?;
		let channels = open.state().channels.clone();
		channels.len().xpect_eq(4);
		// 2. what they deliver
		let [id, resource, address, token] = &channels[0];
		let deliver = |state: &str| {
			Request::post(address.as_str())
				.with_header_raw("x-goog-channel-id", id)
				.with_header_raw("x-goog-channel-token", token)
				.with_header_raw("x-goog-resource-id", resource)
				.with_header_raw("x-goog-resource-state", state)
				.with_header_raw("x-goog-message-number", "10")
		};
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: deliver("exists"),
				old: None,
			})
			.await?;
		let read = async |state: &str| {
			let (parts, body) = deliver(state).into_parts();
			hook.hook.read(parts, body.into_bytes().await?).await
		};
		matches!(read("exists").await?, HookDelivery::Wake).xpect_true();
		matches!(
			read("sync").await?,
			HookDelivery::Changes(changes) if changes.is_empty()
		)
		.xpect_true();
		// 3. ended, but not those of another address
		hook.hook
			.register(
				Url::parse("https://other.example.com/hook")?,
				hook.minted.clone(),
			)
			.await?;
		hook.unregister().await?.xpect_true();
		open.state()
			.channels
			.iter()
			.all(|[_, _, address, _]| address.contains("other"))
			.xpect_true();
		open.state().channels.len().xpect_eq(2);
		OK
	})
	.await;
}

/// Each notice is said to Google, and never left to its own default.
#[beet::test]
async fn tells_whom_it_is_asked_to() {
	let mock = GoogleCalendarMock::new();
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = GoogleCalendarMock::ids();
		let calendar = || ids.calendar.clone();
		for (notice, word) in [(Notice::Send, "all"), (Notice::Silent, "none")]
		{
			let day = ids.free;
			let created = calendars
				.create(
					calendar(),
					NewEvent {
						title: "Weeding".into(),
						description: String::new(),
						location: String::new(),
						span: EventSpan::Days(DateRange::days(day, day)?),
						is_busy: true,
						attendees: Vec::new(),
						repeats: None,
					},
					notice,
					CallToken::mint(),
				)
				.await?;
			let update = EventUpdate {
				title: Some("Digging".into()),
				..default()
			};
			calendars
				.update(calendar(), created.id.clone(), update, None, notice)
				.await?;
			calendars
				.remove(calendar(), created.id, None, notice)
				.await?;
			calendars
				.respond(
					calendar(),
					ids.invited.clone(),
					AttendeeResponse::Accepted,
					notice,
				)
				.await?;
			let told = core::mem::take(&mut seen.state().told);
			told.iter()
				.map(|(_, told)| told.as_str())
				.collect::<Vec<_>>()
				.xpect_eq(vec![word; 4]);
		}
		OK
	})
	.await;
}

/// A calendar goes by the person's own name for it, a group is busy when any
/// of it is, and more addresses than Google takes are asked for in turn.
#[beet::test]
async fn reads_what_only_google_has() {
	with_scene(&GoogleCalendarMock::new(), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let list = calendars.list().await?;
		list.iter()
			.map(|calendar| format!("{} {:?}", calendar.name, calendar.access))
			.collect::<Vec<_>>()
			.join(", ")
			.as_str()
			.xpect_eq(
				"ann@example.com Write, Garden Read, robin@example.com Busy, \
				 Gardeners Unknown(\"gardener\")",
			);
		list[3].zone.xpect_eq(TimeZoneId::utc());
		let ids = GoogleCalendarMock::ids();
		let mut addresses = vec![SmolStr::new(GoogleCalendarMock::UNSEEN); 50];
		addresses.push(GoogleCalendarMock::GROUP.into());
		addresses.push("Robin@Example.com".into());
		let busy = calendars.busy_of(addresses, ids.during).await?;
		busy.len().xpect_eq(52);
		busy[0].busy.clone().xpect_none();
		// ann's and robin's together
		let of_all = busy[50].busy.clone().unwrap().times.len();
		let of_ann = calendars.busy(ids.calendar, ids.during).await?;
		of_all.xpect_eq(of_ann.times.len() + 1);
		OK
	})
	.await;
}
