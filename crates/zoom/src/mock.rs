//! [`ZoomMock`], Zoom as its documentation has it, and the suites run over it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One user's calendars and meetings in memory, by the
/// [calendar](https://developers.zoom.us/docs/api/calendar/) and
/// [meetings](https://developers.zoom.us/docs/api/meetings/) references.
///
/// What the reference leaves unsaid is assumed as follows: a series is listed
/// for a time that any of its occurrences touches, though its own start and end
/// are its first's; the refusal of a deleted event is a `404`, and of a sync
/// token that is none a `400`.
#[derive(Clone)]
struct ZoomMock(Arc<Mutex<ZoomState>>);

#[derive(Default)]
struct ZoomState {
	/// Each single event, series and exception to one, deleted ones among them.
	events: Vec<StoredEvent>,
	/// How many writes there were.
	written: u64,
	/// The method of each write to an event, and whom it told.
	told: Vec<(HttpMethod, String)>,
	/// As the list of meetings has them.
	meetings: Vec<Json>,
	/// As the list of recordings has them.
	recordings: Vec<Json>,
}

#[derive(Clone)]
struct StoredEvent {
	json: Json,
	/// What it is an exception to, which no reply says.
	series: Option<String>,
	/// The write that left it so.
	written: u64,
}

/// A refusal as [errors](https://developers.zoom.us/docs/api/errors/) has it:
/// its status, code and message.
#[derive(Clone, Copy)]
struct ZoomRefusal(u16, u16, &'static str);

impl ZoomRefusal {
	/// The calendar reference names a status and no code.
	const NOT_FOUND: Self = Self(404, 404, "Not Found");
	const INVALID: Self = Self(400, 300, "Validation Failed.");
	const FORBIDDEN: Self = Self(403, 403, "Forbidden");

	fn respond(&self) -> Response {
		let Self(status, code, message) = self;
		Response::with_json(&json!({"code": code, "message": message}))
			.unwrap()
			.with_status(StatusCode::new(*status))
	}
}

/// What a request comes to: a body, or the emptiness of a `204`.
type Answered = Result<Option<Json>, ZoomRefusal>;

impl ZoomMock {
	const ADDRESS: &'static str = "ann@example.com";
	const GARDEN: &'static str = "garden@group.example.com";
	const ZONE: &'static str = "Australia/Sydney";
	/// Whose busy times may be seen, whose may not, and a group of the first.
	const SEEN: &'static str = "robin@example.com";
	const UNSEEN: &'static str = "wren@example.com";
	const GROUP: &'static str = "gardeners@example.com";
	/// How long a series is told of, one with no end having no last.
	const LAST: &'static str = "2028-06-30";
	/// Items on a page, however many more are asked for.
	const PAGE: usize = 3;

	fn zone() -> TimeZoneId { TimeZoneId::parse(Self::ZONE).unwrap() }

	fn new() -> Self {
		let mut state = ZoomState::default();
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
				json!({"transparency": "transparent"}),
			),
			(
				"lunch",
				"2027-03-05T12:00",
				"2027-03-05T13:00",
				json!({"attendees": [
					{
						"email": Self::SEEN, "displayName": "Robin Reed",
						"responseStatus": "accepted", "additionalGuests": 1,
					},
					{"email": Self::ADDRESS, "responseStatus": "accepted"},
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
						{"email": Self::SEEN, "responseStatus": "accepted"},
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
			ZoomState::merge(&mut event, &more);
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

	/// The id of the occurrence of `series` that begins as `start` says, which
	/// tells nothing of either.
	fn occurrence(series: &str, start: &Json) -> String {
		digest_ext::stable_id(format!("{series} {start}").as_bytes())
			.to_string()
	}

	/// An occurrence of the class, by its start.
	fn class(local: &str) -> String {
		let time = ZonedTime::from_local(local, Self::zone()).unwrap();
		Self::occurrence(
			"class",
			&json!({
				"dateTime": time.format_rfc3339().unwrap(),
				"timeZone": Self::ZONE,
			}),
		)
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
				&Self::class("2027-03-01T10:00"),
				"mulch",
				"stock",
				&Self::class("2027-03-03T10:00"),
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

	fn state(&self) -> std::sync::MutexGuard<'_, ZoomState> {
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
			serde_json::from_str::<Json>(body).map_err(|_| ZoomRefusal::INVALID)
		};
		let ["v2", path @ ..] = path.as_slice() else {
			return Err(ZoomRefusal::NOT_FOUND);
		};
		match (*parts.method(), path) {
			(HttpMethod::Get, ["users", "me"]) => {
				Ok(Some(json!({"id": "zJKyaiAyTNC", "email": Self::ADDRESS})))
			}
			(HttpMethod::Get, ["users", "me", "meetings"]) => {
				state.list_meetings(parts).map(Some)
			}
			(HttpMethod::Post, ["users", "me", "meetings"]) => {
				state.create_meeting(&json()?).map(Some)
			}
			(HttpMethod::Get, ["users", "me", "recordings"]) => {
				state.list_recordings(parts).map(Some)
			}
			(HttpMethod::Get, ["calendars", "users", "me", "calendarList"]) => {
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
						"timeZone": Self::ZONE, "accessRole": "reader",
						"deleted": true,
					}),
				];
				Self::page(parts, &calendars, "maxResults", "pageToken").map(
					|(items, next)| {
						Some(json!({
							"kind": "calendar#calendarList",
							"items": items,
							"nextPageToken": next.unwrap_or_default(),
						}))
					},
				)
			}
			(HttpMethod::Post, ["calendars", "freeBusy"]) => {
				state.free_busy(&json()?).map(Some)
			}
			(method, ["calendars", calendar, "events", path @ ..]) => {
				let is_own = *calendar == Self::ADDRESS;
				if !is_own && *calendar != Self::GARDEN {
					return Err(ZoomRefusal::NOT_FOUND);
				}
				match (method, path) {
					(HttpMethod::Get, []) if !is_own => {
						Ok(Some(json!({"items": [], "timeZone": "UTC"})))
					}
					(HttpMethod::Get, []) => state.list(parts, None).map(Some),
					(HttpMethod::Get, [id]) if is_own => {
						state.read(id).map(Some)
					}
					(HttpMethod::Get, [id, "instances"]) if is_own => {
						let series = state.get(id)?;
						state.list(parts, Some(&series.json)).map(Some)
					}
					(_, _) if !is_own => Err(ZoomRefusal::FORBIDDEN),
					(HttpMethod::Post, []) => {
						state.tell(parts)?;
						let mut asked = json()?;
						// an id is Zoom's to give
						asked["id"] = Json::Null;
						state.insert(asked).map(Some)
					}
					(HttpMethod::Patch, [id]) => {
						state.tell(parts)?;
						state.patch(id, &json()?).map(Some)
					}
					(HttpMethod::Delete, [id]) => {
						state.tell(parts)?;
						state.delete(id).map(|()| None)
					}
					_ => Err(ZoomRefusal::NOT_FOUND),
				}
			}
			_ => Err(ZoomRefusal::NOT_FOUND),
		}
	}

	/// A page of `items`, its token opaque to who asks.
	fn page(
		parts: &RequestParts,
		items: &[Json],
		most: &str,
		token: &str,
	) -> Result<(Vec<Json>, Option<String>), ZoomRefusal> {
		let start = match parts.get_param(token) {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|start| start.parse::<usize>().ok())
				.ok_or(ZoomRefusal::INVALID)?,
			None => 0,
		};
		let most = match parts.get_param(most) {
			Some(most) => {
				most.parse::<usize>().map_err(|_| ZoomRefusal::INVALID)?
			}
			None => Self::PAGE,
		};
		let end = (start + most.min(Self::PAGE)).min(items.len());
		let next = (end < items.len()).then(|| format!("page-{end}"));
		Ok((items[start.min(end)..end].to_vec(), next))
	}
}

