//! [`MockMindbody`], one business on Mindbody, and the suites run over it.
//!
//! Written from Mindbody's own
//! [schema](https://api.mindbodyonline.com/public/v6/swagger/doc), and from the
//! page about its
//! [webhooks](https://developers.mindbodyonline.com/WebhooksDocumentation).
use crate::hook::*;
use crate::prelude::*;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// The clock the business keeps, which goes forward within the days listed.
const ZONE: &str = "America/Los_Angeles";
const SITE: i64 = -99;
/// A developer's key, and a member of staff.
const KEY: &str = "mock-credential-key";
const USER: &str = "mock-credential-user";
const PASSWORD: &str = "mock-credential-password";

const CONSULT: i64 = 5;
const CLASS: i64 = 6;
/// A course, and time kept for a room.
const UNSOLD: [(i64, &str); 2] = [(7, "Enrollment"), (8, "Resource")];

/// Who has the appointments listed.
const BUSY: i64 = 20;
/// Who is free by day, and who late.
const FREE: i64 = 21;
const LATE_ONE: i64 = 22;
const TEACHER: i64 = 23;

/// How many appointments make three pages of a hundred.
const MANY: i64 = 230;
const CANCELED: i64 = 40;
const REQUESTS: [i64; 2] = [41, 42];
/// The last hour of the last day, and the first of the next.
const LATE: i64 = 301;
const AFTER: i64 = 302;
const WAITING: i64 = 303;
/// A day away, which is all a feed sees.
const SOON: i64 = 304;

/// Classes: with somebody at it and somebody who left late, with none, after
/// the days listed, and a day away.
const SHARED: i64 = 500;
const EMPTY: i64 = 501;
const SOON_CLASS: i64 = 504;
const PLACE: i64 = 9001;
const LEFT: i64 = 9002;
const SOON_PLACE: i64 = 9003;

/// A clone is the same business.
#[derive(Clone)]
struct MockMindbody(Arc<Mutex<MockStudio>>);

/// Each record as Mindbody answers it, who was written to beside them.
struct MockStudio {
	time_zone: &'static str,
	appointments: Vec<Json>,
	classes: Vec<Json>,
	visits: Vec<Json>,
	clients: Vec<Json>,
	subscriptions: Vec<Json>,
	/// The booking each email was about, a visit's by its own id.
	emails: Vec<i64>,
	made: i64,
	tokens: usize,
}

/// The status of a refusal, its code and what it says.
struct Refused(u16, &'static str, String);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	fn invalid(says: impl Into<String>) -> Self {
		Self(400, "InvalidParameter", says.into())
	}
	fn missing(says: impl Into<String>) -> Self {
		Self(404, "NotFound", says.into())
	}
}

impl MockMindbody {
	fn studio(&self) -> MutexGuard<'_, MockStudio> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(status: StatusCode, body: &Json) -> Response {
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}

	/// In the shape of the API that was asked.
	fn refusal(is_webhooks: bool, refused: &Refused) -> Response {
		let Refused(status, code, says) = refused;
		let body = match is_webhooks {
			true => json!({ "errors": [{
				"errorCode": "14000001",
				"errorType": code,
				"errorMessage": says,
			}] }),
			false => json!({ "Error": { "Message": says, "Code": code } }),
		};
		Self::respond(StatusCode::new(*status), &body)
	}

	/// Signed as the webhooks page has it, by the key of a subscription.
	fn delivery(site: i64, key: &str) -> Request {
		let body = json!({
			"messageId": "ASwFMoA2Q5UKw69g3RDbvU",
			"eventId": "appointmentBooking.created",
			"eventSchemaVersion": 1,
			"eventInstanceOriginationDateTime": "2026-12-18T10:02:55Z",
			"eventData": { "siteId": site, "appointmentId": 1 },
		})
		.to_string();
		let signature = HmacSha256::sign(key.as_bytes(), body.as_bytes())
			.xmap(|signature| BASE64_STANDARD.encode(signature));
		Request::post("https://example.com/changes/hook/mindbody")
			.with_header_raw(
				MindbodyHook::HEADER,
				&format!("sha256={signature}"),
			)
			.with_header_raw("content-type", "application/json")
			.with_body(body)
	}
}

impl Default for MockMindbody {
	/// Ten days in March 2040, classes within them and after, and a little
	/// tomorrow.
	fn default() -> Self {
		let mut studio = MockStudio {
			time_zone: ZONE,
			appointments: Vec::new(),
			classes: Vec::new(),
			visits: Vec::new(),
			clients: Vec::new(),
			subscriptions: Vec::new(),
			emails: Vec::new(),
			made: 10_000,
			tokens: 0,
		};
		for (id, first, last, phone) in [
			("1", "Ada", "Hill", Some("+13105550123")),
			("2", "Bo", "Reed", None),
			// an id is what the business wrote on a card
			("C-3", "Cy", "Lund", None),
		] {
			studio.clients.push(MockStudio::client(
				id,
				&json!({
					"FirstName": first,
					"LastName": last,
					"Email": format!("{}@example.com", first.to_lowercase()),
					"HomePhone": phone,
				}),
			));
		}
		// one put away, whose appointments stand
		studio.clients[1]["Active"] = json!(false);
		// 1. appointments
		let first = MockStudio::first();
		for index in 0..MANY {
			let day = first.add_days(index % 10);
			let client = ["1", "2", "C-3"][index as usize % 3];
			studio.appoint(index + 1, day, 8 * 60 + index / 10 * 30, client);
		}
		let tomorrow = MockStudio::tomorrow();
		for (id, day, minute) in [
			(LATE, first.add_days(9), 23 * 60),
			(AFTER, first.add_days(10), 30),
			(WAITING, first, 21 * 60),
			(SOON, tomorrow, 9 * 60),
		] {
			studio.appoint(id, day, minute, "1");
		}
		studio.appointment(CANCELED)["Status"] = json!("Cancelled");
		for id in REQUESTS {
			studio.appointment(id)["Status"] = json!("Requested");
		}
		studio.appointment(WAITING)["IsWaitlist"] = json!(true);
		// 2. classes, and who is at them
		let open = MockStudio::open();
		for (id, day) in [
			(SHARED, first.add_days(2)),
			(EMPTY, first.add_days(3)),
			(502, open.add_days(2)),
			(503, open.add_days(9)),
			(SOON_CLASS, tomorrow),
		] {
			studio.class(id, day);
		}
		for (id, class, client) in [
			(PLACE, SHARED, "1"),
			(LEFT, SHARED, "2"),
			(SOON_PLACE, SOON_CLASS, "2"),
		] {
			studio.attend(id, class, client);
		}
		studio.visit(LEFT)["LateCancelled"] = json!(true);
		Self(Arc::new(Mutex::new(studio)))
	}
}

