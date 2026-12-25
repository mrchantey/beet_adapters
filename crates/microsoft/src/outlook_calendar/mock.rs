//! [`OutlookCalendarMock`], Outlook's calendars as Graph's documentation has
//! them, and the suites run over it.
//!
//! Each reply cites its page under <https://learn.microsoft.com/en-us/graph/>.
//! What no page says is marked `assumed`.
use super::feed::*;
use crate::graph::*;
use crate::graph_mock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One person's calendars in memory, the events all being of their own.
#[derive(Clone)]
struct OutlookCalendarMock {
	state: Arc<Mutex<CalendarState>>,
	/// No page says whether the midnight of a whole day is answered as its
	/// instant in UTC or as the same midnight, nor whether a create sent again
	/// under its `transactionId` is answered with the event or refused as a
	/// duplicate. The first of each, or the second.
	is_other: bool,
}

#[derive(Default)]
struct CalendarState {
	/// Each single event, series and exception to one, its times in the zone
	/// they were written in.
	events: Vec<Json>,
	/// The occurrences taken out of their series.
	gone: Vec<String>,
	/// The event each write was to, in order.
	log: Vec<String>,
	/// How often Outlook wrote to the people of an event.
	mails: usize,
	subscriptions: GraphSubscriptions,
}

type Answered = Result<(u16, Json), GraphRefusal>;

impl OutlookCalendarMock {
	const GRAPH: &'static str = "https://graph.microsoft.com/v1.0";
	const ADDRESS: &'static str = "ann@example.com";
	const CALENDAR: &'static str = "AQMkcal=";
	const GARDEN: &'static str = "AQMkgarden=";
	const ZONE: &'static str = "Australia/Sydney";
	const WINDOWS: &'static str = "AUS Eastern Standard Time";
	/// Whose busy times may be seen, and whose may not.
	const SEEN: &'static str = "robin@example.com";
	const UNSEEN: &'static str = "wren@example.com";
	/// How long a series is told of, one with no end having no last.
	const LAST: &'static str = "2028-06-30";
	/// Items on a page, however many more are asked for
	/// (`paging`, "might return fewer").
	const PAGE: usize = 3;

	fn zone() -> TimeZoneId { TimeZoneId::parse(Self::ZONE).unwrap() }

	fn new(is_other: bool) -> Self {
		let mut state = CalendarState::default();
		let moment = |local: &str| {
			json!({
				"dateTime": format!("{local}:00"), "timeZone": Self::WINDOWS,
			})
		};
		for (name, start, end, more) in [
			// 1. up to the instant asked from, so the whole first page is left out
			("late1", "2027-02-28T20:00", "2027-03-01T00:00", json!({})),
			("late2", "2027-02-28T21:00", "2027-03-01T00:00", json!({})),
			("late3", "2027-02-28T22:00", "2027-03-01T00:00", json!({})),
			// 2. within it
			("night", "2027-02-28T23:00", "2027-03-01T01:00", json!({})),
			("bell", "2027-03-01T00:00", "2027-03-01T00:00", json!({})),
			(
				"class",
				"2027-02-22T10:00",
				"2027-02-22T11:00",
				json!({"recurrence": {
					"pattern": {
						"type": "weekly", "interval": 1,
						"daysOfWeek": ["monday", "wednesday"],
						"firstDayOfWeek": "sunday",
					},
					"range": {
						"type": "numbered", "startDate": "2027-02-22",
						"numberOfOccurrences": 4,
					},
				}}),
			),
			// overlapping the first of the class, and touching its end
			("mulch", "2027-03-01T10:30", "2027-03-01T11:30", json!({})),
			(
				"stock",
				"2027-03-02T00:00",
				"2027-03-04T00:00",
				json!({"isAllDay": true, "showAs": "oof"}),
			),
			(
				"idea",
				"2027-03-03T14:00",
				"2027-03-03T15:00",
				json!({"showAs": "workingElsewhere"}),
			),
			(
				"lunch",
				"2027-03-05T12:00",
				"2027-03-05T13:00",
				json!({"attendees": [{
					"emailAddress": {
						"address": Self::SEEN, "name": "Robin Reed",
					},
					"type": "required",
					"status": {
						"response": "accepted", "time": "2027-02-01T09:00:00Z",
					},
				}]}),
			),
			// called off by who called it, and not yet taken out
			(
				"rain",
				"2027-03-06T12:00",
				"2027-03-06T13:00",
				json!({"isCancelled": true, "isOrganizer": false}),
			),
			// 3. the instant it is asked until
			("after", "2027-03-08T00:00", "2027-03-08T01:00", json!({})),
			// 4. somebody else's
			(
				"guest",
				"2027-03-20T18:00",
				"2027-03-20T20:00",
				json!({
					"isOrganizer": false,
					"showAs": "tentative",
					"responseStatus": {
						"response": "notResponded",
						"time": "0001-01-01T00:00:00Z",
					},
					"attendees": [
						{
							"emailAddress": {"address": Self::ADDRESS},
							"type": "required",
						},
						{
							"emailAddress": {"address": Self::UNSEEN},
							"type": "optional",
							"status": {
								"response": "declined",
								"time": "2027-02-01T09:00:00Z",
							},
						},
					],
				}),
			),
			// 5. held on Teams, by outlook-calendar-online-meetings
			(
				"call",
				"2027-03-21T10:00",
				"2027-03-21T11:00",
				json!({
					"isOnlineMeeting": true,
					"onlineMeetingProvider": "teamsForBusiness",
					"onlineMeeting": {
						"joinUrl": "https://teams.example.com/l/meetup-join/1",
					},
					"body": {
						"contentType": "html",
						"content": format!(
							"<html>\r\n<body>\r\nDoes this work?\r\n\
							 <div style=\"width:100%\"><span>{}</span>\r\n\
							 </div>\r\n<div>Join Microsoft Teams Meeting</div>\
							 \r\n</body>\r\n</html>",
							"_".repeat(80)
						),
					},
				}),
			),
		] {
			let mut event = json!({
				"id": Self::id(name), "subject": format!("The {name}"),
				"start": moment(start), "end": moment(end),
			});
			for (field, value) in more.as_object().unwrap() {
				event[field] = value.clone();
			}
			state.insert(event).ok().unwrap();
		}
		state.mails = 0;
		Self {
			state: Arc::new(Mutex::new(state)),
			is_other,
		}
	}