impl ZoomState {
	/// The instant a start or end is, a day being its first in the calendar's
	/// zone. "The start of an all-day event" has no time, and that of another
	/// no date.
	fn instant(moment: &Json) -> Option<Timestamp> {
		match (moment["dateTime"].as_str(), moment["date"].as_str()) {
			(Some(time), None) => Timestamp::parse_rfc3339(time),
			(None, Some(day)) => ZonedTime::start_of_day(
				Date::parse(day).ok()?,
				ZoomMock::zone(),
			)
			.ok()?
			.at
			.xsome(),
			_ => None,
		}
	}

	/// The fields of `more` in place of those of `json`.
	fn merge(json: &mut Json, more: &Json) {
		for (field, value) in more.as_object().unwrap() {
			json[field] = value.clone();
		}
		json.as_object_mut()
			.unwrap()
			.retain(|_, value| !value.is_null());
	}

	/// Count whom a write tells, `sendUpdates` being one of three.
	fn tell(&mut self, parts: &RequestParts) -> Result<(), ZoomRefusal> {
		let told = parts.get_param("sendUpdates").unwrap_or("all");
		if !["all", "externalOnly", "none"].contains(&told) {
			return Err(ZoomRefusal::INVALID);
		}
		self.told.push((*parts.method(), told.to_string()));
		Ok(())
	}