impl MockStudio {
	/// The first day listed.
	fn first() -> Date { Date::from_civil(2040, 3, 5).unwrap() }

	/// The first day a [`CONSULT`] is asked for.
	fn open() -> Date { Date::from_civil(2040, 4, 2).unwrap() }

	fn zone() -> TimeZoneId { TimeZoneId::parse(ZONE).unwrap() }

	fn tomorrow() -> Date {
		ZonedTime::new(Timestamp::now(), Self::zone())
			.date()
			.unwrap()
			.add_days(1)
	}

	/// So many minutes into a day, by the business's clock and naming no other.
	fn time(day: Date, minute: i64) -> String {
		format!("{day}T{:02}:{:02}:00", minute / 60, minute % 60)
	}

	/// The day and the minute of what [`Self::time`] wrote.
	fn read(time: &Json) -> (Date, i64) {
		let (day, time) = time.as_str().unwrap().split_once('T').unwrap();
		let part = |index: usize| {
			time.split(':').nth(index).unwrap().parse::<i64>().unwrap()
		};
		(Date::parse(day).unwrap(), part(0) * 60 + part(1))
	}


	/// Somebody's record, with what no verb may read.
	fn client(id: &str, asked: &Json) -> Json {
		json!({
			"Id": id,
			"UniqueId": 100_000,
			"FirstName": asked["FirstName"],
			"LastName": asked["LastName"],
			"Email": asked["Email"],
			"MobilePhone": asked["MobilePhone"],
			"HomePhone": asked["HomePhone"],
			"WorkPhone": null,
			"Active": true,
			"BirthDate": "1980-01-01T00:00:00",
			"Notes": "It is nobody's business",
			"RedAlert": "Nor is this",
			"CreationDate": "2026-12-01T00:00:00",
			"LastModifiedDateTime": "2026-12-01T00:00:00",
		})
	}

	fn appoint(&mut self, id: i64, day: Date, minute: i64, client: &str) {
		self.appointments.push(json!({
			"Id": id,
			"Status": "Booked",
			"StartDateTime": Self::time(day, minute),
			"EndDateTime": Self::time(day, minute + 30),
			"Duration": 30,
			"SessionTypeId": CONSULT,
			"LocationId": 1,
			"StaffId": BUSY,
			"ClientId": client,
			"ClientServiceId": null,
			"IsWaitlist": false,
			"FirstAppointment": false,
			"StaffRequested": false,
			"Notes": null,
			"ProviderId": null,
			"ProgramId": 1,
		}));
	}

	fn class(&mut self, id: i64, day: Date) {
		self.classes.push(json!({
			"Id": id,
			"ClassScheduleId": 1,
			"StartDateTime": Self::time(day, 18 * 60),
			"EndDateTime": Self::time(day, 19 * 60),
			"LastModifiedDateTime": "2026-12-01T00:00:00",
			"MaxCapacity": 8,
			"WebCapacity": 4,
			"TotalSignedIn": 0,
			"TotalWaitlisted": 0,
			"IsCanceled": false,
			"IsAvailable": true,
			"Active": true,
			"Staff": { "Id": TEACHER, "Name": "Dee Moss" },
			"Location": { "Id": 1, "Name": "Front Street" },
			"ClassDescription": {
				"Id": 30,
				"Name": "Stretching at six",
				"SessionType": { "Id": CLASS, "Name": "Stretching", "Type": "Class" },
			},
		}));
	}

	fn attend(&mut self, id: i64, class: i64, client: &str) {
		self.visits.push(json!({
			"Id": id,
			"ClassId": class,
			"ClientId": client,
			"SignedIn": false,
			"Missed": false,
			"LateCancelled": false,
			"AppointmentStatus": "None",
			"LastModifiedDateTime": "2026-12-01T00:00:00Z",
		}));
	}

