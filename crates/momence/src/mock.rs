//! [`MockMomence`], one studio on Momence, and the suites run over it.
//!
//! Written from Momence's own
//! [reference](https://api.docs.momence.com/reference), a parameter or a field
//! it does not have being refused.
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

/// The clock the studio keeps, which goes back within the days listed.
const ZONE: &str = "Australia/Sydney";
/// The studio's client, and a member of its staff.
const CLIENT: &str = "api-mock-client";
const SECRET: &str = "mock-credential-client";
const USER: &str = "dee@example.com";
const PASSWORD: &str = "mock-credential+password&more";
/// What each webhook is sent with.
const HOOK_SECRET: &str = "mock-credential-hook";

const TEACHER: i64 = 23;

/// How many members make three pages of a hundred, the first with every detail
/// and the second with no phone.
const MEMBERS: i64 = 230;
const ADA: i64 = 1;
const BO: i64 = 2;
const CY: i64 = 3;

/// How many appointments make a page and a little more.
const APPOINTMENTS: i64 = 105;
/// For two at once, one of whom left and came back, and for one who left.
const SHARED: i64 = 401;
/// Called off for everybody.
const CALLED_OFF: i64 = 402;
/// The last hour of the last day, and the first moment of the next.
const LATE: i64 = 403;
const AFTER: i64 = 404;
/// Tomorrow.
const SOON: i64 = 405;

/// How many classes make two pages of twenty and a little more.
const CLASSES: i64 = 41;
/// The first class, at midnight as the days begin.
const CLASS: i64 = 501;
/// The whole of a term, which lists who is at each of its classes again.
const TERM: i64 = 601;
/// Tomorrow, and in six days.
const SOON_CLASS: i64 = 602;
const FAR_CLASS: i64 = 603;

/// Who is at the first class: four who come, and one who will not.
const PLACES: [i64; 4] = [9001, 9002, 9003, 9004];
const LEFT: i64 = 9005;
const SOON_PLACE: i64 = 9006;
const FAR_PLACE: i64 = 9007;

/// A clone is the same studio.
#[derive(Clone)]
struct MockMomence(Arc<Mutex<MockStudio>>);

/// Each record as Momence answers it, who was written to beside them.
#[derive(Default)]
struct MockStudio {
	appointments: Vec<Json>,
	/// As one is read, its `type` beside it.
	classes: Vec<Json>,
	/// Each with the class it is at.
	places: Vec<(i64, Json)>,
	/// Each a class and a member.
	waiting: Vec<(i64, i64)>,
	members: Vec<Json>,
	passes: Vec<Json>,
	/// The place each notice of a cancellation was about.
	notices: Vec<i64>,
	/// The body of each cancellation.
	canceled: Vec<Json>,
	made: i64,
	tokens: usize,
}

/// The status of a refusal and its body.
struct Refused(u16, Json);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	/// A code its page documents.
	fn coded(code: &str) -> Self {
		Self(
			400,
			json!({ "type": code, "message": format!("Refused: {code}.") }),
		)
	}
	fn plain(status: u16, says: impl Into<String>) -> Self {
		Self(
			status,
			json!({ "statusCode": status, "message": says.into() }),
		)
	}
	fn invalid(says: impl Into<String>) -> Self { Self::plain(400, says) }
	fn missing() -> Self { Self::plain(404, "Not found.") }
}

impl MockMomence {
	fn studio(&self) -> MutexGuard<'_, MockStudio> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn refusal(Refused(status, body): &Refused) -> Response {
		Response::from_status_body(
			StatusCode::new(*status),
			body.to_string(),
			MediaType::Json,
		)
	}

	/// As the webhooks page has it.
	fn delivery(secret: &str, event: &str, payload: Json) -> Request {
		let said = json!({
			"timestamp": "2026-12-18T10:02:55.000Z",
			"event": event,
			"payload": payload,
		});
		Request::post("https://example.com/changes/hook/momence")
			.with_header_raw("x-webhook-secret", secret)
			.with_header_raw("x-webhook-reqeuest-id", "mock-delivery")
			.with_header_raw("content-type", "application/json")
			.with_body(json!({ "payload": said.to_string() }).to_string())
	}
}

impl Default for MockMomence {
	/// Ten days from late March 2040, and a little from tomorrow on.
	fn default() -> Self {
		let mut studio = MockStudio {
			made: 10_000,
			..default()
		};
		// 1. members
		for id in 1..=MEMBERS {
			let (first, last) = match id {
				ADA => ("Ada".to_string(), "Hill".to_string()),
				BO => ("Bo".to_string(), "Reed".to_string()),
				CY => ("Cy".to_string(), "Lund".to_string()),
				id => (format!("Member{id}"), "Moss".to_string()),
			};
			let email = format!("{}@example.com", first.to_lowercase());
			let phone = (id != BO).then(|| format!("+61255500{id:03}"));
			studio.join(id, &email, &first, &last, json!(phone));
		}
		// 2. appointments
		let first = MockStudio::first();
		for index in 0..APPOINTMENTS {
			let day = first.add_days(index % 10);
			let member = [ADA, BO, CY][index as usize % 3];
			studio.appoint(index + 1, day, 8 * 60 + index / 10 * 30, &[(
				member, "booked",
			)]);
		}
		studio.appoint(SHARED, first, 20 * 60, &[
			(ADA, "cancelled"),
			(BO, "cancelled"),
			(ADA, "booked"),
			(CY, "checkedIn"),
		]);
		studio.appoint(CALLED_OFF, first, 21 * 60, &[(ADA, "booked")]);
		studio.appointment(CALLED_OFF)["cancelledAt"] =
			json!("2026-12-02T00:00:00.000Z");
		studio.appoint(LATE, first.add_days(9), 23 * 60, &[(ADA, "booked")]);
		studio.appoint(AFTER, first.add_days(10), 0, &[(ADA, "booked")]);
		let tomorrow = MockStudio::tomorrow();
		studio.appoint(SOON, tomorrow, 9 * 60, &[(ADA, "booked")]);
		// one with nothing it need not have
		for field in ["teacher", "currency", "additionalTeacher"] {
			studio.appointment(1).as_object_mut().unwrap().remove(field);
		}
		// 3. classes, and who is at them
		for index in 0..CLASSES {
			let day = first.add_days(index % 10);
			studio.class(CLASS + index, "fitness", day, index / 10 * 60);
		}
		studio.class(TERM, "semester", first, 60);
		studio.class(SOON_CLASS, "fitness", tomorrow, 18 * 60);
		studio.class(FAR_CLASS, "fitness", tomorrow.add_days(5), 18 * 60);
		let bare = studio.held_class(CLASS + 1).unwrap();
		for field in ["capacity", "teacher", "inPersonLocation"] {
			bare[field] = Json::Null;
		}
		for (id, member) in PLACES.into_iter().zip([ADA, BO, CY, 4]) {
			studio.attend(id, CLASS, member);
		}
		studio.attend(LEFT, CLASS, 5);
		studio.place(LEFT)["cancelledAt"] = json!("2026-12-02T00:00:00.000Z");
		studio.attend(SOON_PLACE, SOON_CLASS, BO);
		studio.attend(FAR_PLACE, FAR_CLASS, BO);
		for index in 1..CLASSES {
			studio.attend(9_100 + index, CLASS + index, CY);
		}
		studio.attend(9_200, TERM, CY);
		// 4. passes
		studio.passes = vec![
			json!({
				"id": 71,
				"type": "subscription",
				"startDate": "2026-12-01T00:00:00.000Z",
				"endDate": "2027-01-01T00:00:00.000Z",
				"isFrozen": false,
				"usageLimitForSessions": 8,
				"usedSessions": 3,
				"usageLimitForAppointments": 2,
				"usedAppointments": 1,
				"combinedUsageLimit": null,
				"membership": { "id": 7, "name": "Eight a month" },
				"declinedRenewal": { "reason": "It is nobody's business" },
			}),
			json!({
				"id": 72,
				"type": "subscription",
				"isFrozen": true,
				"combinedUsageLimit": 4,
				"combinedUsage": 1,
				"usageLimitForSessions": 9,
				"usedSessions": 9,
				"usageLimitForAppointments": null,
				"usedAppointments": null,
				"membership": null,
			}),
			json!({
				"id": 73,
				"type": "package-money",
				"startDate": null,
				"endDate": null,
				"isFrozen": false,
				"moneyCreditsLeft": 42.5,
				"moneyCreditsTotal": 100,
				"membership": { "id": 9, "name": "A gift" },
			}),
		];
		Self(Arc::new(Mutex::new(studio)))
	}
}