	/// Keep `json` in place of what had its id, as Zoom fills it in.
	fn keep(
		&mut self,
		mut json: Json,
		series: Option<String>,
	) -> Result<Json, ZoomRefusal> {
		// 1. a time that is one, both ends of a kind
		let start = Self::instant(&json["start"]);
		let end = Self::instant(&json["end"]);
		let (Some(start), Some(end)) = (start, end) else {
			return Err(ZoomRefusal::INVALID);
		};
		let is_days = |end: &str| json[end]["date"].is_string();
		if is_days("start") != is_days("end") || end < start {
			return Err(ZoomRefusal::INVALID);
		}
		// "for recurring events this field is required"
		if json["recurrence"].is_array()
			&& !is_days("start")
			&& !json["start"]["timeZone"].is_string()
		{
			return Err(ZoomRefusal::INVALID);
		}
		// 2. its people, each at an address
		if let Some(attendees) =
			json.get_mut("attendees").and_then(Json::as_array_mut)
		{
			for attendee in attendees {
				if !attendee["email"].is_string() {
					return Err(ZoomRefusal::INVALID);
				}
				if attendee["responseStatus"].is_null() {
					attendee["responseStatus"] = "needsAction".into();
				}
			}
		}
		// 3. at a new version
		self.written += 1;
		let updated = Timestamp::from_secs(1_790_000_000 + self.written as i64);
		let id = json["id"].as_str().unwrap().to_string();
		json["updated"] = updated.format_iso8601_secs().into();
		self.events.retain(|event| event.json["id"] != *id);
		self.events.push(StoredEvent {
			json: json.clone(),
			series,
			written: self.written,
		});
		Ok(json)
	}

	/// By an id of Zoom's own, but for those the mock begins with.
	fn insert(&mut self, asked: Json) -> Result<Json, ZoomRefusal> {
		let id = match asked["id"].as_str() {
			Some(id) => id.to_string(),
			None => format!("made{}", self.written),
		};
		let own = json!({"email": ZoomMock::ADDRESS});
		let mut event = json!({
			"kind": "calendar#event",
			"status": "confirmed",
			"creator": own,
			"organizer": own,
		});
		Self::merge(&mut event, &asked);
		event["id"] = id.into();
		self.keep(event, None)
	}

	/// An occurrence that changes becomes an exception to its series.
	fn patch(&mut self, id: &str, body: &Json) -> Result<Json, ZoomRefusal> {
		// 1. neither may be left out
		if !body["start"].is_object() || !body["end"].is_object() {
			return Err(ZoomRefusal::INVALID);
		}
		let StoredEvent {
			mut json, series, ..
		} = self.get(id)?;
		// 2. another's event is theirs to change
		if json["organizer"]["email"] != ZoomMock::ADDRESS {
			return Err(ZoomRefusal::FORBIDDEN);
		}
		Self::merge(&mut json, body);
		self.keep(json, series)
	}

	fn delete(&mut self, id: &str) -> Result<(), ZoomRefusal> {
		let StoredEvent {
			mut json, series, ..
		} = self.get(id)?;
		json["status"] = "cancelled".into();
		self.keep(json, series).map(drop)
	}

	/// One stored, else an occurrence of one, none where it was deleted.
	fn get(&self, id: &str) -> Result<StoredEvent, ZoomRefusal> {
		let stored = self.events.iter().find(|event| event.json["id"] == id);
		let found = match stored {
			Some(stored) => stored.clone(),
			None => self
				.events
				.iter()
				.flat_map(|event| Self::occurrences(&event.json))
				.find(|event| event.json["id"] == id)
				.ok_or(ZoomRefusal::NOT_FOUND)?,
		};
		match found.json["status"] == "cancelled" {
			true => Err(ZoomRefusal::NOT_FOUND),
			false => Ok(found),
		}
	}

	/// One event alone, of which more is said than in a list.
	fn read(&self, id: &str) -> Result<Json, ZoomRefusal> {
		let StoredEvent { mut json, .. } = self.get(id)?;
		json["etag"] = format!("\"{}\"", self.written).into();
		json["iCalUID"] = format!("{id}@zoom.us").into();
		json["sequence"] = 1.into();
		Ok(json)
	}