	fn id(name: &str) -> String { format!("AAkALg{name}=") }

	fn ids() -> CalendarMockIds {
		let id = |name: &str| CalendarEventId::parse(&Self::id(name)).unwrap();
		let start = |day: &str| {
			let day = Date::parse(day).unwrap();
			ZonedTime::start_of_day(day, Self::zone()).unwrap().at
		};
		let mut events = ["night", "bell", "mulch", "stock", "idea", "lunch"]
			.map(id)
			.to_vec();
		events.push(id("rain"));
		events.extend(["2027-03-01", "2027-03-03"].map(|day| {
			let id = CalendarState::occurrence_id(&Self::id("class"), day);
			CalendarEventId::parse(&id).unwrap()
		}));
		CalendarMockIds {
			calendar: CalendarId::parse(Self::CALENDAR).unwrap(),
			during: TimeRange::new(start("2027-03-01"), start("2027-03-08"))
				.unwrap(),
			events,
			free: Date::parse("2027-08-02").unwrap(),
			address: Self::ADDRESS.into(),
			invited: id("guest"),
			attended: id("lunch"),
			seen: Self::SEEN.into(),
			unseen: Self::UNSEEN.into(),
		}
	}

	/// The feed of the calendar that is their own, to ask of directly.
	fn feed(&self) -> OutlookCalendarFeed {
		let api = ApiClient::new(
			OutlookCalendar::ID,
			Url::parse(MicrosoftAccount::GRAPH).unwrap(),
			Arc::new(NoAuth),
			MicrosoftReader,
		)
		.with_transport(MockTransport::new(self.clone()).transport())
		.with_header("authorization", MockTransport::CREDENTIAL)
		.with_header("Prefer", r#"IdType="ImmutableId""#);
		OutlookCalendarFeed {
			api: GraphApi { api },
			calendar: None,
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, CalendarState> {
		self.state.lock().unwrap()
	}

	/// A page of `items` as `paging` has it, `$top` being of 10 unless said.
	fn page(parts: &RequestParts, items: Vec<Json>) -> Answered {
		let number = |name: &str, default| match parts.get_param(name) {
			Some(text) => {
				text.parse::<usize>().map_err(|_| GraphRefusal::INVALID)
			}
			None => Ok(default),
		};
		let start = number("$skip", 0)?.min(items.len());
		let most = number("$top", 10)?;
		if !(1..=1_000).contains(&most) {
			return Err(GraphRefusal::INVALID);
		}
		let end = (start + most.min(Self::PAGE)).min(items.len());
		let mut page = json!({ "value": items[start..end] });
		if end < items.len() {
			let next = parts.url().clone().set_param("$skip", end.to_string());
			page["@odata.nextLink"] = next.to_string().into();
		}
		Ok((200, page))
	}

	fn calendar(id: &str) -> Json {
		let is_own = id == Self::CALENDAR;
		json!({
			"id": id,
			"name": if is_own { "Calendar" } else { "Garden" },
			"canEdit": is_own,
			"isDefaultCalendar": is_own,
			"owner": {"name": "Ann Lee", "address": Self::ADDRESS},
		})
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let mut state = self.state();
		let state = &mut *state;
		let path = parts.url().path();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| GraphRefusal::INVALID)
		};
		let method = *parts.method();
		let ["v1.0", path @ ..] = path.as_slice() else {
			return Err(GraphRefusal::NOT_FOUND);
		};
		if let Some(answered) = state.subscriptions.reply(method, path, body) {
			return answered;
		}
		match (method, path) {
			// api/user-list-calendars
			(HttpMethod::Get, ["me", "calendars"]) => {
				let all = [Self::CALENDAR, Self::GARDEN].map(Self::calendar);
				Self::page(parts, all.to_vec())
			}
			// api/calendar-get
			(HttpMethod::Get, ["me", "calendar"]) => {
				Ok((200, Self::calendar(Self::CALENDAR)))
			}
			// api/user-get-mailboxsettings
			(HttpMethod::Get, ["me", "mailboxSettings"]) => Ok((
				200,
				json!({"timeZone": Self::WINDOWS, "dateFormat": "yyyy-MM-dd"}),
			)),
			(HttpMethod::Post, ["me", "calendar", "getSchedule"]) => {
				state.schedules(&json()?)
			}
			// api/event-get, an event wherever it is
			(HttpMethod::Get, ["me", "events", id]) => {
				let event = state.get(id).ok_or(GraphRefusal::NOT_FOUND)?;
				Ok((200, self.show(parts, &event)))
			}
			(HttpMethod::Get, ["me", "calendarView", "delta"]) => {
				self.delta(state, parts)
			}
			(method, ["me", "calendars", calendar, rest @ ..]) => {
				if ![Self::CALENDAR, Self::GARDEN].contains(calendar) {
					return Err(GraphRefusal::NOT_FOUND);
				}
				match (method, rest) {
					(HttpMethod::Get, []) => {
						Ok((200, Self::calendar(calendar)))
					}
					(HttpMethod::Get, ["calendarView" | "events"])
						if *calendar == Self::GARDEN =>
					{
						Self::page(parts, Vec::new())
					}
					(_, _) if *calendar == Self::GARDEN => {
						Err(GraphRefusal::FORBIDDEN)
					}
					_ => self.reply_calendar(state, parts, rest, json),
				}
			}
			_ => Err(GraphRefusal::NOT_FOUND),
		}
	}

	/// What is asked of the calendar that is their own.
	fn reply_calendar(
		&self,
		state: &mut CalendarState,
		parts: &RequestParts,
		path: &[&str],
		json: impl Fn() -> Result<Json, GraphRefusal>,
	) -> Answered {
		match (*parts.method(), path) {
			(HttpMethod::Get, ["calendarView"]) => {
				let bound = |name| {
					parts
						.get_param(name)
						.and_then(Timestamp::parse_rfc3339)
						.ok_or(GraphRefusal::INVALID)
				};
				let mut events = state
					.within(bound("startDateTime")?, bound("endDateTime")?);
				if parts.get_param("$orderby") == Some("start/dateTime") {
					events.sort_by_key(|event| {
						CalendarState::instant(&event["start"])
					});
				}
				let events = events.iter().map(|event| self.show(parts, event));
				Self::page(parts, events.collect())
			}
			(HttpMethod::Get, ["calendarView", "delta"]) => {
				self.delta(state, parts)
			}
			// api/user-list-events, "single instance meetings and series
			// masters"
			(HttpMethod::Get, ["events"]) => {
				let mut events = state.events.clone();
				events.retain(|event| event["type"] != "exception");
				if let Some(filter) = parts.get_param("$filter") {
					for condition in filter.split(" and ") {
						let words = condition.split(' ').collect::<Vec<_>>();
						let ["start/dateTime", operator, time] =
							words.as_slice()
						else {
							return Err(GraphRefusal::INVALID);
						};
						let time =
							Timestamp::parse_rfc3339(time.trim_matches('\''))
								.ok_or(GraphRefusal::INVALID)?;
						events.retain(|event| {
							let start = CalendarState::instant(&event["start"]);
							match *operator {
								"ge" => start.unwrap() >= time,
								_ => start.unwrap() < time,
							}
						});
					}
				}
				let events = events.iter().map(|event| self.show(parts, event));
				Self::page(parts, events.collect())
			}
			// api/user-post-events
			(HttpMethod::Post, ["events"]) => {
				let asked = json()?;
				let known = state.events.iter().find(|event| {
					!asked["transactionId"].is_null()
						&& event["transactionId"] == asked["transactionId"]
				});
				match known {
					// by those who saw it, on no page
					Some(_) if self.is_other => Err(GraphRefusal::new(
						400,
						"ErrorDuplicateTransactionId",
						"Your request can't be completed. The transaction id \
						 has already been used.",
					)),
					Some(known) => Ok((201, self.show(parts, known))),
					None => {
						let made = state.insert(asked)?;
						Ok((201, self.show(parts, &made)))
					}
				}
			}
			(HttpMethod::Get, ["events", id]) => {
				let event = state.get(id).ok_or(GraphRefusal::NOT_FOUND)?;
				Ok((200, self.show(parts, &event)))
			}
			// api/event-update
			(HttpMethod::Patch, ["events", id]) => {
				let event = state.patch(id, &json()?)?;
				Ok((200, self.show(parts, &event)))
			}
			// api/event-delete
			(HttpMethod::Delete, ["events", id]) => {
				state.remove(id)?;
				Ok((204, Json::Null))
			}
			// api/event-accept, -tentativelyaccept and -decline
			(HttpMethod::Post, ["events", id, verb]) => {
				let answer = match *verb {
					"accept" => "accepted",
					"tentativelyAccept" => "tentativelyAccepted",
					"decline" => "declined",
					_ => return Err(GraphRefusal::NOT_FOUND),
				};
				state.answer(id, answer, &json()?)
			}
			_ => Err(GraphRefusal::NOT_FOUND),
		}
	}

	/// `event` as it is answered: its times in UTC, "by default", its body as
	/// is preferred, and what `$select` names.
	fn show(&self, parts: &RequestParts, event: &Json) -> Json {
		let prefer = parts.headers.first_raw("prefer").unwrap();
		let mut event = event.clone();
		let is_days = event["isAllDay"] == true;
		for (end, original) in [
			("start", "originalStartTimeZone"),
			("end", "originalEndTimeZone"),
		] {
			let written = event[end].clone();
			let time = match is_days && self.is_other {
				true => written["dateTime"].as_str().unwrap().to_string(),
				false => ZonedTime::new(
					CalendarState::instant(&written).unwrap(),
					TimeZoneId::utc(),
				)
				.format_local()
				.unwrap(),
			};
			event[original] = written["timeZone"].clone();
			event[end] = json!({
				"dateTime": format!("{time}.0000000"), "timeZone": "UTC",
			});
		}
		let is_text = prefer.contains(r#"outlook.body-content-type="text""#);
		event["body"] = Self::body(&event["body"], is_text);
		if let Some(select) = parts.get_param("$select") {
			let select = select.split(',').collect::<Vec<_>>();
			event.as_object_mut().unwrap().retain(|field, _| {
				field == "id" || select.contains(&field.as_str())
			});
		}
		event
	}

	/// A body as html or as text, whichever it was written as.
	fn body(body: &Json, is_text: bool) -> Json {
		let content = body["content"].as_str().unwrap_or_default();
		let was_text = body["contentType"] == "text";
		let content = match (was_text, is_text) {
			(true, false) => format!(
				"<html><body>{}</body></html>",
				html_ext::escape_xml_text(content).replace('\n', "<br>")
			),
			(false, true) => {
				let lines = content.replace("\r\n", "").replace("<br>", "\r\n");
				let lines = lines.replace("<div", "\r\n<div");
				let mut text = String::new();
				for piece in lines.split('<') {
					text.push_str(match piece.split_once('>') {
						Some((_, words)) => words,
						None => piece,
					});
				}
				html_ext::decode_references(text.trim_start())
			}
			// Outlook ends its lines as Windows does
			(true, true) => format!("{}\r\n", content.replace('\n', "\r\n")),
			(false, false) => content.to_string(),
		};
		json!({
			"contentType": if is_text { "text" } else { "html" },
			"content": content,
		})
	}

	/// api/event-delta and `delta-query-events`. A token holds the days asked
	/// of, from which write and until which, and where the page begins.
	fn delta(&self, state: &CalendarState, parts: &RequestParts) -> Answered {
		for unsupported in
			["$select", "$expand", "$filter", "$orderby", "$search"]
		{
			if parts.get_param(unsupported).is_some() {
				return Err(GraphRefusal::INVALID);
			}
		}
		// 1. where it has got to
		let token = parts
			.get_param("$skiptoken")
			.or_else(|| parts.get_param("$deltatoken"));
		let token = match token {
			Some(token) => token
				.split('.')
				.map(|part| part.parse::<i64>().unwrap())
				.collect::<Vec<_>>(),
			None => {
				let bound = |name| {
					parts
						.get_param(name)
						.and_then(Timestamp::parse_rfc3339)
						.map(|time| time.millis())
						.ok_or(GraphRefusal::INVALID)
				};
				vec![
					bound("startDateTime")?,
					bound("endDateTime")?,
					-1,
					state.log.len() as i64,
					0,
				]
			}
		};
		let [since, until, from, to, start] = token[..] else {
			return Err(GraphRefusal::INVALID);
		};
		let to = match parts.get_param("$deltatoken") {
			Some(_) => state.log.len() as i64,
			None => to,
		};
		let (since, until) =
			(Timestamp::from_millis(since), Timestamp::from_millis(until));
		// 2. every event it is told of, once
		let mut told = match from {
			-1 => state
				.events
				.iter()
				.map(|event| event["id"].as_str().unwrap().to_string())
				.collect::<Vec<_>>(),
			from => state.log[from as usize..to as usize].to_vec(),
		};
		let mut known = HashSet::<String>::default();
		told.retain(|id| known.insert(id.clone()));
		// 3. as what is within the days, else as removed
		let within = state.within(since, until);
		let mut entries = Vec::new();
		for id in told {
			let count = entries.len();
			for event in &within {
				let is_it = event["id"] == *id;
				let is_its = event["seriesMasterId"] == *id;
				if is_it {
					entries.push(self.show(parts, event));
				} else if is_its {
					entries.push(json!({
						"id": event["id"], "type": event["type"],
						"seriesMasterId": id,
						"start": event["start"], "end": event["end"],
					}));
				}
			}
			let is_there = entries.len() > count;
			match state.get(&id) {
				Some(series)
					if is_there && series["type"] == "seriesMaster" =>
				{
					entries.push(self.show(parts, &series));
				}
				_ if !is_there && from != -1 => entries.push(json!({
					"id": id, "@removed": {"reason": "deleted"},
				})),
				_ => {}
			}
		}
		// 4. a page of them
		let most = parts
			.headers
			.first_raw("prefer")
			.and_then(|prefer| prefer.split_once("odata.maxpagesize="))
			.map_or(10, |(_, most)| most.parse::<usize>().unwrap());
		let start = start as usize;
		let end = (start + most.min(Self::PAGE)).min(entries.len());
		let mut page = json!({ "value": entries[start..end] });
		let link = |name: &str, from: i64, end: usize| {
			let (since, until) = (since.millis(), until.millis());
			let path = parts.url().path_string();
			let path = path.trim_start_matches("/v1.0");
			format!(
				"{}{path}?{name}={since}.{until}.{from}.{to}.{end}",
				Self::GRAPH
			)
		};
		match end < entries.len() {
			true => {
				page["@odata.nextLink"] = link("$skiptoken", from, end).into();
			}
			false => {
				page["@odata.deltaLink"] = link("$deltatoken", to, 0).into();
			}
		}
		Ok((200, page))
	}
}

impl CalendarState {
	/// The zones this mock knows, by Windows' names.
	fn zone(name: &str) -> Option<TimeZoneId> {
		let zone = match name {
			OutlookCalendarMock::WINDOWS => OutlookCalendarMock::ZONE,
			"Eastern Standard Time" => "America/New_York",
			"UTC" => "UTC",
			_ => return None,
		};
		TimeZoneId::parse(zone).ok()
	}

	fn time(moment: &Json) -> Option<ZonedTime> {
		ZonedTime::from_local(
			moment["dateTime"].as_str()?,
			Self::zone(moment["timeZone"].as_str()?)?,
		)
		.ok()
	}

	fn instant(moment: &Json) -> Option<Timestamp> {
		Self::time(moment).map(|time| time.at)
	}

	fn occurrence_id(series: &str, day: &str) -> String {
		format!("{series}.{day}")
	}

	/// Keep `event` in place of what had its id, as Graph fills it in.
	fn keep(&mut self, mut event: Json) -> Result<Json, GraphRefusal> {
		// 1. two times in zones there are
		let (Some(start), Some(end)) =
			(Self::time(&event["start"]), Self::time(&event["end"]))
		else {
			return Err(GraphRefusal::INVALID);
		};
		// "start and endtime must be set to midnight and be in the same time
		// zone"
		let is_midnight = |time: &ZonedTime| {
			time.format_local().unwrap().ends_with("T00:00:00")
		};
		let is_days = is_midnight(&start)
			&& is_midnight(&end)
			&& start.zone == end.zone
			&& start.at < end.at;
		if end.at < start.at || (event["isAllDay"] == true && !is_days) {
			return Err(GraphRefusal::INVALID);
		}
		// 2. its people, each with a name and an answer
		for attendee in event["attendees"].as_array_mut().into_iter().flatten()
		{
			let address = attendee["emailAddress"]["address"].clone();
			if !address.is_string() {
				return Err(GraphRefusal::INVALID);
			}
			if attendee["emailAddress"]["name"].is_null() {
				attendee["emailAddress"]["name"] = address;
			}
			if attendee["status"].is_null() {
				attendee["status"] = json!({
					"response": "none", "time": "0001-01-01T00:00:00Z",
				});
			}
		}
		// 3. its rule, "startDate must be the same value as the start property"
		if !event["recurrence"].is_null() {
			let rule = &mut event["recurrence"];
			let first = start.date().unwrap().to_string();
			if rule["range"]["startDate"] != *first
				|| Self::rule(rule).is_none()
			{
				return Err(GraphRefusal::INVALID);
			}
			for (part, field, value) in [
				("pattern", "month", json!(0)),
				("pattern", "dayOfMonth", json!(0)),
				("pattern", "firstDayOfWeek", json!("sunday")),
				("pattern", "index", json!("first")),
				("range", "endDate", json!("0001-01-01")),
				("range", "numberOfOccurrences", json!(0)),
			] {
				if rule[part][field].is_null() {
					rule[part][field] = value;
				}
			}
			event["type"] = "seriesMaster".into();
		}
		// 4. at a new version
		let id = event["id"].as_str().unwrap().to_string();
		self.log.push(id.clone());
		event["changeKey"] = format!("ZlnW{:04}==", self.log.len()).into();
		self.tell(&event);
		self.events.retain(|known| known["id"] != *id);
		self.events.push(event.clone());
		Ok(event)
	}

	/// Write to the people of `event` where they are this person's to write to.
	fn tell(&mut self, event: &Json) {
		let has_people = event["attendees"]
			.as_array()
			.is_some_and(|all| !all.is_empty());
		if has_people && event["isOrganizer"] == true {
			self.mails += 1;
		}
	}

	/// api/resources/recurrencepattern, "Any property that you include that
	/// does not have a supported value would result in an error"
	fn supported(rule: &Json) -> Result<(), GraphRefusal> {
		let is_within = |part: &str, name: &str, most: u64| {
			rule[part][name]
				.as_u64()
				.is_none_or(|value| (1..=most).contains(&value))
		};
		match is_within("pattern", "month", 12)
			&& is_within("pattern", "dayOfMonth", 31)
			&& is_within("range", "numberOfOccurrences", u64::MAX)
		{
			true => Ok(()),
			false => Err(GraphRefusal::INVALID),
		}
	}

	fn insert(&mut self, asked: Json) -> Result<Json, GraphRefusal> {
		Self::supported(&asked["recurrence"])?;
		let id = OutlookCalendarMock::id(&format!("{:04}", self.log.len()));
		let mut event = json!({
			"id": id,
			"iCalUId": format!("040000008200E{:04}", self.log.len()),
			"type": "singleInstance",
			"seriesMasterId": null,
			"isAllDay": false,
			"isCancelled": false,
			"isOrganizer": true,
			"isOnlineMeeting": false,
			"onlineMeeting": null,
			"onlineMeetingUrl": null,
			"showAs": "busy",
			"recurrence": null,
			"attendees": [],
			"location": {"displayName": ""},
			"body": {"contentType": "html", "content": ""},
			"responseStatus": {
				"response": "organizer", "time": "0001-01-01T00:00:00Z",
			},
		});
		for (field, value) in asked.as_object().ok_or(GraphRefusal::INVALID)? {
			event[field] = value.clone();
		}
		self.keep(event)
	}

	/// An occurrence that changes becomes an exception to its series.
	fn patch(&mut self, id: &str, body: &Json) -> Answer {
		let mut event = self.get(id).ok_or(GraphRefusal::NOT_FOUND)?;
		for (field, value) in body.as_object().ok_or(GraphRefusal::INVALID)? {
			// api/event-update lists what may be
			const TAKEN: [&str; 9] = [
				"attendees",
				"body",
				"end",
				"isAllDay",
				"location",
				"recurrence",
				"showAs",
				"start",
				"subject",
			];
			if !TAKEN.contains(&field.as_str()) {
				return Err(GraphRefusal::INVALID);
			}
			if field == "recurrence" {
				Self::supported(value)?;
			}
			event[field] = value.clone();
		}
		if event["type"] == "occurrence" {
			event["type"] = "exception".into();
		}
		self.keep(event)
	}

	fn remove(&mut self, id: &str) -> Result<(), GraphRefusal> {
		let event = self.get(id).ok_or(GraphRefusal::NOT_FOUND)?;
		self.log.push(id.to_string());
		self.tell(&event);
		self.events
			.retain(|known| known["id"] != id && known["seriesMasterId"] != id);
		if event["seriesMasterId"].is_string() {
			self.gone.push(id.to_string());
		}
		Ok(())
	}

	/// The answer is of the event, the attendee it is of saying nothing:
	/// assumed.
	fn answer(&mut self, id: &str, answer: &str, body: &Json) -> Answered {
		let mut event = self.get(id).ok_or(GraphRefusal::NOT_FOUND)?;
		if event["isOrganizer"] == true {
			return Err(GraphRefusal::new(
				400,
				"ErrorInvalidRequest",
				"Your request can't be completed. You can't respond to this \
				 meeting because you're the meeting organizer.",
			));
		}
		event["responseStatus"] = json!({
			"response": answer, "time": "2027-03-01T09:00:00Z",
		});
		self.keep(event)?;
		// "Default is true"
		if body["sendResponse"] != false {
			self.mails += 1;
		}
		Ok((202, Json::Null))
	}

	/// One stored, else an occurrence of one.
	fn get(&self, id: &str) -> Option<Json> {
		let stored = self.events.iter().find(|event| event["id"] == id);
		if let Some(stored) = stored {
			return stored.clone().xsome();
		}
		let (series, _) = id.rsplit_once('.')?;
		let series = self.events.iter().find(|event| event["id"] == series)?;
		self.occurrences(series)
			.into_iter()
			.find(|event| event["id"] == id)
	}

	/// The rule api/resources/recurrencepattern and -recurrencerange have,
	/// `None` where what its kind requires is not there.
	fn rule(json: &Json) -> Option<Recurrence> {
		let (pattern, range) = (&json["pattern"], &json["range"]);
		let number = |name: &str| pattern[name].as_u64().map(|at| at as u8);
		let days = || {
			pattern["daysOfWeek"]
				.as_array()?
				.iter()
				.map(|name| {
					let name = name.as_str()?.to_lowercase();
					Weekday::ALL
						.into_iter()
						.find(|day| format!("{day:?}").to_lowercase() == name)
				})
				.collect::<Option<Vec<_>>>()
		};
		let week = || {
			Some(match pattern["index"].as_str()? {
				"first" => WeekOfMonth::First,
				"second" => WeekOfMonth::Second,
				"third" => WeekOfMonth::Third,
				"fourth" => WeekOfMonth::Fourth,
				"last" => WeekOfMonth::Last,
				_ => return None,
			})
		};
		let frequency = match pattern["type"].as_str()? {
			"daily" => Frequency::Daily,
			"weekly" => {
				pattern["firstDayOfWeek"].as_str()?;
				Frequency::Weekly { days: days()? }
			}
			"absoluteMonthly" => Frequency::MonthlyOnDay {
				day: number("dayOfMonth")?,
			},
			"relativeMonthly" => Frequency::MonthlyOnWeekday {
				week: week()?,
				day: *days()?.first()?,
			},
			"absoluteYearly" => Frequency::YearlyOnDay {
				month: number("month")?,
				day: number("dayOfMonth")?,
			},
			"relativeYearly" => Frequency::YearlyOnWeekday {
				month: number("month")?,
				week: week()?,
				day: *days()?.first()?,
			},
			_ => return None,
		};
		let ends = match range["type"].as_str()? {
			"noEnd" => RecurrenceEnd::Never,
			"endDate" => {
				RecurrenceEnd::On(Date::parse(range["endDate"].as_str()?).ok()?)
			}
			"numbered" => RecurrenceEnd::After {
				occurrences: range["numberOfOccurrences"].as_u64()? as u32,
			},
			_ => return None,
		};
		Recurrence {
			frequency,
			interval: pattern["interval"].as_u64()? as u32,
			ends,
		}
		.xsome()
	}

	/// Each occurrence of a series that is still as its rule has it.
	fn occurrences(&self, series: &Json) -> Vec<Json> {
		let Some(rule) = Self::rule(&series["recurrence"]) else {
			return Vec::new();
		};
		let id = series["id"].as_str().unwrap();
		let time = |end: &str| Self::time(&series[end]).unwrap();
		let first = time("start").date().unwrap();
		let last = Date::parse(OutlookCalendarMock::LAST).unwrap();
		MockSeries::days(&rule, first, last)
			.into_iter()
			.map(|day| {
				// by the clock of its zone
				let moment = |end: &str| {
					let time = time(end);
					let over = first.days_until(time.date().unwrap());
					let local = time.format_local().unwrap();
					let (_, clock) = local.split_once('T').unwrap();
					json!({
						"dateTime": format!("{}T{clock}", day.add_days(over)),
						"timeZone": series[end]["timeZone"],
					})
				};
				let mut event = series.clone();
				event["id"] = Self::occurrence_id(id, &day.to_string()).into();
				event["type"] = "occurrence".into();
				event["seriesMasterId"] = id.into();
				event["recurrence"] = Json::Null;
				event["start"] = moment("start");
				event["end"] = moment("end");
				event
			})
			.filter(|event| {
				let id = event["id"].as_str().unwrap();
				!self.gone.iter().any(|gone| gone == id)
					&& !self.events.iter().any(|one| one["id"] == *id)
			})
			.collect()
	}

	/// The "occurrences, exceptions, and single instances" touching a time, one
	/// that only meets either end among them: assumed.
	fn within(&self, since: Timestamp, until: Timestamp) -> Vec<Json> {
		self.events
			.iter()
			.flat_map(|event| match event["type"] == "seriesMaster" {
				true => self.occurrences(event),
				false => vec![event.clone()],
			})
			.filter(|event| {
				Self::instant(&event["start"]).unwrap() <= until
					&& Self::instant(&event["end"]).unwrap() >= since
			})
			.collect()
	}

	/// api/calendar-getschedule, within the limits of
	/// `outlook-get-free-busy-schedule`.
	fn schedules(&self, asked: &Json) -> Answered {
		let bound = |name: &str| {
			Self::instant(&asked[name]).ok_or(GraphRefusal::INVALID)
		};
		let (since, until) = (bound("startTime")?, bound("endTime")?);
		let addresses =
			asked["schedules"].as_array().ok_or(GraphRefusal::INVALID)?;
		let days = (until.millis() - since.millis()) / (24 * 60 * 60 * 1_000);
		if addresses.len() > 20 || days >= 62 || until <= since {
			return Err(GraphRefusal::INVALID);
		}
		let item = |status: &str, start: Timestamp, end: Timestamp| {
			let moment = |time| {
				let time = ZonedTime::new(time, TimeZoneId::utc());
				let time = time.format_local().unwrap();
				json!({
					"dateTime": format!("{time}.0000000"), "timeZone": "UTC",
				})
			};
			json!({
				"status": status, "start": moment(start), "end": moment(end),
			})
		};
		let schedules = addresses.iter().map(|address| {
			let known = address.as_str().unwrap().to_lowercase();
			let items = match known.as_str() {
				OutlookCalendarMock::SEEN => {
					let hour = |hour: u8| {
						let time = format!("2027-03-01T{hour:02}:00:00Z");
						Timestamp::parse_rfc3339(&time).unwrap()
					};
					// capitalized as the example of
					// `outlook-get-free-busy-schedule` has them
					[
						("Busy", 4),
						("Tentative", 5),
						("Free", 6),
						("WorkingElsewhere", 7),
						("oof", 9),
					]
					.into_iter()
					.map(|(status, from)| (status, hour(from), hour(from + 1)))
					.filter(|(_, start, end)| *end > since && *start < until)
					.map(|(status, start, end)| item(status, start, end))
					.collect::<Vec<_>>()
				}
				OutlookCalendarMock::ADDRESS => Vec::new(),
				// "it returns a single schedule item and indicates the error",
				// the code assumed
				_ => {
					return json!({
						"scheduleId": address,
						"scheduleItems": [],
						"error": {
							"message": "Unable to resolve e-mail address.",
							"responseCode": "ErrorMailRecipientNotFound",
						},
					});
				}
			};
			json!({"scheduleId": address, "scheduleItems": items})
		});
		Ok((200, json!({ "value": schedules.collect::<Vec<_>>() })))
	}
}

type Answer = Result<Json, GraphRefusal>;

impl VendorMock for OutlookCalendarMock {
	fn install(&self, app: &mut App) { app.add_plugins(MicrosoftPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			let body = body.into_bytes().await?;
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body.into()),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			// every id is asked to be one that does not change
			parts
				.headers
				.first_raw("prefer")
				.unwrap()
				.contains(r#"IdType="ImmutableId""#)
				.xpect_true();
			match this.reply(&parts, &body) {
				Ok((status, Json::Null)) => {
					Response::from_status(StatusCode::new(status)).xok()
				}
				Ok((status, body)) => Response::with_json(&body)?
					.with_status(StatusCode::new(status))
					.xok(),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		GraphRefusal::answer(request, refusal)
	}

	/// Tomorrow, which is within any days watched.
	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let last = state.events.last().unwrap()["id"].clone();
		let last = last.as_str().unwrap();
		match event {
			MockEvent::Arrives { .. } => {
				let moment = |hours: i64| {
					let time = Timestamp::now().millis() + hours * 3_600_000;
					let time = ZonedTime::new(
						Timestamp::from_millis(time),
						TimeZoneId::utc(),
					);
					json!({
						"dateTime": time.format_local().unwrap(),
						"timeZone": "UTC",
					})
				};
				state
					.insert(json!({
						"subject": "Another",
						"start": moment(24), "end": moment(25),
					}))
					.map(drop)
			}
			MockEvent::Changes { .. } => {
				state.patch(last, &json!({"subject": "Renamed"})).map(drop)
			}
			MockEvent::Vanishes { .. } => state.remove(last),
		}
		.unwrap();
	}
}

/// Run `test` with the calendars, their account and their tag declaring `tag`
/// too.
async fn with_scene<Fut>(
	mock: &OutlookCalendarMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"/>
<Router>
	<OutlookCalendar account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

async fn conforms_as(is_other: bool) {
	let mock = OutlookCalendarMock::new(is_other);
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = OutlookCalendarMock::ids();
		Calendars::run(calendars, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() { conforms_as(false).await; }

#[beet::test(timeout_ms = 30_000)]
async fn conforms_where_no_page_says() { conforms_as(true).await; }

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let watch = r#"watch=["calendar-events"]"#;
	let mock = OutlookCalendarMock::new(false);
	with_scene(&mock, watch, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// The day at `hour`, by the clock of the mailbox.
fn time(day: &str, hour: u8) -> ZonedTime {
	let local = format!("{day}T{hour:02}:00:00");
	ZonedTime::from_local(&local, OutlookCalendarMock::zone()).unwrap()
}

/// What changed, each as its event's id and whether it is still there, and
/// where to go on from.
async fn told(
	feed: &OutlookCalendarFeed,
	from: ChangeCursor,
) -> (Vec<(String, bool)>, ChangeCursor) {
	let ChangePoll::Changes {
		changes, cursor, ..
	} = feed.poll(from).await.unwrap()
	else {
		panic!("it did not lapse");
	};
	let own = format!("{}:", OutlookCalendarMock::CALENDAR);
	let id = |item: SmolStr| item.strip_prefix(&own).unwrap().to_string();
	let changes = changes.into_iter().map(|change| match change.event {
		ChangeEvent::Changed { item, .. } => (id(item), true),
		ChangeEvent::Removed { item } => (id(item), false),
		event => panic!("{event:?} is not told"),
	});
	(changes.collect(), cursor)
}

/// A series is one however many of its occurrences are told, and an event only
/// moved out of the days asked of is not removed.
#[beet::test]
async fn tells_what_changes() {
	let mock = OutlookCalendarMock::new(false);
	let feed = mock.feed();
	let from = feed.start().await.unwrap();
	// 1. a series and a single one, about now
	let day = ZonedTime::new(Timestamp::now(), TimeZoneId::utc());
	let day = day.date().unwrap().add_days(2);
	let moment = |day: &str, hour: u8| {
		json!({
			"dateTime": format!("{day}T{hour:02}:00:00"), "timeZone": "UTC",
		})
	};
	let insert = |recurrence: Json| {
		let day = day.to_string();
		let made = mock.state().insert(json!({
			"subject": "Watering",
			"start": moment(&day, 1),
			"end": moment(&day, 2),
			"recurrence": recurrence,
		}));
		made.ok().unwrap()["id"].as_str().unwrap().to_string()
	};
	let series = insert(json!({
		"pattern": {"type": "daily", "interval": 1},
		"range": {
			"type": "numbered", "startDate": day.to_string(),
			"numberOfOccurrences": 5,
		},
	}));
	let single = insert(Json::Null);
	let (changes, from) = told(&feed, from).await;
	changes.xpect_eq(vec![(series.clone(), true), (single.clone(), true)]);
	// 2. one of its occurrences is renamed, and the single one put off
	let third =
		CalendarState::occurrence_id(&series, &day.add_days(2).to_string());
	let patch = |id: &str, body: Json| {
		mock.state().patch(id, &body).ok().unwrap();
	};
	patch(&third, json!({"subject": "Feeding"}));
	patch(
		&single,
		json!({
			"start": moment("2040-01-02", 1), "end": moment("2040-01-02", 2),
		}),
	);
	let (changes, from) = told(&feed, from).await;
	changes.xpect_eq(vec![(series.clone(), true), (single.clone(), true)]);
	// 3. and is removed
	mock.state().remove(&single).ok().unwrap();
	let (changes, _) = told(&feed, from).await;
	changes.xpect_eq(vec![(single, false)]);
}

/// A query grown old is begun anew, and what it had yet to tell is told.
#[beet::test]
async fn begins_anew() {
	let mock = OutlookCalendarMock::new(false);
	let feed = mock.feed();
	let from = feed.start().await.unwrap();
	let parse = |cursor: &ChangeCursor| {
		serde_json::from_str::<Json>(cursor.as_str()).unwrap()
	};
	let mut old = parse(&from);
	let begun = old["begun"].as_i64().unwrap();
	old["begun"] = (begun - 40 * 24 * 60 * 60 * 1_000).into();
	mock.happen(MockEvent::Arrives {
		resource: OutlookCalendarFeed::RESOURCE.into(),
	});
	let (changes, from) = told(&feed, ChangeCursor::new(old.to_string())).await;
	changes.len().xpect_eq(1);
	(parse(&from)["begun"].as_i64().unwrap() >= begun).xpect_true();
	told(&feed, from).await.0.xpect_empty();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_hook_conforms() {
	let watch = r#"watch=["calendar-events"]"#;
	let mock = OutlookCalendarMock::new(false);
	let subscribed = mock.clone();
	with_scene(&mock, watch, |scene| async move {
		let hook = scene.hook().await?;
		let register = || {
			let base = Url::parse("https://us.example.com").unwrap();
			hook.register(base)
		};
		register().await?.lapses.is_some().xpect_true();
		let subscription = subscribed.state().subscriptions.open[0].clone();
		subscription["resource"]
			.clone()
			.xpect_eq(json!("me/events"));
		subscription["changeType"]
			.clone()
			.xpect_eq(json!("created,updated,deleted"));
		// as `change-notifications-delivery-webhooks` has it
		let url = subscription["notificationUrl"].as_str().unwrap();
		let delivery = json!({"value": [{
			"subscriptionId": subscription["id"],
			"clientState": subscription["clientState"],
			"changeType": "updated",
			"resource": "Users/1/Events/AAkALg",
			"resourceData": {"id": "AAkALg"},
		}]});
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: Request::post(url).with_json_body(&delivery)?,
				old: None,
			})
			.await?;
		hook.unregister().await?.xpect_true();
		subscribed.state().subscriptions.open.len().xpect_eq(0);
		OK
	})
	.await;
}

/// Nothing is silent where people are invited, but for an answer to them.
#[beet::test(timeout_ms = 30_000)]
async fn refuses_to_be_silent() {
	let mock = OutlookCalendarMock::new(false);
	let mailed = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let handle = scene.handle::<Calendars>().await?;
		let ids = OutlookCalendarMock::ids();
		let calendar = || ids.calendar.clone();
		let title = || EventUpdate {
			title: Some("Longer".into()),
			..default()
		};
		let update = |id: &CalendarEventId, notice| {
			handle.update(calendar(), id.clone(), title(), None, notice)
		};
		// 1. their own, with somebody invited
		update(&ids.attended, Notice::Silent)
			.await
			.unwrap_err()
			.to_string()
			.as_str()
			.xpect_contains("isDraft");
		handle
			.remove(calendar(), ids.attended.clone(), None, Notice::Silent)
			.await
			.unwrap_err()
			.to_string()
			.as_str()
			.xpect_contains("isDraft");
		mailed.state().mails.xpect_eq(0);
		update(&ids.attended, Notice::Send).await?;
		mailed.state().mails.xpect_eq(1);
		// 2. with nobody
		let alone = CalendarEventId::parse(&OutlookCalendarMock::id("mulch"))?;
		update(&alone, Notice::Silent)
			.await?
			.title
			.as_str()
			.xpect_eq("Longer");
		handle
			.remove(calendar(), alone, None, Notice::Silent)
			.await?;
		// 3. somebody else's
		handle
			.respond(
				calendar(),
				ids.invited.clone(),
				AttendeeResponse::Declined,
				Notice::Silent,
			)
			.await?;
		mailed.state().mails.xpect_eq(1);
		OK
	})
	.await;
}

/// How to join is no part of what an event says, and stays when that changes.
#[beet::test(timeout_ms = 30_000)]
async fn keeps_a_meeting_online() {
	let mock = OutlookCalendarMock::new(false);
	let written = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let handle = scene.handle::<Calendars>().await?;
		let calendar = OutlookCalendarMock::ids().calendar;
		let id = OutlookCalendarMock::id("call");
		let event = CalendarEventId::parse(&id)?;
		let found = handle.event(calendar.clone(), event.clone()).await?;
		let found = found.unwrap();
		found.description.as_str().xpect_eq("Does this work?");
		found
			.join_url
			.unwrap()
			.to_string()
			.as_str()
			.xpect_eq("https://teams.example.com/l/meetup-join/1");
		let update = EventUpdate {
			description: Some("Bring <tea>\n& cake".into()),
			..default()
		};
		handle
			.update(calendar, event, update, None, Notice::Send)
			.await?
			.description
			.as_str()
			.xpect_eq("Bring <tea>\n& cake");
		let body = written.state().get(&id).unwrap()["body"].clone();
		body["content"]
			.as_str()
			.unwrap()
			.xpect_contains("Bring &lt;tea&gt;<br>&amp; cake<div style")
			.xpect_contains("Join Microsoft Teams Meeting");
		OK
	})
	.await;
}

/// A series put off begins later, on the days it is on.
#[beet::test(timeout_ms = 30_000)]
async fn moves_a_series() {
	let mock = OutlookCalendarMock::new(false);
	let written = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let handle = scene.handle::<Calendars>().await?;
		let calendar = OutlookCalendarMock::ids().calendar;
		let id = OutlookCalendarMock::id("class");
		let span =
			TimeSpan::new(time("2027-05-03", 14), time("2027-05-03", 15))?;
		let update = EventUpdate {
			span: Some(EventSpan::Times(span.clone())),
			..default()
		};
		let event = CalendarEventId::parse(&id)?;
		handle
			.update(calendar, event, update, None, Notice::Send)
			.await?
			.span
			.xpect_eq(EventSpan::Times(span));
		let state = written.state();
		let series = state.get(&id).unwrap();
		series["recurrence"]["range"]["startDate"]
			.clone()
			.xpect_eq(json!("2027-05-03"));
		state
			.occurrences(&series)
			.iter()
			.map(|event| event["start"]["dateTime"].as_str().unwrap())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"2027-05-03T14:00:00",
				"2027-05-05T14:00:00",
				"2027-05-10T14:00:00",
				"2027-05-12T14:00:00",
			]);
		OK
	})
	.await;
}

/// Twenty people and two months at a time, each answered in their place.
#[beet::test(timeout_ms = 30_000)]
async fn asks_of_many_for_long() {
	let mock = OutlookCalendarMock::new(false);
	with_scene(&mock, "", |scene| async move {
		let handle = scene.handle::<Calendars>().await?;
		let mut addresses = (0..24)
			.map(|index| SmolStr::from(format!("person{index}@example.com")))
			.collect::<Vec<_>>();
		addresses.push("Robin@example.com".into());
		let during =
			TimeRange::new(time("2027-01-01", 0).at, time("2027-06-01", 0).at)?;
		let found = handle.busy_of(addresses.clone(), during).await?;
		found
			.iter()
			.map(|one| one.address.clone())
			.collect::<Vec<_>>()
			.xpect_eq(addresses);
		let (robin, others) = found.split_last().unwrap();
		others.iter().all(|one| one.busy.is_none()).xpect_true();
		// the two that meet are one, and neither free nor elsewhere is busy
		let times = &robin.busy.as_ref().unwrap().times;
		times.len().xpect_eq(2);
		times[0].until.xpect_eq(
			Timestamp::parse_rfc3339("2027-03-01T06:00:00Z").unwrap(),
		);
		OK
	})
	.await;
}