impl MockStudio {
	/// The first day listed.
	fn first() -> Date { Date::from_civil(2040, 3, 26).unwrap() }

	fn zone() -> TimeZoneId { TimeZoneId::parse(ZONE).unwrap() }

	fn tomorrow() -> Date {
		ZonedTime::new(Timestamp::now(), Self::zone())
			.date()
			.unwrap()
			.add_days(1)
	}

	/// So many minutes into a day by the studio's clock, as an instant.
	fn time(day: Date, minute: i64) -> Timestamp {
		let local = format!("{day}T{:02}:{:02}:00", minute / 60, minute % 60);
		ZonedTime::from_local(&local, Self::zone()).unwrap().at
	}

	/// From when to when, so many minutes long.
	fn times(day: Date, minute: i64, minutes: u64) -> [Json; 2] {
		let start = Self::time(day, minute);
		let end = start + Duration::from_secs(minutes * 60);
		[start, end].map(|time| json!(time.format_iso8601()))
	}

	/// Somebody's record, with what no verb may read.
	fn join(
		&mut self,
		id: i64,
		email: &str,
		first: &str,
		last: &str,
		phone: Json,
	) {
		let seen = Timestamp::from_secs(1_700_000_000 + id * 60);
		self.members.push(json!({
			"id": id,
			"firstName": first,
			"lastName": last,
			"email": email,
			"phoneNumber": phone,
			"pictureUrl": null,
			"firstSeen": seen.format_iso8601(),
			"lastSeen": "2026-12-01T00:00:00.000Z",
			"visits": { "totalVisits": 3 },
			"customerFields": [{ "label": "Injuries", "value": "Nobody's business" }],
			"customerTags": [],
		}));
	}

	fn appoint(
		&mut self,
		id: i64,
		day: Date,
		minute: i64,
		attendees: &[(i64, &str)],
	) {
		let [starts, ends] = Self::times(day, minute, 30);
		let attendees = attendees
			.iter()
			.enumerate()
			.map(|(index, (member, status))| {
				let held = &self.members[*member as usize - 1];
				json!({
					"id": id * 100 + index as i64,
					"memberId": member,
					"attendanceStatus": status,
					"bookedAt": "2026-12-01T00:00:00.000Z",
					"isPaid": false,
					"isDepositPaid": false,
					"isLateCancelled": false,
					"firstName": held["firstName"],
					"lastName": held["lastName"],
				})
			})
			.collect::<Vec<_>>();
		self.appointments.push(json!({
			"id": id,
			"createdAt": "2026-12-01T00:00:00.000Z",
			"cancelledAt": null,
			"startsAt": starts,
			"endsAt": ends,
			"durationInMinutes": 30,
			"priceInCurrency": 45.5,
			"currency": "aud",
			"isPaid": false,
			"isDepositPaid": false,
			"board": { "id": 1, "name": "Treatments" },
			"service": { "id": 5, "name": "Massage" },
			"teacher": { "id": TEACHER, "firstName": "Dee", "lastName": "Moss" },
			"additionalTeacher": null,
			"isInPerson": true,
			"onlineStreamPassword": "mock-credential-stream",
			"appointmentAttendees": attendees,
		}));
	}

	fn class(&mut self, id: i64, kind: &str, day: Date, minute: i64) {
		let [starts, ends] = Self::times(day, minute, 60);
		self.classes.push(json!({
			"id": id,
			"type": kind,
			"name": "Stretching",
			"description": null,
			"startsAt": starts,
			"endsAt": ends,
			"durationInMinutes": 60,
			"capacity": 8,
			"waitlistCapacity": 2,
			"teacher": {
				"id": TEACHER,
				"firstName": "Dee",
				"lastName": "Moss",
				"pictureUrl": null,
			},
			"isRecurring": false,
			"isCancelled": false,
			"isInPerson": true,
			"isDraft": false,
			"inPersonLocation": { "id": 1, "name": "Front Street" },
			"onlineStreamPassword": "mock-credential-stream",
		}));
	}

	fn attend(&mut self, id: i64, class: i64, member: i64) {
		let held = Self::held(&mut self.members, member).unwrap();
		let place = json!({
			"id": id,
			"member": {
				"id": member,
				"firstName": held["firstName"],
				"lastName": held["lastName"],
				"email": held["email"],
				"phoneNumber": held["phoneNumber"],
			},
			"roomSpotId": null,
			"checkedIn": false,
			"ticketsBought": 1,
			"createdAt": Timestamp::from_secs(1_790_000_000 + id)
				.format_iso8601(),
			"isRecurring": false,
			"cancelledAt": null,
		});
		self.places.push((class, place));
	}

	fn held(table: &mut [Json], id: i64) -> Option<&mut Json> {
		table.iter_mut().find(|held| held["id"] == json!(id))
	}

	fn appointment(&mut self, id: i64) -> &mut Json {
		Self::held(&mut self.appointments, id).unwrap()
	}

	fn held_class(&mut self, id: i64) -> Option<&mut Json> {
		Self::held(&mut self.classes, id)
	}

	fn held_place(&mut self, id: i64) -> Option<&mut Json> {
		self.places
			.iter_mut()
			.map(|(_, place)| place)
			.find(|place| place["id"] == json!(id))
	}

	fn place(&mut self, id: i64) -> &mut Json { self.held_place(id).unwrap() }

	/// How many places at `class` are taken.
	fn taken(&self, class: &Json) -> usize {
		self.places
			.iter()
			.filter(|(at, place)| {
				json!(at) == *class && place["cancelledAt"].is_null()
			})
			.count()
	}

	/// How many places `member` has at `class`.
	fn places_of(&self, class: i64, member: i64) -> usize {
		self.places
			.iter()
			.filter(|(at, place)| {
				*at == class && place["member"]["id"] == json!(member)
			})
			.count()
	}

