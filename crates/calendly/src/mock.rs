//! [`MockCalendly`], one person at Calendly, and the suites run over it.
//!
//! Written from Calendly's own
//! [schema](https://developer.calendly.com/openapi/calendly-api.yaml), and from
//! its guides to
//! [booking](https://developer.calendly.com/docs/scheduling-api/schedule-events-with-ai-agents),
//! [rate limits](https://developer.calendly.com/api-docs/overview/rate-limits)
//! and [webhooks](https://developer.calendly.com/docs/webhooks/overview).
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const HOST: &str = "HOSTAAAA";
const COLLEAGUE: &str = "HOSTBBBB";
const ORGANIZATION: &str = "ORGAAAA";
/// Held for one, somewhere of the host's.
const INTRO: &str = "INTRO";
/// Held for several together.
const CLASS: &str = "CLASS";
/// Held by phone, whose number it asks for.
const CALL: &str = "CALL";
/// A choice of its own to make first.
const SURVEY: &str = "SURVEY";
/// Whoever of the team is free.
const TEAM: &str = "TEAM";
/// How many meetings make three pages of twenty.
const MANY: usize = 45;
/// One of the meetings of March, for each thing that is told of one.
const CANCELED: usize = 4;
const ABSENT: usize = 5;
const PAID: usize = 6;
const SHARED: usize = 7;
/// The one of the first of April.
const APRIL: usize = MANY + 1;

/// A clone is the same person.
#[derive(Clone)]
struct MockCalendly(Arc<Mutex<MockDesk>>);

struct MockDesk {
	meetings: Vec<MockMeeting>,
	/// Each subscription as it was asked for, under its id.
	webhooks: Vec<(String, Json)>,
	made: usize,
}

#[derive(Clone)]
struct MockMeeting {
	id: String,
	kind: MockKind,
	host: &'static str,
	start: Timestamp,
	is_canceled: bool,
	reason: Json,
	invitees: Vec<MockInvitee>,
	updated: Timestamp,
}

#[derive(Clone)]
struct MockInvitee {
	id: String,
	name: String,
	email: String,
	phone: Json,
	answers: Json,
	payment: Json,
	is_absent: bool,
	is_canceled: bool,
	updated: Timestamp,
}

/// An event type.
#[derive(Clone, Copy)]
struct MockKind {
	id: &'static str,
	minutes: i64,
	/// How many share a meeting.
	limit: usize,
	/// The hours of a day it may start at.
	hours: &'static [u32],
}