	fn held<'a>(table: &'a mut [Json], id: i64) -> Option<&'a mut Json> {
		table.iter_mut().find(|held| held["Id"] == json!(id))
	}

	fn appointment(&mut self, id: i64) -> &mut Json {
		Self::held(&mut self.appointments, id).unwrap()
	}

	fn visit(&mut self, id: i64) -> &mut Json {
		Self::held(&mut self.visits, id).unwrap()
	}

	/// A class as it is listed, counting whoever is at it.
	fn listed(&self, class: &Json) -> Json {
		let mut class = class.clone();
		let booked = self.at(&class["Id"]).into_iter();
		class["TotalBooked"] = json!(
			booked
				.filter(|visit| visit["LateCancelled"] == json!(false))
				.count()
		);
		class
	}

	fn at(&self, class: &Json) -> Vec<Json> {
		self.visits
			.iter()
			.filter(|visit| visit["ClassId"] == *class)
			.cloned()
			.collect()
	}

	/// A page of `records`, by the offset and the limit every listing takes.
	fn page(parts: &RequestParts, name: &str, records: Vec<Json>) -> Answer {
		let number = |name: &str, default: usize| {
			parts
				.get_param(name)
				.and_then(|text| text.parse().ok())
				.unwrap_or(default)
		};
		let limit = number("request.limit", 100);
		let offset = number("request.offset", 0);
		let total = records.len();
		let records = records
			.into_iter()
			.skip(offset)
			.take(limit)
			.collect::<Vec<_>>();
		json!({
			"PaginationResponse": {
				"RequestedLimit": limit,
				"RequestedOffset": offset,
				"PageSize": records.len(),
				"TotalResults": total,
			},
			name: records,
		})
		.xok()
	}

	/// Whether `held` starts on one of the days asked for, today by default.
	fn is_within(parts: &RequestParts, names: [&str; 2], held: &Json) -> bool {
		let today = Self::tomorrow().add_days(-1);
		let day = |name: &str, default: Date| {
			parts.get_param(name).map_or(default, |text| {
				Date::parse(&text[..10]).expect("a day")
			})
		};
		let first = day(names[0], today);
		let last = day(names[1], first);
		(first..=last).contains(&Self::read(&held["StartDateTime"]).0)
	}

	/// Whether `value` is among those a filter names, a filter left out naming
	/// every one.
	fn is_asked(parts: &RequestParts, name: &str, value: &Json) -> bool {
		let asked = parts.get_params(name);
		let value = match value {
			Json::String(text) => text.clone(),
			value => value.to_string(),
		};
		asked.is_empty() || asked.iter().any(|asked| *asked == value)
	}

	/// The key on everything, and a token beside it but to ask for one.
	fn admit(
		&self,
		parts: &RequestParts,
		is_webhooks: bool,
		is_login: bool,
	) -> std::result::Result<(), Refused> {
		let held = |name: &str| parts.headers.first_raw(name).unwrap_or("");
		if held("user-agent").is_empty() {
			return Err(Refused(403, "Forbidden", "Who is asking?".into()));
		}
		if held("api-key") != KEY {
			return Err(Refused(401, "DeniedAccess", "No such key.".into()));
		}
		if is_webhooks {
			return Ok(());
		}
		if held("siteid") != SITE.to_string() {
			return Err(Refused(401, "DeniedAccess", "Not a site.".into()));
		}
		let token = format!("mock-credential-token-{}", self.tokens);
		if !is_login && held("authorization") != token {
			return Err(Refused(401, "DeniedAccess", "No such token.".into()));
		}
		Ok(())
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		let path = parts.url().path().clone();
		let path = path.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let body = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| Refused::invalid("The body is not JSON."))
		};
		let is_webhooks = path.first() == Some(&"push");
		// past `push/api/v1`, or `public/v6`
		let base = if is_webhooks { 3 } else { 2 };
		let path = path.get(base..).unwrap_or_default();
		self.admit(parts, is_webhooks, path == ["usertoken", "issue"])?;
		if is_webhooks {
			return self.subscribe(parts.method(), path, body);
		}
		match (parts.method(), path) {
			(HttpMethod::Post, ["usertoken", "issue"]) => {
				let asked = body()?;
				if asked != json!({ "Username": USER, "Password": PASSWORD }) {
					return Err(Refused(
						403,
						"StaffMemberNotFound",
						"Staff identity authentication failed.".into(),
					));
				}
				self.tokens += 1;
				let lapses =
					Timestamp::now() + Duration::from_secs(24 * 60 * 60);
				json!({
					"TokenType": "Bearer",
					"AccessToken": format!("mock-credential-token-{}", self.tokens),
					"Expires": lapses.format_iso8601(),
					"User": { "Id": 1, "FirstName": "Dee", "Type": "Staff" },
				})
				.xok()
			}
			(HttpMethod::Get, ["site", "sites"]) => {
				let site = json!({
					"Id": SITE,
					"Name": "Front Street Studio",
					"TimeZone": self.time_zone,
				});
				Self::page(parts, "Sites", vec![site])
			}
			(HttpMethod::Get, ["site", "sessiontypes"]) => {
				let kinds = [
					(CONSULT, "Consult", "Appointment", 45, 30),
					(CLASS, "Stretching", "Class", 60, 0),
				]
				.into_iter()
				.map(|(id, name, kind, length, own)| {
					json!({
						"Id": id,
						"Name": name,
						"Type": kind,
						"DefaultTimeLength": length,
						"StaffTimeLength": own,
						"NumDeducted": 1,
					})
				})
				.chain(UNSOLD.map(
					|(id, kind)| json!({ "Id": id, "Name": kind, "Type": kind }),
				))
				.collect();
				Self::page(parts, "SessionTypes", kinds)
			}
			(HttpMethod::Get, ["appointment", "staffappointments"]) => {
				let days = ["request.startDate", "request.endDate"];
				let found = self
					.appointments
					.iter()
					.filter(|held| Self::is_within(parts, days, held))
					.filter(|held| {
						Self::is_asked(
							parts,
							"request.appointmentIds",
							&held["Id"],
						)
					})
					.cloned()
					.collect();
				Self::page(parts, "Appointments", found)
			}
			(HttpMethod::Get, ["class", "classes"]) => {
				let days = ["request.startDateTime", "request.endDateTime"];
				let hides = parts.get_param("request.hideCanceledClasses")
					== Some("true");
				let found = self
					.classes
					.iter()
					.filter(|held| Self::is_within(parts, days, held))
					.filter(|held| {
						Self::is_asked(
							parts,
							"request.sessionTypeIds",
							&held["ClassDescription"]["SessionType"]["Id"],
						)
					})
					.filter(|held| !hides || held["IsCanceled"] == json!(false))
					.map(|held| self.listed(held))
					.collect();
				Self::page(parts, "Classes", found)
			}
			(HttpMethod::Get, ["class", "classvisits"]) => {
				let id = parts.get_param("request.classID").unwrap_or("");
				let class = self
					.classes
					.iter()
					.find(|held| held["Id"].to_string() == id)
					.ok_or(Refused::missing("No such class."))?;
				let mut listed = self.listed(class);
				listed["Visits"] = json!(self.at(&class["Id"]));
				json!({ "Class": listed }).xok()
			}
			(HttpMethod::Get, ["client", "clients"]) => self.clients(parts),
			(HttpMethod::Post, ["client", "addclient"]) => {
				let asked = body()?;
				for field in ["FirstName", "LastName"] {
					if asked[field].as_str().is_none_or(str::is_empty) {
						return Err(Refused(
							400,
							"MissingRequiredFields",
							format!("{field} is required."),
						));
					}
				}
				let is_same = |held: &Json| {
					["FirstName", "LastName", "Email"].iter().all(|field| {
						held[field].as_str().map(str::to_lowercase)
							== asked[field].as_str().map(str::to_lowercase)
					})
				};
				if self.clients.iter().any(is_same) {
					return Err(Refused::invalid(
						"A client of that name and email exists already.",
					));
				}
				self.made += 1;
				let client = Self::client(&self.made.to_string(), &asked);
				self.clients.push(client.clone());
				json!({ "Client": client }).xok()
			}
			(HttpMethod::Get, ["appointment", "bookableitems"]) => {
				self.open_times(parts)
			}
			(HttpMethod::Get, ["appointment", "activesessiontimes"]) => {
				let times = (0..48)
					.map(|index| {
						json!(format!(
							"{:02}:{:02}:00",
							index / 2,
							index % 2 * 30
						))
					})
					.collect();
				Self::page(parts, "ActiveSessionTimes", times)
			}
			(HttpMethod::Post, ["appointment", "addappointment"]) => {
				self.book(&body()?)
			}
			(HttpMethod::Post, ["appointment", "updateappointment"]) => {
				self.update(&body()?)
			}
			(HttpMethod::Post, ["class", "addclienttoclass"]) => {
				let asked = body()?;
				self.named(&asked["ClientId"])?;
				let class = self
					.classes
					.iter()
					.find(|held| held["Id"] == asked["ClassId"])
					.ok_or(Refused::missing("No such class."))?;
				if self.listed(class)["TotalBooked"] == class["MaxCapacity"] {
					return Err(Refused::invalid("The class is full."));
				}
				self.made += 1;
				let id = self.made;
				let class = asked["ClassId"].as_i64().unwrap();
				self.attend(id, class, asked["ClientId"].as_str().unwrap());
				self.email(&asked, id);
				json!({ "Visit": self.visit(id).clone() }).xok()
			}
			(HttpMethod::Post, ["class", "removeclientfromclass"]) => {
				let asked = body()?;
				let is_it = |held: &Json| {
					held["Id"] == asked["VisitId"]
						&& held["ClassId"] == asked["ClassId"]
						&& held["ClientId"] == asked["ClientId"]
				};
				if !self.visits.iter().any(is_it) {
					return Err(Refused::missing("They are not at it."));
				}
				// one who leaves in time is at it no more
				match asked["LateCancel"] == json!(true) {
					true => {
						let id = asked["VisitId"].as_i64().unwrap();
						self.visit(id)["LateCancelled"] = json!(true);
					}
					false => self.visits.retain(|held| !is_it(held)),
				}
				self.email(&asked, asked["VisitId"].as_i64().unwrap());
				let class = self
					.classes
					.iter()
					.find(|held| held["Id"] == asked["ClassId"])
					.unwrap();
				json!({ "Class": self.listed(class) }).xok()
			}
			_ => Err(Refused::missing("No such path.")),
		}
	}

	/// Twenty by id at most, one put away only where asked for.
	fn clients(&self, parts: &RequestParts) -> Answer {
		let ids = parts.get_params("request.clientIDs");
		if ids.len() > 20 {
			return Err(Refused::invalid("No more than 20 clients at once."));
		}
		let every = parts.get_param("request.includeInactive") == Some("true");
		let text = parts
			.get_param("request.searchText")
			.unwrap_or_default()
			.to_lowercase();
		let found = self
			.clients
			.iter()
			.filter(|held| every || held["Active"] == json!(true))
			.filter(|held| {
				Self::is_asked(parts, "request.clientIDs", &held["Id"])
			})
			.filter(|held| {
				["FirstName", "LastName", "Email"].iter().any(|field| {
					let held = held[field].as_str().unwrap_or_default();
					held.to_lowercase().contains(&text)
				})
			})
			.cloned()
			.collect();
		Self::page(parts, "Clients", found)
	}

	fn named(&self, client: &Json) -> std::result::Result<(), Refused> {
		match self.clients.iter().any(|held| held["Id"] == *client) {
			true => Ok(()),
			false => Err(Refused::missing("No such client.")),
		}
	}

	fn email(&mut self, asked: &Json, booking: i64) {
		if asked["SendEmail"] == json!(true) {
			self.emails.push(booking);
		}
	}

	/// From when to when each is there, no time of day a session starts at.
	fn hours(staff: i64) -> [i64; 2] {
		match staff {
			FREE => [9 * 60 + 10, 12 * 60],
			_ => [22 * 60 + 10, 23 * 60 + 40],
		}
	}

	/// What is left of each one's hours, a stretch either side of what is
	/// booked.
	fn open_times(&self, parts: &RequestParts) -> Answer {
		if !Self::is_asked(parts, "request.sessionTypeIds", &json!(CONSULT)) {
			return Self::page(parts, "Availabilities", Vec::new());
		}
		let day = |name: &str| Date::parse(parts.get_param(name).unwrap());
		let mut day_of = day("request.startDate").unwrap();
		let last = day("request.endDate").unwrap();
		let mut open = Vec::new();
		while day_of <= last {
			for staff in [FREE, LATE_ONE] {
				let [mut since, until] = Self::hours(staff);
				let mut taken = self
					.appointments
					.iter()
					.filter(|held| held["StaffId"] == json!(staff))
					.filter(|held| held["Status"] != json!("Cancelled"))
					.map(|held| Self::read(&held["StartDateTime"]))
					.filter(|(day, _)| *day == day_of)
					.map(|(_, minute)| minute)
					.collect::<Vec<_>>();
				taken.sort();
				for end in taken.into_iter().chain([until]) {
					if end - since >= 30 {
						open.push(json!({
							"Id": 0,
							"Staff": { "Id": staff },
							"Location": { "Id": 1, "Name": "Front Street" },
							"SessionType": {
								"Id": CONSULT,
								"Name": "Consult",
								"DefaultTimeLength": 45,
								"StaffTimeLength": 30,
							},
							"StartDateTime": Self::time(day_of, since),
							"EndDateTime": Self::time(day_of, end),
							"BookableEndDateTime": Self::time(day_of, end - 30),
						}));
					}
					since = end + 30;
				}
			}
			day_of = day_of.add_days(1);
		}
		Self::page(parts, "Availabilities", open)
	}

	/// Written down whoever has the time already, nothing saying otherwise.
	fn book(&mut self, asked: &Json) -> Answer {
		self.named(&asked["ClientId"])?;
		if asked["SessionTypeId"] != json!(CONSULT) {
			return Err(Refused::invalid("No such session type."));
		}
		if asked["LocationId"] != json!(1) || !asked["StaffId"].is_i64() {
			return Err(Refused::invalid("No such staff member there."));
		}
		self.made += 1;
		let id = self.made;
		let (day, minute) = Self::read(&asked["StartDateTime"]);
		self.appoint(id, day, minute, asked["ClientId"].as_str().unwrap());
		self.email(asked, id);
		let held = self.appointment(id);
		for field in ["StaffId", "EndDateTime", "Notes"] {
			if !asked[field].is_null() {
				held[field] = asked[field].clone();
			}
		}
		json!({ "Appointment": held }).xok()
	}

	fn update(&mut self, asked: &Json) -> Answer {
		let id = asked["AppointmentId"].as_i64().unwrap_or_default();
		let held = Self::held(&mut self.appointments, id)
			.ok_or(Refused::missing("No such appointment."))?;
		match asked["Execute"].as_str() {
			None => {}
			Some("confirm") => held["Status"] = json!("Confirmed"),
			Some("cancel") if held["Status"] == json!("Cancelled") => {
				return Err(Refused::invalid("It is canceled already."));
			}
			Some("cancel") => held["Status"] = json!("Cancelled"),
			Some(_) => return Err(Refused::invalid("No such action.")),
		}
		for field in ["StartDateTime", "EndDateTime"] {
			if asked[field].is_string() {
				held[field] = asked[field].clone();
			}
		}
		let answer = json!({ "Appointment": held });
		self.email(asked, id);
		answer.xok()
	}

	/// The [webhooks page](https://developers.mindbodyonline.com/WebhooksDocumentation)'s
	/// subscriptions, a key answered only to the one who makes one.
	fn subscribe(
		&mut self,
		method: &HttpMethod,
		path: &[&str],
		body: impl Fn() -> Answer,
	) -> Answer {
		let index = |held: &[Json], id: &str| {
			held.iter()
				.position(|held| held["subscriptionId"] == json!(id))
				.ok_or(Refused::missing("No such subscription."))
		};
		match (method, path) {
			(HttpMethod::Get, ["subscriptions"]) => {
				json!({ "items": self.subscriptions }).xok()
			}
			(HttpMethod::Post, ["subscriptions"]) => {
				let asked = body()?;
				self.made += 1;
				let made = json!({
					"subscriptionId": format!("sub-{}", self.made),
					"status": "PendingActivation",
					"eventIds": asked["eventIds"],
					"eventSchemaVersion": asked["eventSchemaVersion"],
					"webhookUrl": asked["webhookUrl"],
				});
				self.subscriptions.push(made.clone());
				let mut answer = made;
				answer["messageSignatureKey"] =
					json!(format!("mock-credential-signs-{}", self.made));
				answer.xok()
			}
			(HttpMethod::Patch, ["subscriptions", id]) => {
				let index = index(&self.subscriptions, id)?;
				self.subscriptions[index]["status"] = body()?["status"].clone();
				self.subscriptions[index].clone().xok()
			}
			// deactivated, so still listed, and not to be ended twice
			(HttpMethod::Delete, ["subscriptions", id]) => {
				let index = index(&self.subscriptions, id)?;
				let held = &mut self.subscriptions[index];
				if held["status"] == json!("DeactivatedByUser") {
					return Err(Refused(
						400,
						"genericDomainError",
						"The subscription has already been deactivated.".into(),
					));
				}
				held["status"] = json!("DeactivatedByUser");
				json!({ "message": "Subscription deactivated successfully." })
					.xok()
			}
			_ => Err(Refused::missing("No such path.")),
		}
	}
}