	/// A page of `records`, sorted as asked, by the page and the size every
	/// listing needs, past which only a param among `params` is known.
	fn page(
		parts: &RequestParts,
		mut records: Vec<Json>,
		most: usize,
		sorts: &[(&str, &str)],
		params: &[&str],
	) -> Answer {
		// 1. nothing its page does not have
		for ParamEntry { key: name, .. } in parts.params().iter() {
			let is_known = ["page", "pageSize"].contains(&name.as_str())
				|| params.contains(&name.as_str())
				|| (!sorts.is_empty()
					&& ["sortBy", "sortOrder"].contains(&name.as_str()));
			if !is_known {
				return Err(Refused::invalid(format!(
					"property {name} should not exist"
				)));
			}
		}
		let number = |name: &str| {
			parts
				.get_param(name)
				.and_then(|text| text.parse::<usize>().ok())
				.ok_or_else(|| {
					Refused::invalid(format!("{name} must be a number"))
				})
		};
		let (page, size) = (number("page")?, number("pageSize")?);
		if !(1..=most).contains(&size) {
			return Err(Refused::invalid(format!(
				"pageSize must not be greater than {most}"
			)));
		}
		// 2. in the order asked for, any where none is
		let descends = match parts.get_param("sortOrder") {
			None | Some("ASC") => false,
			Some("DESC") => true,
			_ => return Err(Refused::invalid("sortOrder must be ASC or DESC")),
		};
		match parts.get_param("sortBy") {
			Some(asked) => {
				let Some((_, field)) =
					sorts.iter().find(|(name, _)| *name == asked)
				else {
					return Err(Refused::invalid("no such sortBy"));
				};
				records.sort_by_key(|held| {
					held[field].as_str().unwrap_or_default().to_string()
				});
				if descends {
					records.reverse();
				}
			}
			None => records.reverse(),
		}
		let total = records.len();
		let payload = records
			.into_iter()
			.skip(page * size)
			.take(size)
			.collect::<Vec<_>>();
		json!({
			"pagination": {
				"page": page,
				"pageSize": size,
				"totalCount": total,
			},
			"payload": payload,
		})
		.xok()
	}

	/// Whether `held` starts between the times asked for. No page says whether
	/// either is itself between, so whoever asks is told the worst of both.
	fn is_within(parts: &RequestParts, held: &Json) -> bool {
		let time = |text: &str| Timestamp::parse_rfc3339(text).expect("a time");
		let starts = time(held["startsAt"].as_str().unwrap());
		parts
			.get_param("startAfter")
			.is_none_or(|after| starts > time(after))
			&& parts
				.get_param("startBefore")
				.is_none_or(|before| starts <= time(before))
	}

	fn is_asked(parts: &RequestParts, name: &str) -> bool {
		parts.get_param(name) == Some("true")
	}

	fn token(&self) -> String {
		format!("mock-credential-token-{}", self.tokens)
	}