/// The status, title and message of a refusal, and the field it is of.
struct Refused(StatusCode, &'static str, &'static str, Option<&'static str>);

type Answer = std::result::Result<(StatusCode, Json), Refused>;

impl Refused {
	const MISSING: Self = Self(
		StatusCode::NOT_FOUND,
		"Resource Not Found",
		"The server could not find the requested resource.",
		None,
	);

	const fn invalid(field: &'static str) -> Self {
		Self(
			StatusCode::BAD_REQUEST,
			"Invalid Argument",
			"The supplied parameters are invalid.",
			Some(field),
		)
	}

	const fn argument(message: &'static str) -> Self {
		Self(StatusCode::BAD_REQUEST, "Invalid Argument", message, None)
	}

	const fn denied(message: &'static str) -> Self {
		Self(StatusCode::FORBIDDEN, "Permission Denied", message, None)
	}

	fn body(&self) -> Json {
		let mut body = json!({ "title": self.1, "message": self.2 });
		if let Some(field) = self.3 {
			body["details"] =
				json!([{ "parameter": field, "message": "is invalid" }]);
		}
		body
	}
}

impl MockKind {
	const ALL: [Self; 5] = [
		Self::new(INTRO, 30, 1, &[9, 13]),
		Self::new(CLASS, 60, 5, &[16]),
		Self::new(CALL, 15, 1, &[11]),
		Self::new(SURVEY, 15, 1, &[12]),
		Self::new(TEAM, 45, 1, &[14]),
	];

	const fn new(
		id: &'static str,
		minutes: i64,
		limit: usize,
		hours: &'static [u32],
	) -> Self {
		Self {
			id,
			minutes,
			limit,
			hours,
		}
	}

	fn find(id: &str) -> std::result::Result<Self, Refused> {
		Self::ALL
			.into_iter()
			.find(|kind| kind.id == id)
			.ok_or(Refused::MISSING)
	}

	fn duration(&self) -> Duration {
		Duration::from_secs(self.minutes as u64 * 60)
	}

	fn body(&self) -> Json {
		let question = |name: &str, kind: &str, is_required: bool| {
			json!([{
				"name": name,
				"type": kind,
				"position": 0,
				"enabled": true,
				"required": is_required,
				"answer_choices": [],
				"include_other": false,
			}])
		};
		let (locations, questions) = match self.id {
			INTRO => (
				json!([
					{ "kind": "ask_invitee" },
					{ "kind": "physical", "location": "1 Example Street" },
				]),
				question("Anything to share?", "text", false),
			),
			CALL => (
				json!([{ "kind": "outbound_call" }]),
				question("Your number", "phone_number", true),
			),
			SURVEY => (
				json!([{ "kind": "zoom_conference" }]),
				question("How did you hear of us?", "single_select", true),
			),
			TEAM => (
				json!([{ "kind": "google_conference" }]),
				question("What for?", "string", true),
			),
			_ => (json!(null), json!([])),
		};
		let is_team = self.id == TEAM;
		json!({
			"uri": MockDesk::uri("event_types", self.id),
			"name": self.id.to_lowercase(),
			"active": true,
			"booking_method": "instant",
			"custom_questions": questions,
			"deleted_at": null,
			"duration": self.minutes,
			"duration_options": null,
			"is_paid": false,
			"kind": if self.limit > 1 { "group" } else { "solo" },
			"locations": locations,
			"pooling_type": if is_team { json!("round_robin") } else { json!(null) },
			"profile": {
				"type": if is_team { "Team" } else { "User" },
				"name": "Ada",
				"owner": match is_team {
					true => MockDesk::uri("teams", "TEAMAAAA"),
					false => MockDesk::uri("users", HOST),
				},
			},
			"secret": false,
			"type": "StandardEventType",
		})
	}
}

impl MockMeeting {
	fn end(&self) -> Timestamp { self.start + self.kind.duration() }

	fn active(&self) -> usize {
		self.invitees
			.iter()
			.filter(|invitee| !invitee.is_canceled)
			.count()
	}

	fn body(&self) -> Json {
		json!({
			"uri": MockDesk::uri("scheduled_events", &self.id),
			"name": self.kind.id.to_lowercase(),
			"status": MockDesk::status(self.is_canceled),
			"start_time": MockDesk::time(self.start),
			"end_time": MockDesk::time(self.end()),
			"event_type": MockDesk::uri("event_types", self.kind.id),
			"location": null,
			"invitees_counter": {
				"total": self.invitees.len(),
				"active": self.active(),
				"limit": self.kind.limit,
			},
			"created_at": "2026-12-01T09:00:00.000000Z",
			"updated_at": MockDesk::time(self.updated),
			"event_memberships": [{
				"user": MockDesk::uri("users", self.host),
				"user_email": "ada@example.com",
				"user_name": "Ada",
			}],
			"event_guests": [],
			"calendar_event": null,
		})
	}

	fn place(&self, invitee: &MockInvitee) -> Json {
		let uri = MockDesk::uri("scheduled_events", &self.id);
		json!({
			"uri": format!("{uri}/invitees/{}", invitee.id),
			"email": invitee.email,
			"first_name": null,
			"last_name": null,
			"name": invitee.name,
			"status": MockDesk::status(invitee.is_canceled),
			"questions_and_answers": invitee.answers,
			"timezone": "Australia/Sydney",
			"event": uri,
			"created_at": "2026-12-01T09:00:00.000000Z",
			"updated_at": MockDesk::time(invitee.updated),
			"text_reminder_number": invitee.phone,
			"rescheduled": false,
			"old_invitee": null,
			"new_invitee": null,
			"payment": invitee.payment,
			"no_show": match invitee.is_absent {
				true => json!({
					"uri": MockDesk::uri("invitee_no_shows", &invitee.id),
					"created_at": MockDesk::time(invitee.updated),
				}),
				false => json!(null),
			},
		})
	}
}

impl Default for MockCalendly {
	/// A calendar with a meeting for every state one may be in.
	fn default() -> Self {
		let meetings = (1..=APRIL)
			.map(|index| {
				let (month, day) = match index {
					APRIL => (4, 1),
					_ => (3, index as u32 % 31 + 1),
				};
				let hour = if index < 31 { 9 } else { 13 };
				let kind = match index {
					SHARED => CLASS,
					_ => INTRO,
				};
				let is_canceled = index == CANCELED;
				let invitee = |place: usize| MockInvitee {
					id: format!("I{index}-{place}"),
					name: format!("Guest {index} of {place}"),
					email: format!("guest{index}.{place}@example.com"),
					phone: json!("+61255501234"),
					answers: json!([]),
					payment: match index {
						PAID => json!({
							"external_id": "ch_AAAA",
							"provider": "stripe",
							"amount": "12.5",
							"currency": "AUD",
							"terms": null,
							"successful": true,
						}),
						_ => json!(null),
					},
					is_absent: index == ABSENT,
					is_canceled,
					updated: MockDesk::long_ago(),
				};
				let places = if index == SHARED { 2 } else { 1 };
				MockMeeting {
					id: format!("E{index}"),
					kind: MockKind::find(kind).ok().unwrap(),
					host: HOST,
					start: MockDesk::at(
						Date::from_civil(2040, month, day).unwrap(),
						hour,
					),
					is_canceled,
					reason: json!(null),
					invitees: (1..=places).map(invitee).collect(),
					updated: MockDesk::long_ago(),
				}
			})
			.collect();
		Self(Arc::new(Mutex::new(MockDesk {
			meetings,
			webhooks: Vec::new(),
			made: 0,
		})))
	}
}

impl MockCalendly {
	fn desk(&self) -> MutexGuard<'_, MockDesk> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(status: StatusCode, body: &Json) -> Response {
		match body {
			Json::Null => Response::from_status(status),
			body => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
		}
	}

	fn refusal(refused: &Refused) -> Response {
		Self::respond(refused.0, &refused.body())
	}
}