	/// Each occurrence of a series, as if none were an exception.
	fn occurrences(series: &Json) -> Vec<StoredEvent> {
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
		let last = Date::parse(ZoomMock::LAST).unwrap();
		let id = series["id"].as_str().unwrap();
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
				let mut event = series.clone();
				Self::merge(
					&mut event,
					&json!({
						"id": ZoomMock::occurrence(id, &start),
						"recurrence": null,
						"start": start,
						"end": moment("end"),
					}),
				);
				StoredEvent {
					json: event,
					series: Some(id.to_string()),
					written: 0,
				}
			})
			.collect()
	}

	/// Every event there is, each occurrence apart.
	fn single(&self) -> Vec<StoredEvent> {
		let is_there = |event: &Json| event["status"] != "cancelled";
		let mut events = Vec::new();
		for event in &self.events {
			// an exception goes with its series
			let is_orphan = event
				.series
				.as_ref()
				.is_some_and(|series| self.get(series).is_err());
			if !is_there(&event.json) || is_orphan {
				continue;
			}
			match event.json["recurrence"].is_array() {
				true => events.extend(
					Self::occurrences(&event.json).into_iter().filter(|one| {
						self.events
							.iter()
							.all(|stored| stored.json["id"] != one.json["id"])
					}),
				),
				false => events.push(event.clone()),
			}
		}
		events
	}

	/// The events of the calendar, or the occurrences of one `series`.
	fn list(
		&self,
		parts: &RequestParts,
		series: Option<&Json>,
	) -> Result<Json, ZoomRefusal> {
		let param = |name: &str| parts.get_param(name);
		let is_single =
			series.is_some() || param("singleEvents") == Some("true");
		let shows_deleted = param("showDeleted") == Some("true");
		// "milliseconds may be provided but are ignored"
		let bound = |name: &str| match param(name) {
			Some(time) => Timestamp::parse_rfc3339(time)
				.map(|time| Some(time.secs()))
				.ok_or(ZoomRefusal::INVALID),
			None => Ok(None),
		};
		let (since, until) = (bound("timeMin")?, bound("timeMax")?);
		// 1. what is asked for
		let mut events = match (param("syncToken"), series) {
			(Some(token), _) => {
				let after = token
					.strip_prefix("sync-")
					.and_then(|token| token.parse::<u64>().ok())
					.ok_or(ZoomRefusal::INVALID)?;
				self.events
					.iter()
					.filter(|event| event.written > after)
					.cloned()
					.collect::<Vec<_>>()
			}
			(None, Some(series)) => self
				.single()
				.into_iter()
				.filter(|event| {
					event.series.as_deref() == series["id"].as_str()
				})
				.collect(),
			(None, None) if is_single => self.single(),
			(None, None) => self.events.clone(),
		};
		events.retain(|event| {
			shows_deleted || event.json["status"] != "cancelled"
		});
		// 2. within a time, both bounds excluded
		let touches = |event: &Json| {
			let instant = |end: &str| Self::instant(&event[end]).unwrap();
			since.is_none_or(|since| {
				instant("end") > Timestamp::from_secs(since)
			}) && until.is_none_or(|until| {
				instant("start") < Timestamp::from_secs(until)
			})
		};
		events.retain(|event| match event.json["recurrence"].is_array() {
			true => Self::occurrences(&event.json)
				.iter()
				.any(|one| touches(&one.json)),
			false => touches(&event.json),
		});
		match param("orderBy") {
			Some("startTime") if is_single => {
				events.sort_by_key(|event| Self::instant(&event.json["start"]))
			}
			Some("updated") | None => {}
			Some(_) => return Err(ZoomRefusal::INVALID),
		}
		// 3. a page of it
		let events = events
			.into_iter()
			.map(|event| event.json)
			.collect::<Vec<_>>();
		let (items, next) =
			ZoomMock::page(parts, &events, "maxResults", "pageToken")?;
		let mut page = json!({
			"kind": "calendar#events",
			"timeZone": ZoomMock::ZONE,
			"items": items,
		});
		match next {
			Some(next) => page["nextPageToken"] = next.into(),
			None => {
				page["nextSyncToken"] = format!("sync-{}", self.written).into();
			}
		}
		Ok(page)
	}

	fn free_busy(&self, asked: &Json) -> Result<Json, ZoomRefusal> {
		let bound = |name: &str| {
			asked[name].as_str().and_then(Timestamp::parse_rfc3339)
		};
		let (Some(since), Some(until)) = (bound("timeMin"), bound("timeMax"))
		else {
			return Err(ZoomRefusal::INVALID);
		};
		let items = asked["items"].as_array().ok_or(ZoomRefusal::INVALID)?;
		// 1. a group's people, each a calendar of the answer
		let mut groups = Vec::new();
		let mut ids = Vec::new();
		for item in items {
			let id = item["id"].as_str().ok_or(ZoomRefusal::INVALID)?;
			match id {
				ZoomMock::GROUP => {
					let people = [ZoomMock::SEEN, ZoomMock::ADDRESS];
					groups.push(json!({"id": id, "calendars": people}));
					ids.extend(people);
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
			BusyTimes::merged(times, since)
				.times
				.iter()
				.map(|time| {
					json!({
						"start": time.since.format_iso8601_secs(),
						"end": time.until.format_iso8601_secs(),
					})
				})
				.collect::<Vec<_>>()
		};
		let calendars = ids
			.into_iter()
			.map(|id| {
				let times = match id {
					ZoomMock::ADDRESS => self
						.single()
						.iter()
						.map(|event| &event.json)
						.filter(|event| event["transparency"] != "transparent")
						.map(|event| {
							let instant =
								|end: &str| Self::instant(&event[end]).unwrap();
							(instant("start"), instant("end"))
						})
						.collect(),
					ZoomMock::SEEN => {
						let instant =
							|text| Timestamp::parse_rfc3339(text).unwrap();
						vec![(
							instant("2027-03-01T04:00:00Z"),
							instant("2027-03-01T05:00:00Z"),
						)]
					}
					ZoomMock::GARDEN => Vec::new(),
					_ => {
						return json!({"id": id, "errors": [
							{"domain": "global", "reason": "notFound"},
						]});
					}
				};
				json!({"id": id, "busy": within(times)})
			})
			.collect::<Vec<_>>();
		Ok(json!({
			"kind": "calendar#freeBusy",
			"timeMin": asked["timeMin"],
			"timeMax": asked["timeMax"],
			"groups": groups,
			"calendars": calendars,
		}))
	}

	/// Those begun on the days `from` and `to` name, both included, in UTC.
	fn begun(parts: &RequestParts, meetings: &[Json]) -> Vec<Json> {
		let day = |name: &str| {
			parts.get_param(name).map(|day| Date::parse(day).unwrap())
		};
		let (from, to) = (day("from"), day("to"));
		meetings
			.iter()
			.filter(|meeting| {
				let Some(start) = meeting["start_time"].as_str() else {
					return true;
				};
				let on = Date::from(Timestamp::parse_rfc3339(start).unwrap());
				from.is_none_or(|from| from <= on)
					&& to.is_none_or(|to| on <= to)
			})
			.cloned()
			.collect()
	}

	/// `next_page_token` is empty on the last page.
	fn page_of(
		parts: &RequestParts,
		meetings: &[Json],
	) -> Result<Json, ZoomRefusal> {
		let (meetings, next) =
			ZoomMock::page(parts, meetings, "page_size", "next_page_token")?;
		Ok(json!({
			"page_size": 3,
			"next_page_token": next.unwrap_or_default(),
			"meetings": meetings,
		}))
	}

	fn list_meetings(&self, parts: &RequestParts) -> Result<Json, ZoomRefusal> {
		if parts.get_param("type") != Some("scheduled")
			|| parts.get_param("timezone") != Some("UTC")
		{
			return Err(ZoomRefusal::INVALID);
		}
		Self::page_of(parts, &Self::begun(parts, &self.meetings))
	}

	/// "The maximum range can be a month."
	fn list_recordings(
		&self,
		parts: &RequestParts,
	) -> Result<Json, ZoomRefusal> {
		let day = |name: &str| {
			parts
				.get_param(name)
				.and_then(|day| Date::parse(day).ok())
				.ok_or(ZoomRefusal::INVALID)
		};
		if !(0..=31).contains(&day("from")?.days_until(day("to")?)) {
			return Err(ZoomRefusal::INVALID);
		}
		let mut found = Self::begun(parts, &self.recordings);
		// My Notes are listed too, its `type` being `96`, unless left out
		match parts.get_param("recording_source_type") {
			Some("cloud_recording_only") => {
				found.retain(|recording| recording["type"] != "96")
			}
			Some("my_notes_recording_only") => {
				found.retain(|recording| recording["type"] == "96")
			}
			None => {}
			Some(_) => return Err(ZoomRefusal::INVALID),
		}
		Self::page_of(parts, &found)
	}

	fn create_meeting(&mut self, asked: &Json) -> Result<Json, ZoomRefusal> {
		let is_whole = asked["type"] == 2
			&& asked["topic"].is_string()
			&& asked["timezone"].is_string()
			&& asked["start_time"]
				.as_str()
				.is_some_and(|start| start.len() == 20 && start.ends_with('Z'))
			&& asked["duration"]
				.as_u64()
				.is_some_and(|minutes| (1..=1440).contains(&minutes));
		if !is_whole {
			return Err(ZoomRefusal::INVALID);
		}
		// "if `start_time` is not specified or is set to a past value, it
		// defaults to the current time"
		let now = Timestamp::now();
		let start_time = match asked["start_time"]
			.as_str()
			.and_then(Timestamp::parse_rfc3339)
		{
			Some(start) if start >= now => asked["start_time"].clone(),
			Some(_) => now.format_iso8601_secs().into(),
			None => return Err(ZoomRefusal::INVALID),
		};
		// whoever may schedule for the user is emailed unless said otherwise
		if asked["settings"]["email_notification"] != false {
			self.told.push((HttpMethod::Post, "all".to_string()));
		}
		let id = 92_674_392_836 + self.meetings.len() as u64;
		let meeting = json!({
			"id": id,
			"uuid": format!("{id}+/a=="),
			"type": 2,
			"topic": asked["topic"],
			"start_time": start_time,
			"duration": asked["duration"],
			"timezone": asked["timezone"],
			"join_url": format!("https://example.com/j/{id}"),
		});
		self.meetings.push(meeting.clone());
		let mut created = meeting;
		created["start_url"] =
			format!("https://example.com/s/{id}?zak=hostsecret").into();
		Ok(created)
	}
}

impl VendorMock for ZoomMock {
	fn install(&self, app: &mut App) { app.add_plugins(ZoomPlugin); }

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
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By [errors](https://developers.zoom.us/docs/api/errors/), whose code of
	/// a token gone is that of one lacking a scope too, the words of each being
	/// that page's, and
	/// [rate limits](https://developers.zoom.us/docs/api/rate-limits/).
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
		match refusal {
			MockRefusal::LapsedToken => {
				ZoomRefusal(401, 4700, "The access token is expired.")
			}
			MockRefusal::RefusedScope => ZoomRefusal(
				401,
				4700,
				"The access token is missing required scopes.",
			),
			MockRefusal::Forbidden => ZoomRefusal::FORBIDDEN,
			MockRefusal::Throttled { .. } => ZoomRefusal(
				429,
				429,
				"You have reached the maximum per-second rate limit for this \
				 API. Try again later.",
			),
			MockRefusal::QuotaSpent => ZoomRefusal(
				429,
				429,
				"You have reached the maximum daily rate limit for this API. \
				 Refer to the response header for details on when you can \
				 make another request.",
			),
			// a calendar that is not there is said beside those that are
			MockRefusal::NotFound if is_free_busy => {
				return Response::with_json(&json!({"calendars": [
					{"id": ZoomMock::ADDRESS, "errors": [
						{"domain": "global", "reason": "notFound"},
					]},
				]}))
				.unwrap()
				.xsome();
			}
			MockRefusal::NotFound => ZoomRefusal::NOT_FOUND,
			MockRefusal::CursorExpired
				if request.get_param("syncToken").is_some() =>
			{
				ZoomRefusal::INVALID
			}
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				ZoomRefusal(500, 500, "Internal Server Error")
			}
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let last = state.events.last().unwrap().json.clone();
		let id = last["id"].as_str().unwrap();
		match event {
			MockEvent::Arrives { .. } => state
				.insert(json!({
					"summary": "Another",
					"start": {"date": "2027-04-01"},
					"end": {"date": "2027-04-02"},
				}))
				.map(drop),
			MockEvent::Changes { .. } => state
				.patch(
					id,
					&json!({
						"summary": "Renamed",
						"start": last["start"],
						"end": last["end"],
					}),
				)
				.map(drop),
			MockEvent::Vanishes { .. } => state.delete(id),
		}
		.ok()
		.unwrap();
	}
}

/// Run `test` with the user's calendars, their account and their tag declaring
/// `tag` too.
async fn with_scene<Fut>(
	mock: &ZoomMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<ZoomAccount bx:ref="office" name="office"
	client_id="PublicClientId" secret="OFFICE_ZOOM"/>
<Router>
	<Zoom account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

const WATCH: &str =
	r#"watch=["calendar-events"] calendars=["ann@example.com"]"#;

fn instant(text: &str) -> Timestamp { Timestamp::parse_rfc3339(text).unwrap() }

fn range(since: &str, until: &str) -> TimeRange {
	TimeRange::new(instant(since), instant(until)).unwrap()
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	with_scene(&ZoomMock::new(), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = ZoomMock::ids();
		Calendars::run(calendars, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn its_feed_conforms() {
	with_scene(&ZoomMock::new(), WATCH, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A change to one occurrence is told as that, and one gone as gone.
#[beet::test]
async fn tells_what_changes() {
	with_scene(&ZoomMock::new(), WATCH, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		feed.pass().await?.landed.xpect_eq(0);
		let calendars = scene.handle::<Calendars>().await?;
		let id = CalendarEventId::parse(&ZoomMock::class("2027-03-03T10:00"))?;
		calendars
			.remove(ZoomMock::ids().calendar, id, None, Notice::Silent)
			.await?;
		feed.pass().await?.landed.xpect_eq(1);
		let resource = || feed.resource();
		for event in [
			MockEvent::Arrives {
				resource: resource(),
			},
			MockEvent::Changes {
				resource: resource(),
			},
		] {
			scene.mock.happen(event);
		}
		// what came and changed between two polls is one change
		feed.pass().await?.landed.xpect_eq(2);
		scene.mock.happen(MockEvent::Vanishes {
			resource: resource(),
		});
		feed.pass().await?.landed.xpect_eq(3);
		OK
	})
	.await;
}

/// Whoever a write is not to tell is told nothing.
#[beet::test]
async fn tells_whom_it_is_asked_to() {
	let mock = ZoomMock::new();
	let zoom = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = ZoomMock::ids();
		for (title, notice) in
			[("Lunch out", Notice::Silent), ("Lunch in", Notice::Send)]
		{
			let update = EventUpdate {
				title: Some(title.into()),
				..default()
			};
			calendars
				.update(
					ids.calendar.clone(),
					ids.attended.clone(),
					update,
					None,
					notice,
				)
				.await?;
		}
		zoom.state().told.clone().xpect_eq(vec![
			(HttpMethod::Patch, "none".to_string()),
			(HttpMethod::Patch, "all".to_string()),
		]);
		OK
	})
	.await;
}

/// Zoom has no way to answer that leaves the other attendees alone, so nothing
/// is asked of it.
#[beet::test]
async fn answers_no_invitation() {
	with_scene(&ZoomMock::new(), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = ZoomMock::ids();
		let asked = scene.mock.calls().len();
		calendars
			.respond(
				ids.calendar,
				ids.invited,
				AttendeeResponse::Accepted,
				Notice::Send,
			)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("answer it in Zoom");
		scene.mock.calls().len().xpect_eq(asked);
		OK
	})
	.await;
}

/// An occurrence says its series wherever it is read, though Zoom does not, and
/// a group is busy when any of it is.
#[beet::test]
async fn finds_what_zoom_leaves_unsaid() {
	with_scene(&ZoomMock::new(), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = ZoomMock::ids();
		let id = CalendarEventId::parse(&ZoomMock::class("2027-03-01T10:00"))?;
		// one moved half an hour on is of it still
		let zone = ZoomMock::zone();
		let moved = TimeSpan::new(
			ZonedTime::from_local("2027-03-01T10:30", zone.clone())?,
			ZonedTime::from_local("2027-03-01T11:30", zone)?,
		)?;
		let update = EventUpdate {
			span: Some(EventSpan::Times(moved.clone())),
			..default()
		};
		let calendar = ids.calendar.clone();
		calendars
			.update(calendar.clone(), id.clone(), update, None, Notice::Silent)
			.await?;
		let found = calendars.event(calendar, id).await?.unwrap();
		found.span.xpect_eq(EventSpan::Times(moved));
		found
			.series
			.xpect_eq(Some(CalendarEventId::parse("class").unwrap()));
		let busy = calendars
			.busy_of(vec![ZoomMock::GROUP.into()], ids.during)
			.await?;
		busy[0]
			.busy
			.as_ref()
			.unwrap()
			.times
			.len()
			.xpect_greater_than(2);
		OK
	})
	.await;
}

/// The user's own, whichever page or month they are on, and nothing that is at
/// no time.
#[beet::test]
async fn lists_meetings_and_recordings() {
	let mock = ZoomMock::new();
	let meeting = |id: u64, start: Option<&str>| {
		json!({
			"id": id, "uuid": format!("/{id}//b=="), "topic": "Standup",
			"start_time": start, "duration": 60,
			"join_url": format!("https://example.com/j/{id}"),
			"share_url": format!("https://example.com/rec/share/{id}"),
		})
	};
	{
		let mut state = mock.state();
		state.meetings = vec![
			meeting(1, Some("2027-02-28T22:00:00Z")),
			meeting(2, Some("2027-02-28T23:30:00Z")),
			meeting(3, None),
			meeting(4, Some("2027-03-01T10:00:00Z")),
			meeting(5, Some("2027-03-02T00:00:00Z")),
		];
		state.recordings = vec![
			meeting(1, Some("2027-01-10T10:00:00Z")),
			meeting(2, Some("2027-02-10T10:00:00Z")),
			meeting(3, Some("2027-04-10T10:00:00Z")),
			meeting(4, Some("2027-04-10T12:00:00Z")),
			meeting(5, Some("2027-04-10T14:00:00Z")),
			meeting(6, Some("2027-04-10T16:00:00Z")),
			meeting(7, Some("2027-05-01T00:00:00Z")),
		];
		// a note of My Notes, which is no meeting recorded
		let mut note = meeting(8, Some("2027-02-10T11:00:00Z"));
		note["type"] = "96".into();
		state.recordings.push(note);
	}
	let tag = r#"verbs=["zoom/meetings", "zoom/recordings"]"#;
	with_scene(&mock, tag, |scene| async move {
		// 1. one begun before is still held
		let all = |path: &'static str, during: TimeRange| {
			let scene = &scene;
			async move {
				let mut found = Vec::new();
				let mut page = None::<String>;
				loop {
					let mut request = Request::get(path)
						.with_param("since", &during.since.format_iso8601())
						.with_param("until", &during.until.format_iso8601());
					if let Some(page) = &page {
						request = request.with_param("page", page);
					}
					let answer = ask(scene, request).await?;
					found.extend(answer["items"].as_array().unwrap().clone());
					page = answer["next"].as_str().map(ToString::to_string);
					if page.is_none() {
						return found.xok::<BevyError>();
					}
				}
			}
		};
		let during = range("2027-03-01T00:00:00Z", "2027-03-02T00:00:00Z");
		let meetings = all("zoom/meetings", during).await?;
		meetings
			.iter()
			.map(|meeting| meeting["id"].clone())
			.collect::<Vec<_>>()
			.xpect_eq(vec![json!("2"), json!("4")]);
		meetings[1]["url"].xpect_eq(json!("https://example.com/j/4"));
		// 2. more than the month Zoom gives at once
		let during = range("2027-01-01T00:00:00Z", "2027-05-01T00:00:00Z");
		let recordings = all("zoom/recordings", during).await?;
		recordings
			.iter()
			.map(|meeting| meeting["id"].clone())
			.collect::<Vec<_>>()
			.xpect_eq(
				(1..7)
					.map(|id| json!(format!("/{id}//b==")))
					.collect::<Vec<_>>(),
			);
		recordings[0]["url"].xpect_eq(json!("https://example.com/rec/share/1"));
		OK
	})
	.await;
}

/// One for each token, found again where its reply was lost, and the host's own
/// link told to nobody.
#[beet::test]
async fn schedules_a_meeting_once() {
	let mock = ZoomMock::new();
	let zoom = mock.clone();
	let zone = ZoomMock::zone();
	let span = |start: &str, end: &str| TimeSpan {
		start: ZonedTime::from_local(start, zone.clone()).unwrap(),
		end: ZonedTime::from_local(end, zone.clone()).unwrap(),
	};
	let input = |title: &str, token: Option<&str>| ZoomCreateMeetingInput {
		title: title.into(),
		span: span("2099-03-01T09:00", "2099-03-01T09:45"),
		token: token.map(SmolStr::new),
	};
	let one = input("Standup", Some("one meeting"));
	let another = input("Standup", None);
	let long = ZoomCreateMeetingInput {
		span: span("2099-03-01T09:00", "2099-03-03T09:00"),
		..another.clone()
	};
	let past = ZoomCreateMeetingInput {
		span: span("2020-03-02T09:00", "2020-03-02T09:45"),
		..another.clone()
	};
	let tag = r#"verbs=["zoom/create-meeting"]"#;
	with_scene(&mock, tag, |scene| async move {
		let create = |input: &ZoomCreateMeetingInput| {
			Request::post("zoom/create-meeting")
				.with_json_body(input)
				.unwrap()
		};
		let made = ask(&scene, create(&one)).await?;
		ask(&scene, create(&one)).await?.xpect_eq(made.clone());
		made["url"]
			.as_str()
			.unwrap()
			.xpect_starts_with("https://example.com/j/");
		zoom.state().meetings.len().xpect_eq(1);
		// another alike, its reply lost: the first is known not to be it
		scene.mock.fail_after(1, MockFault::LoseReply);
		let found = ask(&scene, create(&another)).await?;
		zoom.state().meetings.len().xpect_eq(2);
		(found["id"] == made["id"]).xpect_false();
		ask(&scene, create(&long)).await.xpect_err();
		ask(&scene, create(&past)).await.xpect_err();
		zoom.state().meetings.len().xpect_eq(2);
		zoom.state().told.len().xpect_eq(0);
		OK
	})
	.await;
}

/// Named by an email, which reads no more of whose it is.
#[beet::test]
async fn is_named_by_its_address() {
	let account = ZoomAccount {
		name: "office".into(),
		client_id: "PublicClientId".into(),
		secret: "OFFICE_ZOOM".into(),
	};
	let store = SecretStore::new(MemorySecretStore::default());
	let VendorSignIn::Person { client, scopes, .. } =
		account.sign_in(&store).unwrap()
	else {
		panic!("a person signs in");
	};
	matches!(client.client_auth, ClientAuth::Public).xpect_true();
	scopes.xpect_eq(ScopeSet::parse("user:read:user"));
	let mock = ZoomMock::new();
	let api = account
		.api(Arc::new(NoAuth))
		.unwrap()
		.with_transport(Arc::new(move |request| {
			let answer = mock.reply(request.parts(), "").ok().flatten();
			Box::pin(async move { Response::with_json(&answer) })
		}));
	account
		.identity(api)
		.await
		.unwrap()
		.name
		.unwrap()
		.as_str()
		.xpect_eq(ZoomMock::ADDRESS);
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<Json> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.json()
		.await
}