	/// A login by the password flow, through the studio's client.
	fn sign_in(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		let pair = BASE64_STANDARD.encode(format!("{CLIENT}:{SECRET}"));
		if parts.headers.first_raw("authorization")
			!= Some(&format!("Basic {pair}"))
		{
			return Err(Refused::plain(401, "No such client."));
		}
		let kind = parts.headers.first_raw("content-type").unwrap_or("");
		if !kind.starts_with("application/x-www-form-urlencoded") {
			return Err(Refused::invalid("The body is not a form."));
		}
		let form = Request::get(format!(
			"https://example.com/?{}",
			core::str::from_utf8(body).unwrap()
		));
		let sent = ["grant_type", "username", "password"]
			.map(|name| form.get_param(name).unwrap_or_default().to_string());
		if sent[0] != "password" {
			return Err(Refused::invalid("No such grant."));
		}
		if sent[1..] != [USER, PASSWORD] {
			return Err(Refused::plain(
				401,
				format!("`{}` is not the password of `{}`", sent[2], sent[1]),
			));
		}
		self.tokens += 1;
		let lapses = Timestamp::now() + Duration::from_secs(3 * 60 * 60);
		json!({
			"accessToken": self.token(),
			"access_token": self.token(),
			"accessTokenExpiresAt": lapses.format_iso8601(),
			"refreshToken": "mock-credential-refresh",
			"refresh_token": "mock-credential-refresh",
		})
		.xok()
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		let path = parts.url().path().clone();
		let path = path.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let ["api", "v2", path @ ..] = path.as_slice() else {
			return Err(Refused::missing());
		};
		if path == ["auth", "token"] {
			return self.sign_in(parts, body);
		}
		let held = parts.headers.first_raw("authorization").unwrap_or("");
		if self.tokens == 0 || held != format!("Bearer {}", self.token()) {
			return Err(Refused::plain(401, "Unauthorized"));
		}
		let number = |text: &str| {
			text.parse::<i64>().map_err(|_| {
				Refused::invalid("Validation failed (numeric string expected)")
			})
		};
		let body = |fields: &[&str]| -> Answer {
			let body = serde_json::from_slice::<Json>(body)
				.map_err(|_| Refused::invalid("The body is not JSON."))?;
			for name in body.as_object().unwrap().keys() {
				if !fields.contains(&name.as_str()) {
					return Err(Refused::invalid(format!(
						"property {name} should not exist"
					)));
				}
			}
			body.xok()
		};
		let bounds = ["startAfter", "startBefore", "endAfter", "endBefore"];
		match (parts.method(), path) {
			(HttpMethod::Get, ["auth", "profile"]) => json!({
				"userId": 77,
				"email": USER,
				"firstName": "Dee",
				"lastName": "Moss",
			})
			.xok(),
			(HttpMethod::Get, ["host", "appointments", "reservations"]) => {
				let every = Self::is_asked(parts, "includeCancelled");
				let all = Self::is_asked(parts, "includeCancelledAttendees");
				let found = self
					.appointments
					.iter()
					.filter(|held| Self::is_within(parts, held))
					.filter(|held| every || held["cancelledAt"].is_null())
					.cloned()
					.map(|mut held| {
						let attendees =
							held["appointmentAttendees"].as_array_mut();
						attendees.unwrap().retain(|attendee| {
							all || attendee["attendanceStatus"] != "cancelled"
						});
						held
					})
					.collect();
				Self::page(
					parts,
					found,
					200,
					&[("startsAt", "startsAt")],
					&[bounds.as_slice(), &[
						"includeCancelled",
						"includeCancelledAttendees",
					]]
					.concat(),
				)
			}
			(HttpMethod::Get, ["host", "sessions"]) => {
				let every = Self::is_asked(parts, "includeCancelled");
				let found = self
					.classes
					.iter()
					.filter(|held| Self::is_within(parts, held))
					.filter(|held| every || held["isCancelled"] == json!(false))
					.map(|held| {
						let mut listed = held.clone();
						listed["bookingCount"] = json!(self.taken(&held["id"]));
						let fields = listed.as_object_mut().unwrap();
						fields.remove("waitlistCapacity");
						listed
					})
					.collect();
				Self::page(
					parts,
					found,
					200,
					&[
						("name", "name"),
						("startsAt", "startsAt"),
						("endsAt", "endsAt"),
					],
					&[bounds.as_slice(), &["includeCancelled"]].concat(),
				)
			}
			(HttpMethod::Get, ["host", "sessions", id]) => {
				let id = number(id)?;
				let waiting =
					self.waiting.iter().filter(|(at, _)| *at == id).count();
				let taken = self.taken(&json!(id));
				let mut class =
					self.held_class(id).ok_or(Refused::missing())?.clone();
				class.as_object_mut().unwrap().remove("type");
				class["bookingCount"] = json!(taken);
				class["waitlistBookingCount"] = json!(waiting);
				class.xok()
			}
			(HttpMethod::Get, ["host", "sessions", id, "bookings"]) => {
				let id = number(id)?;
				self.held_class(id).ok_or(Refused::missing())?;
				let every = Self::is_asked(parts, "includeCancelled");
				let found = self
					.places
					.iter()
					.filter(|(at, place)| {
						*at == id && (every || place["cancelledAt"].is_null())
					})
					.map(|(_, place)| place.clone())
					.collect();
				Self::page(parts, found, 100, &[("createdAt", "createdAt")], &[
					"includeCancelled",
				])
			}
			(
				HttpMethod::Post,
				["host", "sessions", id, "bookings", "free"],
			) => {
				let id = number(id)?;
				let asked = body(&["memberId", "createRecurringBooking"])?;
				let member = self.member_of(&asked["memberId"])?;
				self.held_class(id)
					.ok_or(Refused::coded("err-session-not-found"))?;
				self.made += 1;
				let place = self.made;
				self.attend(place, id, member);
				json!({ "sessionBookingId": place }).xok()
			}
			(
				HttpMethod::Post,
				["host", "sessions", id, "waitlist", "bookings"],
			) => {
				let id = number(id)?;
				let asked = body(&["memberId", "useBoughtMembershipIds"])?;
				let member = self.member_of(&asked["memberId"])?;
				let most = self
					.held_class(id)
					.ok_or(Refused::coded("err-session-not-found"))?["waitlistCapacity"]
					.as_u64();
				if most == Some(0) {
					return Err(Refused::coded("err-waitlist-not-allowed"));
				}
				if self.waiting.contains(&(id, member)) {
					return Err(Refused::coded(
						"err-member-already-on-waitlist",
					));
				}
				let waiting =
					self.waiting.iter().filter(|(at, _)| *at == id).count();
				if most.is_some_and(|most| waiting as u64 >= most) {
					return Err(Refused::coded("err-waitlist-full"));
				}
				self.waiting.push((id, member));
				self.made += 1;
				json!({ "waitlistBookingId": self.made }).xok()
			}
			(
				method @ (HttpMethod::Post | HttpMethod::Delete),
				["host", "session-bookings", id, "check-in"],
			) => {
				let place =
					self.held_place(number(id)?).ok_or(Refused::missing())?;
				place["checkedIn"] = json!(*method == HttpMethod::Post);
				Json::Null.xok()
			}
			(HttpMethod::Delete, ["host", "session-bookings", id]) => {
				let id = number(id)?;
				let fields =
					["refund", "disableNotifications", "isLateCancellation"];
				let asked = body(&fields)?;
				if fields.iter().any(|field| !asked[field].is_boolean()) {
					return Err(Refused::invalid("must be a boolean value"));
				}
				let place = self.held_place(id).ok_or(Refused::missing())?;
				if !place["cancelledAt"].is_null() {
					return Err(Refused::invalid("It is canceled already."));
				}
				place["cancelledAt"] = json!("2026-12-20T00:00:00.000Z");
				if asked["disableNotifications"] == json!(false) {
					self.notices.push(id);
				}
				self.canceled.push(asked);
				Json::Null.xok()
			}
			(HttpMethod::Get, ["host", "members"]) => {
				let text = parts.get_param("query").unwrap_or_default();
				let text = text.to_lowercase();
				let found = self
					.members
					.iter()
					.filter(|held| {
						["firstName", "lastName", "email"].iter().any(|field| {
							let held = held[field].as_str().unwrap_or_default();
							held.to_lowercase().contains(&text)
						})
					})
					.cloned()
					.collect();
				Self::page(
					parts,
					found,
					100,
					&[("firstSeenAt", "firstSeen"), ("email", "email")],
					&["query"],
				)
			}
			(HttpMethod::Post, ["host", "members"]) => {
				let asked = body(&[
					"email",
					"firstName",
					"lastName",
					"phoneNumber",
					"homeLocationId",
				])?;
				let [email, first, last] = ["email", "firstName", "lastName"]
					.map(|field| asked[field].as_str().unwrap_or_default());
				if !email.contains('@') || first.is_empty() || last.is_empty() {
					return Err(Refused::invalid("A field is missing."));
				}
				// it says nothing of an address somebody has
				self.made += 1;
				self.join(
					self.made,
					email,
					first,
					last,
					asked["phoneNumber"].clone(),
				);
				json!({ "memberId": self.made }).xok()
			}
			(HttpMethod::Get, ["host", "members", id]) => {
				let id = number(id)?;
				Self::held(&mut self.members, id)
					.cloned()
					.ok_or(Refused::missing())
			}
			(HttpMethod::Put, ["host", "members", id, field]) => {
				let id = number(id)?;
				let fields: &[&str] = match *field {
					"name" => &["firstName", "lastName"],
					"phone-number" => &["phoneNumber"],
					"email" => &["email"],
					_ => return Err(Refused::missing()),
				};
				let asked = body(fields)?;
				let held = Self::held(&mut self.members, id)
					.ok_or(Refused::missing())?;
				for field in fields {
					if asked[field].as_str().is_none_or(str::is_empty) {
						return Err(Refused::invalid("A field is missing."));
					}
					held[field] = asked[field].clone();
				}
				Json::Null.xok()
			}
			(HttpMethod::Delete, ["host", "members", id, "phone-number"]) => {
				let id = number(id)?;
				Self::held(&mut self.members, id).ok_or(Refused::missing())?
					["phoneNumber"] = Json::Null;
				Json::Null.xok()
			}
			(HttpMethod::Get, ["host", "members", id, "appointments"]) => {
				let id = number(id)?;
				Self::held(&mut self.members, id).ok_or(Refused::missing())?;
				let every = Self::is_asked(parts, "includeCancelled");
				let mut found = Vec::new();
				for held in &self.appointments {
					let mut held = held.clone();
					let fields = held.as_object_mut().unwrap();
					let attendees =
						fields.remove("appointmentAttendees").unwrap();
					// their part as it stands, by its own id and no other
					let part = attendees
						.as_array()
						.unwrap()
						.iter()
						.filter(|part| part["memberId"] == json!(id))
						.max_by_key(|part| {
							part["attendanceStatus"] != "cancelled"
						});
					let Some(mut part) = part.cloned() else {
						continue;
					};
					let is_off = part["attendanceStatus"] == "cancelled"
						|| !fields["cancelledAt"].is_null();
					part.as_object_mut().unwrap().remove("memberId");
					fields.insert("member".into(), part);
					if every || !is_off {
						found.push(held);
					}
				}
				Self::page(
					parts,
					found,
					200,
					&[("startsAt", "startsAt")],
					&[bounds.as_slice(), &["includeCancelled"]].concat(),
				)
			}
			(
				HttpMethod::Get,
				["host", "members", id, "bought-memberships", "active"],
			) => {
				let id = number(id)?;
				Self::held(&mut self.members, id).ok_or(Refused::missing())?;
				let frozen = Self::is_asked(parts, "includeFrozen");
				let found = self
					.passes
					.iter()
					.filter(|held| {
						id == ADA && (frozen || held["isFrozen"] == false)
					})
					.rev()
					.cloned()
					.collect();
				Self::page(parts, found, 200, &[], &["includeFrozen"])
			}
			_ => Err(Refused::missing()),
		}
	}

	fn member_of(&self, id: &Json) -> std::result::Result<i64, Refused> {
		match self.members.iter().any(|held| held["id"] == *id) {
			true => Ok(id.as_i64().unwrap()),
			false => Err(Refused::coded("err-member-not-found")),
		}
	}
}