impl MockDesk {
	fn zone() -> TimeZoneId { TimeZoneId::parse("Australia/Sydney").unwrap() }

	fn long_ago() -> Timestamp {
		Timestamp::parse_rfc3339("2026-12-01T09:00:00Z").unwrap()
	}

	/// An hour of a day where the host is.
	fn at(day: Date, hour: u32) -> Timestamp {
		ZonedTime::from_local(&format!("{day}T{hour:02}:00"), Self::zone())
			.unwrap()
			.at
	}

	fn uri(kind: &str, id: &str) -> String {
		format!("{}/{kind}/{id}", CalendlyAccount::BASE)
	}

	fn time(time: Timestamp) -> String { time.format_iso8601().to_string() }

	fn status(is_canceled: bool) -> &'static str {
		match is_canceled {
			true => "canceled",
			false => "active",
		}
	}

	/// The id a whole address names, which is all Calendly takes in a query or
	/// a body.
	fn named<'a>(kind: &str, uri: &'a str) -> Option<&'a str> {
		uri.strip_prefix(CalendlyAccount::BASE)?
			.strip_prefix('/')?
			.strip_prefix(kind)?
			.strip_prefix('/')
	}

	fn need<'a>(
		parts: &'a RequestParts,
		name: &'static str,
	) -> std::result::Result<&'a str, Refused> {
		parts.get_param(name).ok_or(Refused::invalid(name))
	}

	fn need_time(
		parts: &RequestParts,
		name: &'static str,
	) -> std::result::Result<Timestamp, Refused> {
		Timestamp::parse_rfc3339(Self::need(parts, name)?)
			.ok_or(Refused::invalid(name))
	}

	/// One page, its token where the next starts.
	fn page(parts: &RequestParts, items: Vec<Json>) -> Answer {
		let count = match parts.get_param("count") {
			Some(count) => count
				.parse::<usize>()
				.ok()
				.filter(|count| (1..=100).contains(count))
				.ok_or(Refused::invalid("count"))?,
			None => 20,
		};
		let first = match parts.get_param("page_token") {
			Some(token) => token
				.strip_prefix("from-")
				.and_then(|first| first.parse::<usize>().ok())
				.ok_or(Refused::invalid("page_token"))?,
			None => 0,
		};
		let next = (first + count < items.len())
			.then(|| format!("from-{}", first + count));
		let collection = items
			.into_iter()
			.skip(first)
			.take(count)
			.collect::<Vec<_>>();
		Ok((
			StatusCode::OK,
			json!({
				"collection": collection,
				"pagination": {
					"count": collection.len(),
					"next_page": null,
					"previous_page": null,
					"next_page_token": next,
					"previous_page_token": null,
				},
			}),
		))
	}

	fn found(resource: Json) -> Answer {
		Ok((StatusCode::OK, json!({ "resource": resource })))
	}

	fn meeting(&self, id: &str) -> std::result::Result<&MockMeeting, Refused> {
		self.meetings
			.iter()
			.find(|meeting| meeting.id == id)
			.ok_or(Refused::MISSING)
	}

	fn is_host(uri: &str) -> bool { Self::named("users", uri) == Some(HOST) }

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		let method = parts.method().clone();
		let path = parts.path().clone();
		let path = path.iter().map(|part| part.as_str()).collect::<Vec<_>>();
		let body = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| Refused::invalid("body"))
		};
		match (method, path.as_slice()) {
			(HttpMethod::Get, ["users", "me"]) => Self::found(json!({
				"uri": Self::uri("users", HOST),
				"name": "Ada",
				"slug": "ada",
				"email": "ada@example.com",
				"scheduling_url": "https://calendly.com/ada",
				"timezone": "Australia/Sydney",
				"current_organization": Self::uri("organizations", ORGANIZATION),
				"resource_type": "User",
				"locale": "en",
			})),
			(HttpMethod::Get, ["event_types"]) => {
				if !Self::is_host(Self::need(parts, "user")?) {
					return Err(Refused::invalid("user"));
				}
				let mut kinds = MockKind::ALL.map(|kind| kind.body()).to_vec();
				// two that cannot be booked by a call, and one put away
				let intro = kinds[0].clone();
				for (id, field, value) in [
					("PAID", "is_paid", json!(true)),
					("POLL", "booking_method", json!("poll")),
					("AWAY", "active", json!(false)),
				] {
					let mut kind = intro.clone();
					kind["uri"] = json!(Self::uri("event_types", id));
					kind[field] = value;
					kinds.push(kind);
				}
				if parts.get_param("active") == Some("true") {
					kinds.retain(|kind| kind["active"] == json!(true));
				}
				Self::page(parts, kinds)
			}
			(HttpMethod::Get, ["event_types", id]) => {
				Self::found(MockKind::find(id)?.body())
			}
			(HttpMethod::Get, ["event_type_available_times"]) => {
				self.times(parts)
			}
			(HttpMethod::Get, ["scheduled_events"]) => self.list(parts),
			(HttpMethod::Get, ["scheduled_events", id]) => {
				Self::found(self.meeting(id)?.body())
			}
			(HttpMethod::Get, ["scheduled_events", id, "invitees"]) => {
				let meeting = self.meeting(id)?;
				let places = meeting
					.invitees
					.iter()
					.map(|invitee| meeting.place(invitee))
					.collect();
				Self::page(parts, places)
			}
			(HttpMethod::Get, ["scheduled_events", id, "invitees", place]) => {
				let meeting = self.meeting(id)?;
				meeting
					.invitees
					.iter()
					.find(|invitee| invitee.id == *place)
					.map(|invitee| Self::found(meeting.place(invitee)))
					.unwrap_or(Err(Refused::MISSING))
			}
			(HttpMethod::Post, ["scheduled_events", id, "cancellation"]) => {
				self.cancel(id, body()?)
			}
			(HttpMethod::Post, ["invitees"]) => self.book(&body()?),
			(HttpMethod::Get, ["webhook_subscriptions"]) => {
				let organization = Self::need(parts, "organization")?;
				let scope = Self::need(parts, "scope")?;
				let user = Self::need(parts, "user")?;
				let held = self
					.webhooks
					.iter()
					.filter(|(_, hook)| {
						hook["organization"] == json!(organization)
							&& hook["scope"] == json!(scope)
							&& hook["user"] == json!(user)
					})
					.map(|(id, hook)| Self::webhook(id, hook))
					.collect();
				Self::page(parts, held)
			}
			(HttpMethod::Post, ["webhook_subscriptions"]) => {
				self.subscribe(body()?)
			}
			(HttpMethod::Delete, ["webhook_subscriptions", id]) => {
				let count = self.webhooks.len();
				self.webhooks.retain(|(held, _)| held != id);
				match self.webhooks.len() < count {
					true => Ok((StatusCode::NO_CONTENT, json!(null))),
					false => Err(Refused::MISSING),
				}
			}
			_ => Err(Refused::MISSING),
		}
	}

	/// Those starting after one time and before another.
	fn list(&self, parts: &RequestParts) -> Answer {
		if !Self::is_host(Self::need(parts, "user")?) {
			return Err(Refused::denied(
				"You do not have permission to access this resource.",
			));
		}
		let after = match parts.get_param("min_start_time") {
			Some(_) => Some(Self::need_time(parts, "min_start_time")?),
			None => None,
		};
		let before = match parts.get_param("max_start_time") {
			Some(_) => Some(Self::need_time(parts, "max_start_time")?),
			None => None,
		};
		let mut held = self
			.meetings
			.iter()
			.filter(|meeting| {
				after.is_none_or(|after| meeting.start > after)
					&& before.is_none_or(|before| meeting.start < before)
			})
			.collect::<Vec<_>>();
		if parts.get_param("sort") == Some("start_time:asc") {
			held.sort_by_key(|meeting| meeting.start);
		}
		Self::page(parts, held.into_iter().map(MockMeeting::body).collect())
	}

	/// How many more a time may be booked by, none where the host is busy.
	fn remaining(&self, kind: &MockKind, start: Timestamp) -> usize {
		let end = start + kind.duration();
		let mut left = kind.limit;
		for meeting in &self.meetings {
			if meeting.is_canceled
				|| meeting.start >= end
				|| start >= meeting.end()
			{
				continue;
			}
			let is_joined =
				meeting.kind.id == kind.id && meeting.start == start;
			left = match is_joined {
				true => left.saturating_sub(meeting.active()),
				false => 0,
			};
		}
		left
	}

	fn times(&self, parts: &RequestParts) -> Answer {
		let kind = Self::named("event_types", Self::need(parts, "event_type")?)
			.ok_or(Refused::invalid("event_type"))?;
		let kind = MockKind::find(kind)?;
		let since = Self::need_time(parts, "start_time")?;
		let until = Self::need_time(parts, "end_time")?;
		if since < Timestamp::now() {
			return Err(Refused::invalid("start_time"));
		}
		let most = Duration::from_secs(31 * 24 * 60 * 60);
		if until <= since || until > since + most {
			return Err(Refused::invalid("end_time"));
		}
		let first = ZonedTime::new(since, Self::zone()).date().unwrap();
		let times = (0..=31)
			.flat_map(|day| {
				kind.hours
					.iter()
					.map(move |hour| Self::at(first.add_days(day), *hour))
			})
			.filter(|start| (since..until).contains(start))
			.map(|start| (start, self.remaining(&kind, start)))
			.filter(|(_, left)| *left > 0)
			.map(|(start, left)| {
				json!({
					"status": "available",
					"invitees_remaining": left,
					"start_time": Self::time(start),
					"scheduling_url": "https://calendly.com/ada/intro",
				})
			})
			.collect::<Vec<_>>();
		// all of them, there being no pages
		Ok((StatusCode::OK, json!({ "collection": times })))
	}

	fn cancel(&mut self, id: &str, body: Json) -> Answer {
		let meeting = self
			.meetings
			.iter_mut()
			.find(|meeting| meeting.id == id)
			.ok_or(Refused::MISSING)?;
		if meeting.is_canceled {
			return Err(Refused::denied("Event is already canceled"));
		}
		if meeting.start < Timestamp::now() {
			return Err(Refused::denied("Event in the past"));
		}
		meeting.is_canceled = true;
		meeting.reason = body["reason"].clone();
		meeting.updated = Timestamp::now();
		for invitee in &mut meeting.invitees {
			invitee.is_canceled = true;
			invitee.updated = Timestamp::now();
		}
		Ok((
			StatusCode::CREATED,
			json!({
				"resource": {
					"canceled_by": "Ada",
					"reason": meeting.reason,
					"canceler_type": "host",
					"created_at": Self::time(Timestamp::now()),
				},
			}),
		))
	}

	fn book(&mut self, body: &Json) -> Answer {
		// 1. what the event type wants
		let kind = body["event_type"]
			.as_str()
			.and_then(|uri| Self::named("event_types", uri))
			.ok_or(Refused::invalid("event_type"))?;
		let kind = MockKind::find(kind)?;
		let wanted = kind.body();
		let invitee = &body["invitee"];
		for (field, name) in [
			("name", "invitee.name"),
			("email", "invitee.email"),
			("timezone", "invitee.timezone"),
		] {
			if invitee[field].as_str().is_none_or(str::is_empty) {
				return Err(Refused::invalid(name));
			}
		}
		let phone = &invitee["text_reminder_number"];
		if !phone.is_null()
			&& !phone.as_str().is_some_and(|phone| phone.starts_with('+'))
		{
			return Err(Refused::invalid("invitee.text_reminder_number"));
		}
		Self::check_location(&wanted, &body["location"])?;
		Self::check_answers(&wanted, &body["questions_and_answers"])?;
		// 2. a time that is open
		let start = body["start_time"]
			.as_str()
			.and_then(Timestamp::parse_rfc3339)
			.ok_or(Refused::invalid("start_time"))?;
		let hour = |hour: &u32| {
			let day = ZonedTime::new(start, Self::zone()).date().unwrap();
			Self::at(day, *hour) == start
		};
		if !kind.hours.iter().any(hour) || self.remaining(&kind, start) == 0 {
			return Err(Refused::MISSING);
		}
		// 3. a place at the meeting, or a meeting
		self.made += 1;
		let made = MockInvitee {
			id: format!("I-NEW{}", self.made),
			name: invitee["name"].as_str().unwrap_or_default().into(),
			email: invitee["email"].as_str().unwrap_or_default().into(),
			phone: phone.clone(),
			answers: match &body["questions_and_answers"] {
				Json::Null => json!([]),
				answers => answers.clone(),
			},
			payment: json!(null),
			is_absent: false,
			is_canceled: false,
			updated: Timestamp::now(),
		};
		let held = self.meetings.iter_mut().find(|meeting| {
			!meeting.is_canceled
				&& meeting.kind.id == kind.id
				&& meeting.start == start
		});
		let place = match held {
			Some(meeting) => {
				let place = meeting.place(&made);
				meeting.invitees.push(made);
				place
			}
			None => {
				let meeting = MockMeeting {
					id: format!("E-NEW{}", self.made),
					kind,
					host: match kind.id {
						TEAM => COLLEAGUE,
						_ => HOST,
					},
					start,
					is_canceled: false,
					reason: json!(null),
					invitees: vec![made],
					updated: Timestamp::now(),
				};
				let place = meeting.place(&meeting.invitees[0]);
				self.meetings.push(meeting);
				place
			}
		};
		Ok((StatusCode::CREATED, json!({ "resource": place })))
	}

	fn check_location(
		wanted: &Json,
		location: &Json,
	) -> std::result::Result<(), Refused> {
		let places = wanted["locations"].as_array();
		let takes_one =
			places.is_some() && wanted["pooling_type"] != json!("round_robin");
		match (takes_one, location.is_null()) {
			(false, true) => return Ok(()),
			(false, false) | (true, true) => {
				return Err(Refused::invalid("location"));
			}
			(true, false) => {}
		}
		let is_configured = places
			.into_iter()
			.flatten()
			.any(|place| place["kind"] == location["kind"]);
		if !is_configured {
			return Err(Refused::argument(
				"Specified location kind is not configured for this event \
				 type.",
			));
		}
		let needs_place = matches!(
			location["kind"].as_str(),
			Some("physical" | "outbound_call" | "ask_invitee" | "custom")
		);
		match needs_place && !location["location"].is_string() {
			true => Err(Refused::invalid("location.location")),
			false => Ok(()),
		}
	}

	fn check_answers(
		wanted: &Json,
		answers: &Json,
	) -> std::result::Result<(), Refused> {
		let answers = answers.as_array().cloned().unwrap_or_default();
		let questions = wanted["custom_questions"]
			.as_array()
			.cloned()
			.unwrap_or_default();
		let is_of = |answer: &Json, question: &Json| {
			answer["question"] == question["name"]
				&& answer["position"] == question["position"]
		};
		let is_known = answers.iter().all(|answer| {
			questions.iter().any(|question| is_of(answer, question))
		});
		if !is_known {
			return Err(Refused::invalid("questions_and_answers"));
		}
		let is_open = questions.iter().any(|question| {
			question["required"] == json!(true)
				&& !answers.iter().any(|answer| {
					is_of(answer, question)
						&& answer["answer"]
							.as_str()
							.is_some_and(|answer| !answer.is_empty())
				})
		});
		match is_open {
			true => Err(Refused::argument(
				"Required Questions and Answers cannot be blank.",
			)),
			false => Ok(()),
		}
	}

	fn subscribe(&mut self, body: Json) -> Answer {
		for field in ["url", "events", "organization", "scope", "user"] {
			if body[field].is_null() {
				return Err(Refused::invalid("url"));
			}
		}
		let is_held = self.webhooks.iter().any(|(_, held)| {
			held["url"] == body["url"] && held["user"] == body["user"]
		});
		if is_held {
			return Err(Refused(
				StatusCode::CONFLICT,
				"Already Exists",
				"Hook with this url already exists",
				None,
			));
		}
		self.made += 1;
		let id = format!("W{}", self.made);
		let hook = Self::webhook(&id, &body);
		self.webhooks.push((id, body));
		Ok((StatusCode::CREATED, json!({ "resource": hook })))
	}

	/// As it is answered, its signing key never among it.
	fn webhook(id: &str, asked: &Json) -> Json {
		json!({
			"uri": Self::uri("webhook_subscriptions", id),
			"callback_url": asked["url"],
			"created_at": "2026-12-01T09:00:00.000000Z",
			"updated_at": "2026-12-01T09:00:00.000000Z",
			"retry_started_at": null,
			"state": "active",
			"events": asked["events"],
			"scope": asked["scope"],
			"organization": asked["organization"],
			"user": asked["user"],
			"group": null,
			"creator": asked["user"],
		})
	}
}