impl VendorMock for MockMindbody {
	fn install(&self, app: &mut App) { app.add_plugins(MindbodyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_webhooks = parts
				.url()
				.path()
				.first()
				.is_some_and(|part| part == "push");
			match this.studio().answer(&parts, &body) {
				Ok(answer) => Self::respond(StatusCode::OK, &answer),
				Err(refused) => Self::refusal(is_webhooks, &refused),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let refused = match refusal {
			MockRefusal::LapsedToken => {
				Refused(401, "DeniedAccess", "The token has lapsed.".into())
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => Refused(
				403,
				"InvalidUserAccessLevel",
				"The staff member may not.".into(),
			),
			MockRefusal::NotFound => Refused::missing("There is none."),
			MockRefusal::Unavailable => {
				Refused(503, "Unavailable", "Try again.".into())
			}
			MockRefusal::Throttled { .. } => {
				Refused(429, "TooManyRequests", "Too many requests.".into())
			}
			// a day's allowance is charged past and never refused, and a page
			// is a number
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::refusal(false, &refused).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut studio = self.studio();
		match event {
			MockEvent::Arrives { .. } => {
				studio.made += 1;
				let id = studio.made;
				studio.appoint(id, MockStudio::tomorrow(), 10 * 60, "1");
			}
			MockEvent::Changes { .. } => {
				studio.appointment(SOON)["Status"] = json!("Arrived");
			}
			MockEvent::Vanishes { .. } => {
				studio.appointments.retain(|held| held["Id"] != json!(SOON));
			}
		}
	}
}

mod test {
	use super::*;

	/// The business's account, and what `product` says of its desk.
	fn scene(product: &str) -> String {
		format!(
			r#"<MindbodyAccount bx:ref="studio" name="studio" secret="key" login="login" site=-99/>
			<Mindbody account=$entity:studio {product}/>"#
		)
	}

	fn transport(mock: &MockMindbody) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_trade("/public/v6/usertoken/issue")
			.with_secret("key", KEY)
			.with_secret("login", format!("{USER}:{PASSWORD}"))
	}

	fn booking(id: i64) -> BookingId {
		BookingId::parse(&id.to_string()).unwrap()
	}

	fn place(class: i64, visit: i64) -> BookingId {
		BookingId::parse(&format!("{class}:{visit}")).unwrap()
	}

	fn service(id: i64) -> ServiceId {
		ServiceId::parse(&id.to_string()).unwrap()
	}

	fn days(first: Date, count: i64) -> DateRange {
		DateRange::days(first, first.add_days(count - 1)).unwrap()
	}

	/// So many minutes from one of a day's.
	fn span(day: Date, minute: i64, minutes: u64) -> TimeSpan {
		let start = ZonedTime::from_local(
			&MockStudio::time(day, minute),
			MockStudio::zone(),
		)
		.unwrap();
		let end = ZonedTime::new(
			start.at + Duration::from_secs(minutes * 60),
			MockStudio::zone(),
		);
		TimeSpan::new(start, end).unwrap()
	}

	fn guest() -> BookFor {
		BookFor::New {
			name: "Mary Jane Hill".into(),
			email: "mary@example.com".into(),
			phone: Some("+13105550145".into()),
		}
	}

	/// How often the guest of a booking was written to.
	fn told(
		mock: &MockMindbody,
	) -> Arc<dyn Fn(&BookingId) -> usize + Send + Sync> {
		let mock = mock.clone();
		Arc::new(move |id: &BookingId| {
			let id = id.as_str().rsplit(':').next().unwrap();
			let id = id.parse::<i64>().unwrap();
			mock.studio()
				.emails
				.iter()
				.filter(|held| **held == id)
				.count()
		})
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_bookings() {
		let mock = MockMindbody::default();
		let first = MockStudio::first();
		let ids = BookingsMockIds {
			days: days(first, 10),
			bookings: (1..=MANY)
				.chain([LATE])
				.map(booking)
				.chain([place(SHARED, PLACE), place(SHARED, LEFT)])
				.collect(),
			outside: booking(AFTER),
			canceled: Some(booking(CANCELED)),
			open: vec![
				booking(1),
				booking(2),
				place(SHARED, PLACE),
				booking(LATE),
			],
			guest: Guest {
				contact: Some(ContactId::parse("1").unwrap()),
				name: Some("Ada Hill".into()),
				email: Some("ada@example.com".into()),
				phone: Some("+13105550123".into()),
			},
			channel: None,
			requests: REQUESTS.map(booking).to_vec(),
			free: EventSpan::Times(span(first.add_days(60), 540, 30)),
			missing: booking(999_999),
			told: told(&mock),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				Bookings::run(bookings, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_appointments() {
		let mock = MockMindbody::default();
		let noted = mock.clone();
		let first = MockStudio::open();
		// on the half hours within what each has open
		let mut open = Vec::new();
		for day in 0..14 {
			for minute in [570, 600, 630, 660, 690, 1350, 1380] {
				open.push(span(first.add_days(day), minute, 30));
			}
		}
		let services = [(CONSULT, "Consult", 30), (CLASS, "Stretching", 60)]
			.map(|(id, name, minutes)| Service {
				id: service(id),
				name: name.into(),
				duration: Duration::from_secs(minutes * 60),
			})
			.to_vec();
		let told = told(&mock);
		transport(&mock)
			.run(
				&scene(r#"verbs=["bookings", "appointments"]"#),
				async move |scene| {
					let ids = AppointmentsMockIds {
						bookings: scene.handle::<Bookings>().await?,
						services,
						service: service(CONSULT),
						days: days(first, 14),
						open,
						class: Some(service(CLASS)),
						guest: guest(),
						known: Some(ContactId::parse("1")?),
						told,
						noted: Arc::new(move |id| {
							let id = id.as_str().parse().unwrap();
							noted.studio().appointment(id)["Notes"]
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

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockMindbody::default())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// Nothing but a comparison tells, so each way a booking can differ is
	/// told once, and a class nobody touched is not asked about again.
	#[beet::test]
	async fn feeds_what_differs() {
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				let asked = || {
					scene
						.mock
						.calls()
						.iter()
						.filter(|call| call.path.ends_with("classvisits"))
						.count()
				};
				feed.pass().await?.landed.xpect_eq(0);
				asked().xpect_eq(1);
				// 1. nothing of a class moved, though an appointment did
				let resource = SmolStr::new("bookings");
				scene.mock.happen(MockEvent::Changes {
					resource: resource.clone(),
				});
				feed.pass().await?.landed.xpect_eq(1);
				asked().xpect_eq(1);
				// 2. somebody joined one, and nobody else there is told of
				mock.studio().attend(9_100, SOON_CLASS, "1");
				feed.pass().await?.landed.xpect_eq(2);
				asked().xpect_eq(2);
				// 3. one gone
				scene.mock.happen(MockEvent::Vanishes { resource });
				feed.pass().await?.landed.xpect_eq(3);
				feed.pass().await?.landed.xpect_eq(3);
				OK
			})
			.await
			.unwrap();
	}

	/// A class is moved with everybody at it, and says who came.
	#[beet::test]
	async fn reads_who_came() {
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let class = place(SHARED, PLACE);
				let status = async || -> Result<BookingStatus> {
					let found = bookings.get(class.clone()).await?;
					found.map(|found| found.status).unwrap().xok()
				};
				status().await?.xpect_eq(BookingStatus::Confirmed);
				mock.studio().visit(PLACE)["SignedIn"] = json!(true);
				status().await?.xpect_eq(BookingStatus::Started);
				{
					let mut studio = mock.studio();
					let past = Date::from_civil(2026, 12, 1)?;
					for (field, minute) in
						[("StartDateTime", 600), ("EndDateTime", 660)]
					{
						studio.classes[0][field] =
							json!(MockStudio::time(past, minute));
					}
				}
				status().await?.xpect_eq(BookingStatus::Finished);
				mock.studio().visit(PLACE)["Missed"] = json!(true);
				status().await?.xpect_eq(BookingStatus::NoShow);
				mock.studio().classes[0]["IsCanceled"] = json!(true);
				status().await?.xpect_eq(BookingStatus::Canceled);
				let to = span(MockStudio::open(), 540, 60);
				bookings
					.reschedule(class.clone(), EventSpan::Times(to))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("everybody at it");
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever has a record is booked by it, a full class makes none, and one
	/// made for a booking then refused is named.
	#[beet::test]
	async fn keeps_one_record_of_a_guest() {
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&scene(r#"verbs=["appointments"]"#), async move |scene| {
				let appointments = scene.handle::<Appointments>().await?;
				let count = || mock.studio().clients.len();
				let slot = appointments
					.open_slots(service(CONSULT), days(MockStudio::open(), 1))
					.await?
					.remove(0);
				let book = |slot: &OpenSlot, name: &str, email: &str| {
					appointments.book(
						NewAppointment {
							slot: slot.clone(),
							guest: BookFor::New {
								name: name.into(),
								email: email.into(),
								phone: None,
							},
							note: String::new(),
							notice: None,
						},
						CallToken::mint(),
					)
				};
				// 1. somebody there, one put away and written otherwise
				let before = count();
				let booked = book(&slot, "bo Reed", "BO@example.com").await?;
				let contact = booked.booking.guest.contact.unwrap();
				contact.as_str().xpect_eq("2");
				count().xpect_eq(before);
				// 2. one Mindbody will not take, as it says
				book(&slot, "Prince", "prince@example.com")
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("LastName is required");
				count().xpect_eq(before);
				// 3. a class that is full
				let class = appointments
					.open_slots(service(CLASS), days(MockStudio::open(), 14))
					.await?
					.remove(0);
				mock.studio().classes[2]["MaxCapacity"] = json!(0);
				book(&class, "Mary Hill", "mary@example.com")
					.await
					.unwrap_err()
					.downcast_ref::<BookingError>()
					.xpect_eq(Some(&BookingError::Taken));
				count().xpect_eq(before);
				// 4. an appointment refused once they are made
				let wrong = OpenSlot {
					reference: "time:2:21".into(),
					..slot
				};
				let refused = book(&wrong, "Mary Hill", "mary@example.com")
					.await
					.unwrap_err()
					.to_string();
				count().xpect_eq(before + 1);
				let made = mock.studio().made;
				refused.xpect_contains(format!("made for them, `{made}`"));
				OK
			})
			.await
			.unwrap();
	}

	/// The receipt of a booking, a change nobody handled and where the feed has
	/// read to are gone within two days, and their token then books again.
	#[beet::test]
	async fn keeps_nothing_past_two_days() {
		const HOUR: Duration = Duration::from_secs(60 * 60);
		let markup =
			scene(r#"verbs=["bookings", "appointments"] watch=["bookings"]"#);
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&markup, async move |scene| {
				let appointments = scene.handle::<Appointments>().await?;
				let slot = appointments
					.open_slots(service(CONSULT), days(MockStudio::open(), 1))
					.await?
					.remove(0);
				let book = async || {
					let appointment = NewAppointment {
						slot: slot.clone(),
						guest: BookFor::Known(ContactId::parse("1")?),
						note: String::new(),
						notice: None,
					};
					appointments
						.book(appointment, CallToken::new("Ada's consult"))
						.await?
						.booking
						.id
						.xok::<BevyError>()
				};
				let feed = scene.feed("bookings").await?;
				feed.pass().await?;
				let booked = book().await?;
				mock.studio().attend(9_100, SOON_CLASS, "1");
				feed.pass().await?.waiting.xpect_eq(1);
				// 1. all of it is there for nearly as long
				scene.pass_time(HOUR * 46).await?;
				book().await?.xpect_eq(booked.clone());
				feed.state().await?.waiting.xpect_eq(1);
				// 2. and nothing of it after
				scene.pass_time(HOUR * 2).await?;
				let tables = scene.tables().await?;
				for table in ["call_receipt", "change_waiting", "change_parked"]
				{
					tables
						.scan(table, Scan::default())
						.await?
						.rows
						.xpect_empty();
				}
				let state = feed.state().await?;
				(state.waiting, state.cursor_age).xpect_eq((0, None));
				book().await?.xpect_not_eq(booked);
				// what it missed meanwhile is told of as lost
				feed.pass().await?.waiting.xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}

	/// One token is traded for however much is asked, and a wrong password
	/// says so and is not repeated.
	#[beet::test]
	async fn signs_in_as_staff() {
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				for _ in 0..2 {
					bookings.get(booking(1)).await?;
				}
				mock.studio().tokens.xpect_eq(1);
				OK
			})
			.await
			.unwrap();
		MockTransport::new(MockMindbody::default())
			.with_secret("key", KEY)
			.with_secret("login", format!("{USER}:mock-credential-wrong"))
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let refused = bookings.get(booking(1)).await.unwrap_err();
				let refused = refused.to_string();
				refused.as_str().xpect_contains("authentication failed");
				refused.as_str().xnot().xpect_contains("mock-credential");
				OK
			})
			.await
			.unwrap();
	}

	/// No page says how a zone is written, so one unknown says what to do.
	#[beet::test]
	async fn asks_for_a_zone_it_cannot_read() {
		for (zone, is_read) in
			[("", false), (r#"zone="America/Los_Angeles""#, true)]
		{
			let mock = MockMindbody::default();
			mock.studio().time_zone = "Pacific Standard Time";
			transport(&mock)
				.run(
					&scene(&format!(r#"verbs=["bookings"] {zone}"#)),
					async move |scene| {
						let bookings = scene.handle::<Bookings>().await?;
						match bookings.get(booking(1)).await {
							Ok(found) => {
								(is_read && found.is_some()).xpect_true();
							}
							Err(err) => {
								is_read.xpect_false();
								err.to_string()
									.xpect_contains("give the tag's `zone`");
							}
						}
						OK
					},
				)
				.await
				.unwrap();
		}
	}

	/// One subscription is held at a time, begun, and its own key proves a
	/// delivery, which wakes its own business alone.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockMindbody::default();
		transport(&mock)
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				let live = || {
					mock.studio()
						.subscriptions
						.iter()
						.filter(|held| {
							held["status"] != json!("DeactivatedByUser")
						})
						.cloned()
						.collect::<Vec<_>>()
				};
				// 1. subscribed, and again in place of the last, past those
				// ended before
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				let held = live();
				held.len().xpect_eq(1);
				held[0]["status"].clone().xpect_eq(json!("Active"));
				held[0]["eventIds"]
					.clone()
					.xpect_eq(json!(MindbodyHook::EVENTS));
				let made = mock.studio().made;
				let key = format!("mock-credential-signs-{made}");
				// 2. a delivery proves itself by its key
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockMindbody::delivery(SITE, &key),
						old: None,
					})
					.await?;
				for (site, is_ours) in [(SITE, true), (1234, false)] {
					let (parts, body) =
						MockMindbody::delivery(site, &key).into_parts();
					let body = body.into_bytes().await?;
					let wakes = match hook.hook.read(parts, body).await? {
						HookDelivery::Wake => true,
						HookDelivery::Changes(changes) => !changes.is_empty(),
						_ => bevybail!("a delivery is no question"),
					};
					wakes.xpect_eq(is_ours);
				}
				// 3. ended, another's address being its own
				let mut other = held[0].clone();
				other["subscriptionId"] = json!("sub-other");
				other["webhookUrl"] = json!("https://other.example.com/hook");
				mock.studio().subscriptions.push(other);
				hook.hook.unregister(hook.url(base)).await?;
				let left = live();
				left.len().xpect_eq(1);
				left[0]["subscriptionId"]
					.clone()
					.xpect_eq(json!("sub-other"));
				OK
			})
			.await
			.unwrap();
	}
}