impl VendorMock for MockMomence {
	fn install(&self, app: &mut App) { app.add_plugins(MomencePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.studio().answer(&parts, &body) {
				// a change is answered with nothing at all
				Ok(Json::Null) => Response::ok(),
				Ok(answer) => Response::from_status_body(
					StatusCode::OK,
					answer.to_string(),
					MediaType::Json,
				),
				Err(refused) => Self::refusal(&refused),
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let (status, says) = match refusal {
			MockRefusal::LapsedToken => (401, "Unauthorized"),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				(403, "Forbidden resource")
			}
			MockRefusal::NotFound => (404, "Not found."),
			MockRefusal::Unavailable => (503, "Try again."),
			MockRefusal::Throttled { .. } => (429, "Too many requests."),
			// no page has an allowance, and a page is a number
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::refusal(&Refused::plain(status, says)).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut studio = self.studio();
		match event {
			MockEvent::Arrives { .. } => {
				studio.made += 1;
				let id = studio.made;
				studio.attend(id, SOON_CLASS, ADA);
			}
			MockEvent::Changes { .. } => {
				studio.place(SOON_PLACE)["checkedIn"] = json!(true);
			}
			MockEvent::Vanishes { .. } => {
				studio.appointments.retain(|held| held["id"] != json!(SOON));
			}
		}
	}
}

mod test {
	use super::*;

	/// The studio's account, and what `product` says of its desk.
	fn scene(product: &str) -> String {
		format!(
			r#"<MomenceAccount bx:ref="studio" name="studio" client_id="{CLIENT}" secret="client" login="login" hook_secret="hook"/>
			<Momence account=$entity:studio zone="{ZONE}" {product}/>"#
		)
	}

	fn transport(mock: &MockMomence) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_trade("/api/v2/auth/token")
			.with_secret("client", SECRET)
			.with_secret("login", format!("{USER}:{PASSWORD}"))
			.with_secret("hook", HOOK_SECRET)
	}

	/// Run `func` over `mock`, with `product` said of its desk.
	async fn with_scene<Func, Fut>(
		mock: &MockMomence,
		product: &str,
		func: Func,
	) where
		Func: 'static + Send + FnOnce(MockScene) -> Fut,
		Fut: 'static + Send + Future<Output = Result>,
	{
		transport(mock).run(&scene(product), func).await.unwrap();
	}

	fn appointment(member: i64, id: i64) -> BookingId {
		BookingId::parse(&format!("appointment-{member}-{id}")).unwrap()
	}

	fn place(class: i64, id: i64) -> BookingId {
		BookingId::parse(&format!("{class}:{id}")).unwrap()
	}

	fn contact(id: i64) -> ContactId {
		ContactId::parse(&id.to_string()).unwrap()
	}

	fn days() -> DateRange {
		let first = MockStudio::first();
		DateRange::days(first, first.add_days(9)).unwrap()
	}

	fn text(text: &str) -> Option<SmolStr> { Some(text.into()) }

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_bookings() {
		let mock = MockMomence::default();
		let told = mock.clone();
		let open = MockStudio::first().add_days(20);
		let ids = BookingsMockIds {
			days: days(),
			bookings: (0..APPOINTMENTS)
				.map(|index| {
					appointment([ADA, BO, CY][index as usize % 3], index + 1)
				})
				.chain([
					appointment(ADA, SHARED),
					appointment(BO, SHARED),
					appointment(CY, SHARED),
					appointment(ADA, CALLED_OFF),
					appointment(ADA, LATE),
				])
				.chain(PLACES.map(|id| place(CLASS, id)))
				.chain([place(CLASS, LEFT)])
				.chain(
					(1..CLASSES)
						.map(|index| place(CLASS + index, 9_100 + index)),
				)
				.collect(),
			outside: appointment(ADA, AFTER),
			canceled: Some(place(CLASS, LEFT)),
			open: PLACES.map(|id| place(CLASS, id)).to_vec(),
			guest: Guest {
				contact: Some(contact(ADA)),
				name: text("Ada Hill"),
				email: text("ada@example.com"),
				phone: text("+61255500001"),
			},
			channel: None,
			requests: Vec::new(),
			free: EventSpan::Times(
				TimeSpan::new(
					ZonedTime::new(
						MockStudio::time(open, 0),
						MockStudio::zone(),
					),
					ZonedTime::new(
						MockStudio::time(open, 60),
						MockStudio::zone(),
					),
				)
				.unwrap(),
			),
			missing: place(CLASS, 999_999),
			told: Arc::new(move |id: &BookingId| {
				let id = id.as_str().rsplit(':').next().unwrap();
				let id = id.parse::<i64>().unwrap();
				told.studio()
					.notices
					.iter()
					.filter(|held| **held == id)
					.count()
			}),
		};
		with_scene(&mock, r#"verbs=["bookings"]"#, async move |scene| {
			let bookings = scene.handle::<Bookings>().await?;
			Bookings::run(bookings, scene.mock.clone(), ids).await
		})
		.await;
		// none given their money back, and none held to have left late
		let studio = mock.studio();
		studio.canceled.is_empty().xpect_false();
		for asked in &studio.canceled {
			asked["refund"].clone().xpect_eq(json!(false));
			asked["isLateCancellation"].clone().xpect_eq(json!(false));
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let ids = ContactMockIds {
			contacts: (1..=MEMBERS).map(contact).collect(),
			archived: None,
			contact: contact(BO),
			email: "bo@example.com".into(),
			details: ContactDetails {
				given_name: text("Tay"),
				family_name: text("Lowe"),
				email: text("tay@example.com"),
				phone: text("+61 2 5550 0099"),
				..default()
			},
		};
		with_scene(&default(), r#"verbs=["contacts"]"#, async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await;
	}

	/// All that is needed is asked for before anybody is made, and an address
	/// somebody has is told of, Momence taking it twice.
	#[beet::test]
	async fn makes_nobody_twice() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["contacts"]"#, async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let whole = ContactDetails {
				given_name: text("Bo"),
				family_name: text("Reed"),
				email: text(" BO@example.com"),
				..default()
			};
			let refused = async |details: ContactDetails| -> BevyError {
				contacts
					.create(details, CallToken::mint())
					.await
					.unwrap_err()
			};
			refused(whole.clone())
				.await
				.downcast_ref::<ContactError>()
				.xpect_eq(Some(&ContactError::Taken {
					field: "email".into(),
				}));
			for (field, details) in [
				("given_name", ContactDetails {
					given_name: None,
					..whole.clone()
				}),
				("family_name", ContactDetails {
					family_name: text(" "),
					..whole.clone()
				}),
				("email", ContactDetails {
					email: None,
					..whole.clone()
				}),
			] {
				refused(details)
					.await
					.downcast_ref::<ContactError>()
					.xpect_eq(Some(&ContactError::Missing {
						field: field.into(),
					}));
			}
			(studio.studio().members.len() as i64).xpect_eq(MEMBERS);
			// nor is one given another's address, or left with no name
			for (update, expected) in [
				(
					ContactUpdate {
						phone: FieldUpdate::Set("+61255500077".into()),
						email: FieldUpdate::Set("Ada@example.com".into()),
						..default()
					},
					ContactError::Taken {
						field: "email".into(),
					},
				),
				(
					ContactUpdate {
						family_name: FieldUpdate::Clear,
						..default()
					},
					ContactError::Missing {
						field: "family_name".into(),
					},
				),
			] {
				contacts
					.update(contact(BO), update)
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.xpect_eq(Some(&expected));
			}
			let held = contacts.get(contact(BO)).await?.unwrap().details;
			held.phone.xpect_none();
			held.email.xpect_eq(text("bo@example.com"));
			// their own, written otherwise, is theirs to have
			contacts
				.update(contact(BO), ContactUpdate {
					email: FieldUpdate::Set("Bo@Example.com".into()),
					..default()
				})
				.await?
				.details
				.email
				.xpect_eq(text("Bo@Example.com"));
			OK
		})
		.await;
	}

	/// A member is changed a call at a time, so one refused halfway says what
	/// the others did.
	#[beet::test]
	async fn says_what_was_changed() {
		with_scene(&default(), r#"verbs=["contacts"]"#, async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let update = || ContactUpdate {
				given_name: FieldUpdate::Set("Bobbie".into()),
				phone: FieldUpdate::Set("+61255500077".into()),
				..default()
			};
			// read, then the name, and the phone refused
			scene
				.mock
				.fail_after(2, MockFault::Refuse(MockRefusal::Forbidden));
			let refused =
				contacts.update(contact(BO), update()).await.unwrap_err();
			MomenceClient::refusal(&refused)
				.xpect_eq(Some(ApiFailureKind::OutcomeUnknown));
			refused
				.to_string()
				.xpect_contains("their name was changed")
				.xpect_contains("their phone was not");
			let held = contacts.get(contact(BO)).await?.unwrap().details;
			held.given_name.xpect_eq(text("Bobbie"));
			held.phone.xpect_none();
			OK
		})
		.await;
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		with_scene(&default(), r#"watch=["bookings"]"#, async |scene| {
			let feed = scene.feed("bookings").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await;
	}

	/// Who is at a class is asked of one that is near, of one whose count
	/// moved and of one a webhook told of, and of no other.
	#[beet::test]
	async fn feeds_what_differs() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"watch=["bookings"]"#, async move |scene| {
			let feed = scene.feed("bookings").await?;
			let hook = scene.hook().await?;
			let asked = || {
				let end = format!("/host/sessions/{FAR_CLASS}/bookings");
				scene
					.mock
					.calls()
					.iter()
					.filter(|call| call.path.ends_with(&end))
					.count()
			};
			feed.pass().await?.landed.xpect_eq(0);
			asked().xpect_eq(1);
			// 1. checked in, tomorrow, which moves no count
			let resource = SmolStr::new("bookings");
			scene.mock.happen(MockEvent::Changes { resource });
			feed.pass().await?.landed.xpect_eq(1);
			asked().xpect_eq(1);
			// 2. somebody joined, and nobody else there is told of
			studio.studio().attend(9_300, FAR_CLASS, ADA);
			feed.pass().await?.landed.xpect_eq(2);
			asked().xpect_eq(2);
			// 3. one left as another joined, unseen until a webhook says so
			studio.studio().place(9_300)["cancelledAt"] =
				json!("2026-12-20T00:00:00.000Z");
			studio.studio().attend(9_301, FAR_CLASS, CY);
			feed.pass().await?.landed.xpect_eq(2);
			asked().xpect_eq(2);
			let (parts, body) = MockMomence::delivery(
				HOOK_SECRET,
				"session-booked",
				json!({ "sessionId": FAR_CLASS, "sessionBookingId": 9_301 }),
			)
			.into_parts();
			hook.hook.read(parts, body.into_bytes().await?).await?;
			// nor is it forgotten by a look that failed
			scene
				.mock
				.fail_after(1, MockFault::Refuse(MockRefusal::Forbidden));
			feed.pass().await.unwrap_err();
			feed.pass().await?.landed.xpect_eq(4);
			asked().xpect_eq(3);
			// 4. which is said once
			feed.pass().await?.landed.xpect_eq(4);
			asked().xpect_eq(3);
			OK
		})
		.await;
	}

	/// A delivery proves itself by the secret the dashboard showed, and wakes
	/// the feed only where it is about a class, whichever way it is written.
	#[beet::test]
	async fn takes_its_deliveries() {
		with_scene(&default(), r#"watch=["bookings"]"#, async move |scene| {
			let hook = scene.hook().await?;
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: MockMomence::delivery(
						HOOK_SECRET,
						"session-booked",
						json!({ "sessionId": CLASS }),
					),
					old: None,
				})
				.await?;
			for (event, wakes) in [
				("session-booking-cancelled", true),
				("session.booked", true),
				("session-updated", true),
				("session-created", true),
				("member-created", false),
			] {
				let (parts, body) =
					MockMomence::delivery(HOOK_SECRET, event, json!({}))
						.into_parts();
				match hook.hook.read(parts, body.into_bytes().await?).await? {
					HookDelivery::Wake => true,
					HookDelivery::Changes(changes) => !changes.is_empty(),
					_ => bevybail!("a delivery is no question"),
				}
				.xpect_eq(wakes);
			}
			// pasted already, so there is nothing to do but by hand
			let base = Url::parse("https://example.com")?;
			hook.register(base.clone()).await?;
			hook.hook
				.unregister(hook.url(base))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("Webhooks Configuration");
			OK
		})
		.await;
		// 2. and one with none yet says where it is made
		transport(&default())
			.run(
				&scene(r#"watch=["bookings"]"#)
					.replace(r#"hook_secret="hook""#, ""),
				async |scene| {
					let hook = scene.hook().await?;
					hook.register(Url::parse("https://example.com")?)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("Webhooks Configuration")
						.xpect_contains("`hook_secret`");
					OK
				},
			)
			.await
			.unwrap();
	}

	/// Each way a place and an appointment can stand.
	#[beet::test]
	async fn reads_who_came() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["bookings"]"#, async move |scene| {
			let bookings = scene.handle::<Bookings>().await?;
			let status = async |id: BookingId| -> Result<BookingStatus> {
				bookings.get(id).await?.unwrap().status.xok()
			};
			let ends = |ago: Duration, id: i64, is_class: bool| {
				let end = Timestamp::now() - ago;
				let start = end - Duration::from_secs(60 * 60);
				let mut studio = studio.studio();
				let held = match is_class {
					true => studio.held_class(id).unwrap(),
					false => studio.appointment(id),
				};
				held["startsAt"] = json!(start.format_iso8601());
				held["endsAt"] = json!(end.format_iso8601());
			};
			let minutes = |count: u64| Duration::from_secs(count * 60);
			// 1. a class
			let ada = place(CLASS, PLACES[0]);
			let bo = place(CLASS, PLACES[1]);
			studio.studio().place(PLACES[0])["checkedIn"] = json!(true);
			status(ada.clone()).await?.xpect_eq(BookingStatus::Started);
			ends(minutes(30), CLASS, true);
			status(ada.clone()).await?.xpect_eq(BookingStatus::Finished);
			// told of as missed two hours after it, and not before
			status(bo.clone()).await?.xpect_eq(BookingStatus::Confirmed);
			ends(minutes(121), CLASS, true);
			status(bo.clone()).await?.xpect_eq(BookingStatus::NoShow);
			status(ada.clone()).await?.xpect_eq(BookingStatus::Finished);
			studio.studio().held_class(CLASS).unwrap()["isCancelled"] =
				json!(true);
			status(ada).await?.xpect_eq(BookingStatus::Canceled);
			// one asked twice, the first reply lost, which is refused again
			scene.mock.fail_after(2, MockFault::LoseReply);
			bookings
				.cancel(place(CLASS + 1, 9_101), Cancellation {
					reason: default(),
					notice: None,
				})
				.await?;
			// 2. an appointment
			let cy = appointment(CY, SHARED);
			status(cy.clone()).await?.xpect_eq(BookingStatus::Started);
			status(appointment(BO, SHARED))
				.await?
				.xpect_eq(BookingStatus::Canceled);
			// who left and came back, in a list as by itself
			status(appointment(ADA, SHARED))
				.await?
				.xpect_eq(BookingStatus::Confirmed);
			let mut page = None;
			let listed = loop {
				let found = bookings.list(days(), page).await?;
				let ada = appointment(ADA, SHARED);
				match found.items.into_iter().find(|held| held.id == ada) {
					Some(found) => break found,
					None => page = Some(found.next.unwrap()),
				}
			};
			listed.status.xpect_eq(BookingStatus::Confirmed);
			status(appointment(ADA, CALLED_OFF))
				.await?
				.xpect_eq(BookingStatus::Canceled);
			ends(minutes(30), SHARED, false);
			status(cy).await?.xpect_eq(BookingStatus::Finished);
			studio.studio().appointment(SOON)["appointmentAttendees"][0]
				["attendanceStatus"] = json!("lateArrival");
			status(appointment(ADA, SOON))
				.await?
				.xpect_eq(BookingStatus::Unknown("lateArrival".into()));
			OK
		})
		.await;
	}

	/// No page says what canceling a booking of several tickets does, so none
	/// is canceled.
	#[beet::test]
	async fn cancels_no_tickets_of_others() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["bookings"]"#, async move |scene| {
			let bookings = scene.handle::<Bookings>().await?;
			studio.studio().place(PLACES[0])["ticketsBought"] = json!(3);
			bookings
				.cancel(place(CLASS, PLACES[0]), Cancellation {
					reason: default(),
					notice: None,
				})
				.await
				.unwrap_err()
				.downcast_ref::<BookingError>()
				.xpect_eq(Some(&BookingError::Shared));
			studio.studio().canceled.xpect_empty();
			OK
		})
		.await;
	}

	/// What an appointment is of, its guest whole though its page names them
	/// alone, and what it costs only where that says in what.
	#[beet::test]
	async fn reads_an_appointment() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["bookings"]"#, async move |scene| {
			let bookings = scene.handle::<Bookings>().await?;
			let held = bookings.get(appointment(ADA, LATE)).await?.unwrap();
			held.guest.email.xpect_eq(text("ada@example.com"));
			held.total.xpect_eq(Some(Money::parse_decimal(
				"45.50",
				Currency::parse("AUD")?,
			)?));
			let Reserved::Appointment {
				service,
				span,
				with,
			} = held.reserved
			else {
				bevybail!("it is an appointment");
			};
			service.as_str().xpect_eq("service:5");
			span.start.at.xpect_eq(MockStudio::time(
				MockStudio::first().add_days(9),
				23 * 60,
			));
			with.xpect_eq(vec![PractitionerId::parse("23")?]);
			let bare = bookings.get(appointment(ADA, 1)).await?.unwrap();
			bare.total.xpect_none();
			// nor one written no way known here, which fails nothing else
			studio.studio().appointment(1)["currency"] = json!("$");
			let odd = bookings.get(appointment(ADA, 1)).await?.unwrap();
			odd.total.xpect_none();
			// a class of the same number is another service
			let class = bookings.get(place(CLASS, PLACES[0])).await?.unwrap();
			let Reserved::Appointment { service, .. } = class.reserved else {
				bevybail!("a place is at a time");
			};
			service.as_str().xpect_eq(format!("class:{CLASS}"));
			// and is canceled in the dashboard
			let before = scene.mock.calls().len();
			bookings
				.cancel(appointment(ADA, LATE), Cancellation {
					reason: default(),
					notice: None,
				})
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("canceled in the dashboard");
			scene.mock.calls().len().xpect_eq(before);
			OK
		})
		.await;
	}

	/// Classes by page, and one with how many wait.
	#[beet::test]
	async fn reads_classes() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["momence"]"#, async move |scene| {
			let client = scene.own::<MomenceClient>().await?;
			ContractChecks::new(&scene.mock)
				.read("classes", || {
					let client = client.clone();
					Box::pin(async move { client.classes(days(), None).await })
				})
				.await?;
			let page = client.classes(days(), None).await?;
			// those of the days, the term among them
			page.items.len().xpect_eq(CLASSES as usize + 1);
			page.next.xpect_none();
			let class =
				page.items.iter().find(|class| class.id == CLASS).unwrap();
			class.kind.xpect_eq(text("fitness"));
			class.booked.xpect_eq(Some(4));
			class.waiting.xpect_none();
			studio.studio().waiting.push((CLASS, CY));
			let class = client.class(CLASS).await?.unwrap();
			(class.waiting, class.waiting_capacity)
				.xpect_eq((Some(1), Some(2)));
			(class.teacher, class.place)
				.xpect_eq((text("Dee Moss"), text("Front Street")));
			let bare = client.class(CLASS + 1).await?.unwrap();
			(bare.capacity, bare.teacher, bare.place)
				.xpect_eq((None, None, None));
			client.class(999_999).await?.xpect_none();
			// nothing answers with what lets anybody in
			serde_json::to_string(&page)?
				.xnot()
				.xpect_contains("mock-credential");
			OK
		})
		.await;
	}

	/// Past the most a page holds, of classes and of who is at one.
	#[beet::test(timeout_ms = 30_000)]
	async fn reads_every_page() {
		const MORE: i64 = 230;
		let mock = MockMomence::default();
		for index in 0..MORE {
			let mut studio = mock.studio();
			let day = MockStudio::first().add_days(index % 10);
			studio.class(20_000 + index, "fitness", day, index);
			studio.attend(30_000 + index, FAR_CLASS, ADA);
		}
		with_scene(&mock, r#"verbs=["momence"]"#, async move |scene| {
			let client = scene.own::<MomenceClient>().await?;
			let checks = ContractChecks::new(&scene.mock);
			let classes = checks
				.pages("classes", |page| {
					let client = client.clone();
					Box::pin(async move { client.classes(days(), page).await })
				})
				.await?;
			(classes.len() as i64).xpect_eq(CLASSES + 1 + MORE);
			classes
				.is_sorted_by_key(|class| class.span.start.at)
				.xpect_true();
			let mut at = client
				.places(FAR_CLASS)
				.await?
				.iter()
				.map(|place| place.id)
				.collect::<Vec<_>>();
			at.sort();
			at.dedup();
			(at.len() as i64).xpect_eq(1 + MORE);
			OK
		})
		.await;
	}

	/// The names, what is left and what is used, a limit on both classes and
	/// appointments before one on either.
	#[beet::test]
	async fn reads_passes() {
		with_scene(&default(), r#"verbs=["momence"]"#, async |scene| {
			let client = scene.own::<MomenceClient>().await?;
			let checks = ContractChecks::new(&scene.mock);
			let ask = |member: i64| {
				let client = client.clone();
				Box::pin(async move { client.passes(member).await })
					as Reply<Vec<MomencePass>>
			};
			checks.read("passes", || ask(ADA)).await?;
			checks.missing_parent("passes", || ask(ADA)).await?;
			let mut passes = ask(ADA).await?;
			passes.sort_by_key(|pass| pass.id);
			let [monthly, held, gift] = passes.as_slice() else {
				bevybail!("there are three");
			};
			monthly.name.xpect_eq(text("Eight a month"));
			monthly
				.end
				.xpect_eq(Timestamp::parse_rfc3339("2027-01-01T00:00:00Z"));
			(monthly.used.clone(), monthly.limit.clone())
				.xpect_eq((Some(3.into()), Some(8.into())));
			(held.used.clone(), held.limit.clone())
				.xpect_eq((Some(1.into()), Some(4.into())));
			// appointments have a limit of their own where it is not shared
			(
				monthly.appointments_used.clone(),
				monthly.appointments_limit.clone(),
			)
				.xpect_eq((Some(1.into()), Some(2.into())));
			held.appointments_limit.xpect_none();
			(held.frozen, held.name.clone()).xpect_eq((true, None));
			gift.money_left.xpect_eq(serde_json::Number::from_f64(42.5));
			ask(BO).await?.xpect_empty();
			OK
		})
		.await;
	}

	/// Members to act on, one to each act, none at the first class.
	fn newcomer(act: usize) -> i64 { 20 + act as i64 }

	#[beet::test(timeout_ms = 60_000)]
	async fn acts_conform() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["momence"]"#, async move |scene| {
			let checks = ContractChecks::new(&scene.mock);
			let client = scene.own::<MomenceClient>().await?;
			let receipts =
				CallReceipts::new(scene.tables().await?, Momence::ID, "studio");
			let told = |count: usize| -> Reply<usize> {
				Box::pin(async move { count.xok() })
			};
			studio.studio().held_class(FAR_CLASS).unwrap()["waitlistCapacity"] =
				Json::Null;
			checks
				.act(
					"add to class",
					false,
					|act, token| {
						client.add(&receipts, CLASS, newcomer(act), token)
					},
					|act| told(studio.studio().places_of(CLASS, newcomer(act))),
				)
				.await?;
			checks
				.act(
					"wait for class",
					false,
					|act, token| {
						client.wait_for(
							&receipts,
							FAR_CLASS,
							newcomer(act),
							token,
						)
					},
					|act| {
						let member = newcomer(act);
						let studio = studio.studio();
						let waiting = studio.waiting.iter();
						told(
							waiting
								.filter(|held| **held == (FAR_CLASS, member))
								.count(),
						)
					},
				)
				.await?;
			OK
		})
		.await;
	}

	/// What Momence would do without a word, and what it refuses.
	#[beet::test]
	async fn refuses_a_place() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["momence"]"#, async move |scene| {
			let client = scene.own::<MomenceClient>().await?;
			let receipts =
				CallReceipts::new(scene.tables().await?, Momence::ID, "studio");
			let add = async |class: i64, member: i64| {
				client
					.add(&receipts, class, member, CallToken::mint())
					.await
					.unwrap_err()
					.xmap(|err| MomenceClient::refusal(&err))
			};
			let wait = async |class: i64, member: i64| {
				client
					.wait_for(&receipts, class, member, CallToken::mint())
					.await
			};
			let conflict = Some(ApiFailureKind::Conflict);
			let missing = Some(ApiFailureKind::NotFound);
			let before = studio.studio().places.len();
			// 1. there already, canceled, over, or none such
			add(CLASS, ADA).await.xpect_eq(conflict);
			studio.studio().held_class(CLASS + 1).unwrap()["isCancelled"] =
				json!(true);
			add(CLASS + 1, ADA).await.xpect_eq(conflict);
			studio.studio().held_class(CLASS + 2).unwrap()["endsAt"] =
				json!("2026-12-01T00:00:00.000Z");
			add(CLASS + 2, ADA).await.xpect_eq(conflict);
			add(999_999, ADA).await.xpect_eq(missing);
			add(CLASS, 999_999).await.xpect_eq(missing);
			studio.studio().places.len().xpect_eq(before);
			// 2. one who left may come back
			client
				.add(&receipts, CLASS, 5, CallToken::mint())
				.await?
				.booking
				.as_str()
				.xpect_starts_with(format!("{CLASS}:"));
			// 3. as many wait as may
			for member in [30, 31] {
				wait(CLASS, member).await?;
			}
			for member in [30, 32] {
				let refused = wait(CLASS, member).await.unwrap_err();
				MomenceClient::refusal(&refused).xpect_eq(conflict);
			}
			studio.studio().held_class(FAR_CLASS).unwrap()["waitlistCapacity"] =
				json!(0);
			let refused = wait(FAR_CLASS, ADA).await.unwrap_err();
			MomenceClient::refusal(&refused)
				.xpect_eq(Some(ApiFailureKind::Forbidden));
			OK
		})
		.await;
	}

	/// Said twice of anybody, and taken back.
	#[beet::test(timeout_ms = 30_000)]
	async fn checks_in() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["momence"]"#, async move |scene| {
			let client = scene.own::<MomenceClient>().await?;
			let ada = place(CLASS, PLACES[0]);
			let is_in =
				|| studio.studio().place(PLACES[0])["checkedIn"] == json!(true);
			for has_come in [true, true, false, false] {
				client.check_in(&ada, has_come).await?;
				is_in().xpect_eq(has_come);
			}
			// a write whose reply is lost, done and then seen to be
			scene.mock.fail_after(2, MockFault::LoseReply);
			client.check_in(&ada, true).await?;
			is_in().xpect_true();
			for (booking, says) in [
				(appointment(ADA, LATE), "checked in in the dashboard"),
				(place(CLASS, 999_999), "there is no place"),
			] {
				client
					.check_in(&booking, true)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(says);
			}
			OK
		})
		.await;
	}

	/// The line whoever is asked to consent is shown.
	#[beet::test]
	async fn shows_what_it_would_do() {
		with_scene(&default(), r#"verbs=["momence"]"#, async |scene| {
			let tag = scene
				.world()
				.with_state::<Query<Entity, With<Momence>>, _>(|tags| {
					tags.single().unwrap()
				})
				.await;
			let tag = scene.world().entity(tag);
			macro_rules! shown {
				($describe:ident, $call:expr) => {
					tag.call_detached(
						MomenceClient::$describe.into_action(),
						Request::post($call),
					)
					.await?
					.as_str()
				};
			}
			const WHEN: &str = "`Stretching`, 2040-03-26T00:00:00+11:00 to \
			                    2040-03-26T01:00:00+11:00, 4 of its 8 places \
			                    taken";
			shown!(describe_add, format!("x?class={CLASS}&member=5"))
				.xpect_eq(format!("a free place for Member5 Moss at {WHEN}"));
			shown!(describe_wait, format!("x?class={CLASS}&member=5"))
				.xpect_eq(format!(
					"Member5 Moss waiting for {WHEN}. Should a place come \
					 free, a pass of theirs pays for it"
				));
			shown!(describe_place, format!("x?booking={CLASS}:{}", PLACES[0]))
				.xpect_eq(format!("Ada Hill at {WHEN}"));
			// no count is told of a class with no limit
			shown!(describe_add, format!("x?class={}&member=5", CLASS + 1))
				.xnot()
				.xpect_contains("places");
			OK
		})
		.await;
	}

	/// One token is traded for however much is asked, and a wrong password says
	/// so with neither it nor the client's secret, and is not repeated.
	#[beet::test]
	async fn signs_in_as_staff() {
		let mock = MockMomence::default();
		let studio = mock.clone();
		with_scene(&mock, r#"verbs=["contacts"]"#, async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			for _ in 0..2 {
				contacts.get(contact(ADA)).await?;
			}
			studio.studio().tokens.xpect_eq(1);
			OK
		})
		.await;
		for (login, says) in [
			(
				format!("{USER}:mock-credential-wrong"),
				"is not the password of",
			),
			("nobody".into(), "a username and a password joined by `:`"),
			("nobody:".into(), "a username and a password joined by `:`"),
		] {
			MockTransport::new(MockMomence::default())
				.with_trade("/api/v2/auth/token")
				.with_secret("client", SECRET)
				.with_secret("login", login)
				.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
					let contacts = scene.handle::<ContactBook>().await?;
					let refused = contacts.get(contact(ADA)).await.unwrap_err();
					refused
						.to_string()
						.as_str()
						.xpect_contains(says)
						.xnot()
						.xpect_contains("mock-credential");
					OK
				})
				.await
				.unwrap();
		}
	}
}