impl VendorMock for MockCalendly {
	fn install(&self, app: &mut App) { app.add_plugins(CalendlyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.desk().answer(&parts, &body) {
				Ok((status, answer)) => Self::respond(status, &answer),
				Err(refused) => Self::refusal(&refused),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self::refusal(&Refused(
				StatusCode::UNAUTHORIZED,
				"Unauthenticated",
				"The access token expired",
				None,
			)),
			MockRefusal::RefusedScope => Self::respond(
				StatusCode::FORBIDDEN,
				&json!({
					"title": "Insufficient scope",
					"message": "This operation requires the scopes listed in \
								the 'required_scopes' array.",
					"required_scopes": ["scheduled_events:read"],
				}),
			),
			MockRefusal::Forbidden => Self::refusal(&Refused::denied(
				"You do not have permission to access this resource.",
			)),
			MockRefusal::Throttled { wait } => {
				let wait = wait.as_secs_f64().ceil().to_string();
				Response::from_status(StatusCode::TOO_MANY_REQUESTS)
					.with_header("x-ratelimit-reset", &wait)
			}
			MockRefusal::NotFound => Self::refusal(&Refused::MISSING),
			MockRefusal::Unavailable => {
				Response::from_status(StatusCode::SERVICE_UNAVAILABLE)
			}
			// the limit of a day is of one kind of write, and nothing says that
			// a page's token lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut desk = self.desk();
		let id = desk.meetings.len() + 1;
		let first = &mut desk.meetings[0];
		match event {
			MockEvent::Arrives { .. } => {
				let mut made = MockMeeting {
					id: format!("E{id}"),
					updated: Timestamp::now(),
					..first.clone()
				};
				made.invitees[0].updated = Timestamp::now();
				desk.meetings.push(made);
			}
			MockEvent::Changes { .. } => {
				first.invitees[0].is_absent = true;
				first.updated = Timestamp::now();
			}
			// one is canceled, and never gone
			MockEvent::Vanishes { .. } => {
				first.is_canceled = true;
				first.updated = Timestamp::now();
			}
		}
	}
}

mod test {
	use super::*;

	/// The person's account, and what `product` says of their desk.
	fn scene(product: &str) -> String {
		format!(
			r#"<CalendlyAccount bx:ref="work" name="work" secret="calendly"/>
			<Calendly account=$entity:work {product}/>"#
		)
	}

	fn place(index: usize, place: usize) -> BookingId {
		BookingId::parse(&format!("E{index}:I{index}-{place}")).unwrap()
	}

	fn booking(index: usize) -> BookingId { place(index, 1) }

	fn days(month: u32, day: u32, count: i64) -> DateRange {
		let first = Date::from_civil(2040, month, day).unwrap();
		DateRange::days(first, first.add_days(count - 1)).unwrap()
	}

	fn service(id: &str) -> ServiceId { ServiceId::parse(id).unwrap() }

	fn guest() -> BookFor {
		BookFor::New {
			name: "Mary Jane Hill".into(),
			email: "mary@example.com".into(),
			phone: Some("+61255505678".into()),
		}
	}

	/// The first of a service open on the first of June, for `guest`.
	async fn appointment(
		appointments: &Appointments,
		id: &str,
	) -> Result<NewAppointment> {
		let slots = appointments.open_slots(service(id), days(6, 1, 1)).await?;
		NewAppointment {
			slot: slots.into_iter().next().unwrap(),
			guest: guest(),
			note: String::new(),
			notice: None,
		}
		.xok()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_bookings() {
		let ids = BookingsMockIds {
			days: days(3, 1, 31),
			bookings: (1..=MANY)
				.map(booking)
				.chain([place(SHARED, 2)])
				.collect(),
			outside: booking(APRIL),
			canceled: Some(booking(CANCELED)),
			open: [1, 2, 3, 9].map(booking).into(),
			guest: Guest {
				contact: None,
				name: Some("Guest 1 of 1".into()),
				email: Some("guest1.1@example.com".into()),
				phone: Some("+61255501234".into()),
			},
			channel: None,
			requests: Vec::new(),
			free: EventSpan::Days(days(9, 1, 1)),
			missing: BookingId::parse("no:such").unwrap(),
			// Calendly tells everyone, and is asked not to by none
			told: Arc::new(|_| 0),
		};
		MockTransport::new(MockCalendly::default())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				Bookings::run(bookings, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_appointments() {
		let mock = MockCalendly::default();
		let noted = mock.clone();
		// past the 31 days answered at once
		let asked = days(5, 1, 35);
		let (first, _) = asked.to_days().unwrap();
		let open = (0..35)
			.flat_map(|day| [(day, 9), (day, 13)])
			.map(|(day, hour)| {
				let start = MockDesk::at(first.add_days(day), hour);
				let end = start + Duration::from_secs(30 * 60);
				TimeSpan::new(
					ZonedTime::new(start, MockDesk::zone()),
					ZonedTime::new(end, MockDesk::zone()),
				)
				.unwrap()
			})
			.collect();
		let services = MockKind::ALL
			.iter()
			.map(|kind| Service {
				id: service(kind.id),
				name: kind.id.to_lowercase().into(),
				duration: kind.duration(),
			})
			.collect();
		MockTransport::new(mock)
			.run(
				&scene(r#"verbs=["bookings", "appointments"]"#),
				async move |scene| {
					let ids = AppointmentsMockIds {
						bookings: scene.handle::<Bookings>().await?,
						services,
						service: service(INTRO),
						days: asked,
						open,
						class: Some(service(CLASS)),
						guest: guest(),
						known: None,
						told: Arc::new(|_| 0),
						noted: Arc::new(move |id| {
							let (meeting, place) =
								id.as_str().split_once(':').unwrap();
							let desk = noted.desk();
							let meeting = desk.meeting(meeting).ok().unwrap();
							let invitee = meeting
								.invitees
								.iter()
								.find(|invitee| invitee.id == place)
								.unwrap();
							invitee.answers[0]["answer"]
								.as_str()
								.unwrap_or_default()
								.into()
						}),
					};
					let appointments = scene.handle::<Appointments>().await?;
					Appointments::run(appointments, scene.mock.clone(), ids)
						.await
				},
			)
			.await
			.unwrap();
	}

	/// A meeting canceled by its host is a change, though only its own time
	/// moves.
	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		let mock = MockCalendly::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await?;
				let before = feed.pass().await?.landed;
				mock.happen(MockEvent::Vanishes {
					resource: "bookings".into(),
				});
				feed.pass().await?.landed.xpect_eq(before + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// What an invitee paid, and one who never came.
	#[beet::test]
	async fn reads_a_payment_and_an_absence() {
		MockTransport::new(MockCalendly::default())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let paid = bookings.get(booking(PAID)).await?.unwrap();
				paid.total.xpect_eq(Some(Money::from_minor_units(
					12_50,
					Currency::parse("AUD")?,
				)));
				let absent = bookings.get(booking(ABSENT)).await?.unwrap();
				absent.status.xpect_eq(BookingStatus::NoShow);
				OK
			})
			.await
			.unwrap();
	}

	/// A meeting others are at is left alone, and one canceled gives its
	/// reason once.
	#[beet::test]
	async fn cancels_for_one_alone() {
		let mock = MockCalendly::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let cancellation = Cancellation {
					reason: "A burst pipe".into(),
					notice: None,
				};
				let err = bookings
					.cancel(booking(SHARED), cancellation.clone())
					.await
					.unwrap_err();
				err.downcast_ref::<BookingError>()
					.xpect_eq(Some(&BookingError::Shared));
				for _ in 0..2 {
					bookings.cancel(booking(1), cancellation.clone()).await?;
				}
				let desk = mock.desk();
				desk.meetings[0].reason.xpect_eq(json!("A burst pipe"));
				desk.meetings[SHARED - 1].is_canceled.xpect_false();
				OK
			})
			.await
			.unwrap();
	}

	/// Each event type is given what it asks for, or refused before anything
	/// is booked.
	#[beet::test]
	async fn answers_what_it_asks() {
		let mock = MockCalendly::default();
		let count = mock.desk().meetings.len();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["appointments"]"#), async move |scene| {
				let appointments = scene.handle::<Appointments>().await?;
				let book = |appointment| {
					appointments.book(appointment, CallToken::mint())
				};
				// 1. what is lacking is said
				let call = appointment(&appointments, CALL).await?;
				let survey = appointment(&appointments, SURVEY).await?;
				let team = appointment(&appointments, TEAM).await?;
				let class = appointment(&appointments, CLASS).await?;
				let no_phone = BookFor::New {
					name: "Mary Hill".into(),
					email: "mary@example.com".into(),
					phone: None,
				};
				for (appointment, why) in [
					(
						NewAppointment {
							guest: no_phone,
							..call.clone()
						},
						"give a phone number",
					),
					(survey, "`How did you hear of us?`"),
					(team.clone(), "`What for?`"),
					(
						NewAppointment {
							note: "Vegan".into(),
							..class
						},
						"asks none in words",
					),
				] {
					book(appointment)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(why);
				}
				mock.desk().meetings.len().xpect_eq(count);
				// 2. and what is not is sent
				book(call).await?;
				let team = NewAppointment {
					note: "A new roof".into(),
					..team
				};
				let booked = book(team).await?.booking;
				let Reserved::Appointment { with, .. } = booked.reserved else {
					bevybail!("expected an appointment");
				};
				with.xpect_eq(vec![PractitionerId::parse(COLLEAGUE)?]);
				let desk = mock.desk();
				let answers = |back: usize| {
					let meeting = &desk.meetings[desk.meetings.len() - back];
					meeting.invitees[0].answers[0]["answer"].clone()
				};
				answers(2).xpect_eq(json!("+61255505678"));
				answers(1).xpect_eq(json!("A new roof"));
				OK
			})
			.await
			.unwrap();
	}

	/// Signed at `secs` over its time and body.
	fn delivery(body: &Json, key: &str, secs: i64) -> Request {
		let body = body.to_string();
		let mac = HmacSha256::sign(
			key.as_bytes(),
			format!("{secs}.{body}").as_bytes(),
		);
		let signature = format!("t={secs},v1={}", digest_ext::to_hex(&mac));
		Request::post("changes/hook/calendly")
			.with_header_raw(CalendlyHook::HEADER, &signature)
			.with_header_raw("content-type", "application/json")
			.with_body(body)
	}

	/// One subscription is held at a time, signed by the hook's own key, and
	/// a delivery names the booking it is of.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockCalendly::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				// 1. subscribed, and again in place of the last
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				let held = mock.desk().webhooks.clone();
				held.len().xpect_eq(1);
				held[0].1["events"].xpect_eq(json!(CalendlyHook::EVENTS));
				let key = held[0].1["signing_key"].as_str().unwrap();
				// 2. a delivery proves itself by it
				let body = |event: &str| {
					let desk = mock.desk();
					let meeting = &desk.meetings[0];
					let mut payload = meeting.place(&meeting.invitees[0]);
					payload["scheduled_event"] = meeting.body();
					json!({
						"event": event,
						"created_at": "2026-12-02T09:00:00.000000Z",
						"created_by": MockDesk::uri("users", HOST),
						"payload": payload,
					})
				};
				let made = body("invitee.created");
				let now = Timestamp::now().secs();
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: delivery(&made, key, now),
						old: Some(delivery(&made, key, now - 60 * 60)),
					})
					.await?;
				// 3. and says which booking changed, and when
				let mut versions = Vec::new();
				for event in ["invitee.created", "invitee_no_show.created"] {
					let (parts, body) =
						delivery(&body(event), key, now).into_parts();
					let body = body.into_bytes().await?;
					let HookDelivery::Changes(changes) =
						hook.hook.read(parts, body).await?
					else {
						bevybail!("expected the change it is about");
					};
					let [change] = changes.as_slice() else {
						bevybail!("expected one change, found {changes:?}");
					};
					change.event.clone().xpect_eq(ChangeEvent::Changed {
						item: booking(1).as_str().into(),
					});
					versions.push(change.id.clone());
				}
				(versions[0] != versions[1]).xpect_true();
				// 4. ended, another's address being its own
				let mut other = held[0].1.clone();
				other["url"] = json!("https://other.example.com/hook");
				mock.desk().webhooks.push(("OTHER".into(), other));
				hook.hook.unregister(hook.url(base)).await?;
				let desk = mock.desk();
				desk.webhooks.len().xpect_eq(1);
				desk.webhooks[0].0.as_str().xpect_eq("OTHER");
				OK
			})
			.await
			.unwrap();
	}
}
