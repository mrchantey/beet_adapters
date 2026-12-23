//! [`MockCliniko`], one practice on Cliniko, and the suites run over it.
//!
//! Written from Cliniko's own
//! [schema](https://docs.api.cliniko.com/_bundle/openapi.yaml), and from
//! [its introduction](https://docs.api.cliniko.com/), which has how a list is
//! filtered, paged and paced.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const HOST: &str = "https://api.au1.cliniko.com/v1";
/// Where the practice is, and its user.
const SYDNEY: &str = "Australia/Sydney";
/// Where its second clinic is, two hours behind or three.
const PERTH: &str = "Australia/Perth";
const CROWN: i64 = 1;
const HARBOR: i64 = 2;
const CLOSED: i64 = 3;

const CONSULT: i64 = 1;
const CLASS: i64 = 2;
/// Sold by the practice's own desk alone, by a deposit, and no more.
const UNSOLD: [i64; 3] = [3, 4, 5];

/// Who has the appointments listed, and who has none.
const BUSY: i64 = 20;
const FREE: i64 = 21;
/// Free at the second clinic.
const REMOTE: i64 = 22;
const TEACHER: i64 = 23;

/// How many appointments make three pages of a hundred.
const MANY: i64 = 230;
const CANCELED: i64 = 40;
/// The first class, its first place and one given up.
const SHARED: i64 = 500;
const PLACE: i64 = 9001;
const LEFT: i64 = 9002;
/// The last hour of the last day in Perth, the next day in Sydney.
const LATE: i64 = 501;
/// The day before the first in Perth, the first in Sydney.
const EARLY: i64 = 502;
const BLOCK: i64 = 503;
const REMOVED: i64 = 504;
const AFTER: i64 = 505;

/// A clone is the same practice.
#[derive(Clone)]
struct MockCliniko(Arc<Mutex<MockPractice>>);

/// Each record as Cliniko answers it, a booking of any kind among one table.
struct MockPractice {
	bookings: Vec<Json>,
	attendees: Vec<Json>,
	patients: Vec<Json>,
	made: i64,
}

/// The status of a refusal, and what is wrong with a field.
struct Refused(StatusCode, Option<(&'static str, &'static str)>);

type Answer = std::result::Result<(StatusCode, Json), Refused>;

impl Refused {
	const MISSING: Self = Self(StatusCode::NOT_FOUND, None);

	fn invalid(field: &'static str, wrong: &'static str) -> Self {
		Self(StatusCode::new(422), Some((field, wrong)))
	}
}

impl MockCliniko {
	fn practice(&self) -> MutexGuard<'_, MockPractice> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(status: StatusCode, body: &Json) -> Response {
		match status {
			StatusCode::NO_CONTENT => Response::from_status(status),
			_ => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
		}
	}

	/// In the shape of the schema's one refusal, the rest having none.
	fn refusal(refused: &Refused) -> Response {
		match refused.1 {
			Some((field, wrong)) => Self::respond(
				refused.0,
				&json!({
					"message": "Validation Failed",
					"errors": { field: wrong },
				}),
			),
			None => Response::from_status(refused.0),
		}
	}
}

impl Default for MockCliniko {
	/// Ten days in March 2040, a class within them and two after.
	fn default() -> Self {
		let mut practice = MockPractice {
			bookings: Vec::new(),
			attendees: Vec::new(),
			patients: Vec::new(),
			made: 10_000,
		};
		for (id, first, last, phone) in [
			(1, "Ada", "Hill", Some("+61255501234")),
			(2, "Bo", "Reed", None),
			(3, "Cy", "", None),
		] {
			practice.patients.push(MockPractice::patient(
				id,
				&json!({
					"first_name": first,
					"last_name": last,
					"email": format!("{}@example.com", first.to_lowercase()),
					"patient_phone_numbers": phone
						.map(|phone| json!([{ "number": phone, "phone_type": "Mobile" }]))
						.unwrap_or(json!([])),
				}),
			));
		}
		// one put away, whose appointments stand
		practice.patients[1]["archived_at"] = json!("2026-12-01T00:00:00Z");
		// 1. appointments
		let first = MockPractice::first();
		for index in 0..MANY {
			let day = first.add_days(index % 10);
			let start = MockPractice::at(day, 8 * 60 + index / 10 * 20, SYDNEY);
			practice.individual(index + 1, CROWN, BUSY, start, index % 3 + 1);
		}
		for (id, business, zone, day, minute) in [
			(LATE, HARBOR, PERTH, 9, 23 * 60),
			(EARLY, HARBOR, PERTH, -1, 23 * 60),
			(REMOVED, CROWN, SYDNEY, 0, 20 * 60),
			(AFTER, CROWN, SYDNEY, 10, 9 * 60),
		] {
			let start = MockPractice::at(first.add_days(day), minute, zone);
			practice.individual(id, business, BUSY, start, 1);
		}
		let long_ago = json!("2026-12-01T00:00:00Z");
		practice.booking(CANCELED)["cancelled_at"] = long_ago.clone();
		practice.booking(REMOVED)["archived_at"] = long_ago.clone();
		// 2. time nobody can book
		let mut block = practice.booking(1).clone();
		for field in ["patient", "appointment_type", "patient_name"] {
			block.as_object_mut().unwrap().remove(field);
		}
		block["id"] = json!(BLOCK.to_string());
		block["links"] =
			MockPractice::to("unavailable_blocks", BLOCK)["links"].take();
		practice.bookings.push(block);
		// 3. classes
		for (id, day) in [(SHARED, 2), (SHARED + 90, 25), (SHARED + 91, 30)] {
			let start = MockPractice::at(first.add_days(day), 18 * 60, SYDNEY);
			practice.class(id, start);
		}
		for (id, booking, patient) in [
			(PLACE, SHARED, 1),
			(LEFT, SHARED, 2),
			(9003, SHARED + 90, 2),
		] {
			practice.attend(id, booking, patient, &json!(null));
		}
		practice.attendee(LEFT)["cancelled_at"] = long_ago;
		Self(Arc::new(Mutex::new(practice)))
	}
}

impl MockPractice {
	/// The first day listed.
	fn first() -> Date { Date::from_civil(2040, 3, 5).unwrap() }

	/// The first day a [`CONSULT`] is asked for, clocks going back four days
	/// later in Sydney.
	fn open() -> Date { Date::from_civil(2040, 3, 28).unwrap() }

	fn zone(name: &str) -> TimeZoneId { TimeZoneId::parse(name).unwrap() }

	/// So many minutes into a day, by the clock of `zone`.
	fn at(day: Date, minute: i64, zone: &str) -> Timestamp {
		let time = format!("{day}T{:02}:{:02}:00", minute / 60, minute % 60);
		ZonedTime::from_local(&time, Self::zone(zone)).unwrap().at
	}

	fn time(time: Timestamp) -> Json {
		json!(format!("{}Z", &time.format_iso8601()[..19]))
	}

	fn now() -> Json { Self::time(Timestamp::now()) }

	/// How one record names another.
	fn to(kind: &str, id: i64) -> Json {
		json!({ "links": { "self": format!("{HOST}/{kind}/{id}") } })
	}

	/// The id of a record named by `held`.
	fn id_of(held: &Json) -> i64 {
		held["links"]["self"]
			.as_str()
			.and_then(|link| link.rsplit('/').next())
			.and_then(|id| id.parse().ok())
			.unwrap_or_default()
	}

	fn parsed(held: &Json) -> Timestamp {
		Timestamp::parse_rfc3339(held.as_str().unwrap()).unwrap()
	}

	fn patient(id: i64, asked: &Json) -> Json {
		json!({
			"id": id.to_string(),
			"first_name": asked["first_name"],
			"last_name": asked["last_name"],
			"email": asked["email"],
			"patient_phone_numbers": asked["patient_phone_numbers"],
			"date_of_birth": "1980-01-01",
			"medicare": null,
			"notes": "It is nobody's business",
			"archived_at": null,
			"merged_at": null,
			"created_at": "2026-12-01T00:00:00Z",
			"updated_at": "2026-12-01T00:00:00Z",
			"links": Self::to("patients", id)["links"],
		})
	}

	/// What every booking holds, whatever its kind.
	fn base(
		kind: &str,
		id: i64,
		business: i64,
		practitioner: i64,
		start: Timestamp,
		minutes: u64,
	) -> Json {
		let end = start + Duration::from_secs(minutes * 60);
		json!({
			"id": id.to_string(),
			"links": Self::to(kind, id)["links"],
			"starts_at": Self::time(start),
			"ends_at": Self::time(end),
			"business": Self::to("businesses", business),
			"practitioner": Self::to("practitioners", practitioner),
			"attendees": { "links": { "self": format!("{HOST}/{kind}/{id}/attendees") } },
			"conflicts": { "links": { "self": format!("{HOST}/{kind}/{id}/conflicts") } },
			"notes": null,
			"repeat_rule": null,
			"repeats": null,
			"telehealth_url": null,
			"archived_at": null,
			"deleted_at": null,
			"created_at": "2026-12-01T00:00:00Z",
			"updated_at": "2026-12-01T00:00:00Z",
		})
	}

	fn individual(
		&mut self,
		id: i64,
		business: i64,
		practitioner: i64,
		start: Timestamp,
		patient: i64,
	) {
		let mut held = Self::base(
			"individual_appointments",
			id,
			business,
			practitioner,
			start,
			20,
		);
		for (field, value) in [
			("appointment_type", Self::to("appointment_types", CONSULT)),
			("patient", Self::to("patients", patient)),
			("patient_name", json!("Somebody")),
			("cancelled_at", json!(null)),
			("cancellation_reason", json!(null)),
			("cancellation_note", json!(null)),
			("did_not_arrive", json!(false)),
			("patient_arrived", json!(false)),
			("treatment_note_status", json!(null)),
		] {
			held[field] = value;
		}
		self.bookings.push(held);
		// one of somebody's own has an attendee too
		self.attend(id + 20_000, id, patient, &json!(null));
	}

	fn class(&mut self, id: i64, start: Timestamp) {
		let mut held =
			Self::base("group_appointments", id, CROWN, TEACHER, start, 60);
		held["appointment_type"] = Self::to("appointment_types", CLASS);
		held["max_attendees"] = json!(8);
		self.bookings.push(held);
	}

	fn attend(&mut self, id: i64, booking: i64, patient: i64, notes: &Json) {
		let held = json!({
			"id": id.to_string(),
			"links": Self::to("attendees", id)["links"],
			"booking": Self::to("bookings", booking),
			"patient": Self::to("patients", patient),
			"arrived": false,
			"notes": notes,
			"cancelled_at": null,
			"cancellation_reason": null,
			"archived_at": null,
			"deleted_at": null,
			"created_at": "2026-12-01T00:00:00Z",
			"updated_at": "2026-12-01T00:00:00Z",
		});
		self.attendees.push(held);
	}

	fn booking(&mut self, id: i64) -> &mut Json {
		Self::find(&mut self.bookings, &id.to_string())
			.ok()
			.unwrap()
	}

	fn attendee(&mut self, id: i64) -> &mut Json {
		Self::find(&mut self.attendees, &id.to_string())
			.ok()
			.unwrap()
	}

	fn find<'a>(
		table: &'a mut [Json],
		id: &str,
	) -> std::result::Result<&'a mut Json, Refused> {
		table
			.iter_mut()
			.find(|held| held["id"] == json!(id))
			.ok_or(Refused::MISSING)
	}

	fn is_kind(held: &Json, kind: &str) -> bool {
		held["links"]["self"]
			.as_str()
			.unwrap()
			.contains(&format!("/{kind}/"))
	}

	fn types() -> Vec<Json> {
		let kind = |id: i64, name: &str, minutes: i64, most: i64| {
			json!({
				"id": id.to_string(),
				"name": name,
				"duration_in_minutes": minutes,
				"max_attendees": most,
				"show_in_online_bookings": true,
				"online_payments_enabled": false,
				"online_payments_mode": null,
				"deposit_price": null,
				"color": "#fff",
				"archived_at": null,
				"updated_at": "2026-12-01T00:00:00Z",
			})
		};
		let mut types = vec![
			kind(CONSULT, "Consult", 20, 1),
			kind(CLASS, "Stretching", 60, 8),
		];
		types[0]["online_payments_enabled"] = json!(true);
		types[0]["online_payments_mode"] = json!("optional");
		for (id, field, value) in [
			(UNSOLD[0], "show_in_online_bookings", json!(false)),
			(UNSOLD[1], "online_payments_mode", json!("deposit_required")),
			(UNSOLD[2], "archived_at", json!("2026-12-01T00:00:00Z")),
		] {
			let mut unsold = kind(id, "Unsold", 20, 1);
			unsold["online_payments_enabled"] = json!(true);
			unsold["online_payments_mode"] = json!("optional");
			unsold[field] = value;
			types.push(unsold);
		}
		types
	}

	fn businesses() -> Vec<Json> {
		[
			(CROWN, "Crown Street", json!(SYDNEY), json!(null)),
			(HARBOR, "Harbor", json!(PERTH), json!(null)),
			(CLOSED, "Old", json!(null), json!("2026-12-01T00:00:00Z")),
		]
		.map(|(id, name, zone, archived)| {
			json!({
				"id": id.to_string(),
				"business_name": name,
				"time_zone_identifier": zone,
				"archived_at": archived,
			})
		})
		.to_vec()
	}

	/// The practitioners of `ids`, each a name alone.
	fn practitioners(ids: &[i64]) -> Vec<Json> {
		ids.iter()
			.map(|id| {
				json!({
					"id": id.to_string(),
					"first_name": "Practitioner",
					"active": true,
				})
			})
			.collect()
	}

	/// Whether `held` passes a filter, by the operators of the introduction.
	fn passes(held: &Json, filter: &str) -> std::result::Result<bool, Refused> {
		let bad = || Refused::invalid("q", "is not a filter");
		let (field, rest) = filter.split_once(':').ok_or_else(bad)?;
		if rest == "*" {
			return Ok(true);
		}
		let value = match field.strip_suffix("_id") {
			Some(name) => json!(Self::id_of(&held[name]).to_string()),
			None => held[field].clone(),
		};
		let value = value.as_str().ok_or_else(bad)?;
		let (op, wanted) = ["<=", ">=", "<", ">", "="]
			.into_iter()
			.find_map(|op| Some((op, rest.strip_prefix(op)?)))
			.ok_or_else(bad)?;
		if op == "=" {
			return Ok(wanted.split(',').any(|wanted| wanted == value));
		}
		let time = |text: &str| Timestamp::parse_rfc3339(text).ok_or_else(bad);
		let (value, wanted) = (time(value)?, time(wanted)?);
		Ok(match op {
			"<=" => value <= wanted,
			">=" => value >= wanted,
			"<" => value < wanted,
			_ => value > wanted,
		})
	}

	/// Those every filter holds for, none canceled or put away unless asked
	/// for.
	fn filter(
		parts: &RequestParts,
		table: impl IntoIterator<Item = Json>,
	) -> std::result::Result<Vec<Json>, Refused> {
		let filters = parts.get_params("q[]");
		let mut found = Vec::new();
		for held in table {
			let is_shown = ["cancelled_at", "archived_at", "deleted_at"]
				.into_iter()
				.all(|field| {
					held[field].is_null()
						|| filters.iter().any(|filter| {
							filter.strip_prefix(field) == Some(":*")
						})
				});
			let mut passes = is_shown;
			for filter in &filters {
				passes = passes && Self::passes(&held, filter)?;
			}
			if passes {
				found.push(held);
			}
		}
		Ok(found)
	}

	/// A page of `items`, under the name `records`.
	fn page(parts: &RequestParts, records: &str, items: Vec<Json>) -> Answer {
		let number = |name: &str, usual: usize| {
			parts
				.get_param(name)
				.map_or(Some(usual), |text| text.parse().ok())
				.filter(|number| *number > 0)
				.ok_or(Refused::invalid("page", "is not a number"))
		};
		let page = number("page", 1)?;
		let size = number("per_page", 50)?.min(100);
		let link = |page: usize| {
			format!("{HOST}/{records}?page={page}&per_page={size}")
		};
		let mut links = json!({ "self": link(page) });
		if page > 1 {
			links["previous"] = json!(link(page - 1));
		}
		if page * size < items.len() {
			links["next"] = json!(link(page + 1));
		}
		let total = items.len();
		let items = items
			.into_iter()
			.skip((page - 1) * size)
			.take(size)
			.collect::<Json>();
		Ok((
			StatusCode::OK,
			json!({ records: items, "total_entries": total, "links": links }),
		))
	}

	/// A list of `table` under the name `records`.
	fn list(
		parts: &RequestParts,
		records: &str,
		table: impl IntoIterator<Item = Json>,
	) -> Answer {
		Self::page(parts, records, Self::filter(parts, table)?)
	}

	/// The one of `table` whose id is `id`.
	fn one(
		parts: &RequestParts,
		table: impl IntoIterator<Item = Json>,
		id: &str,
	) -> Answer {
		Self::filter(parts, table)?
			.into_iter()
			.find(|held| held["id"] == json!(id))
			.map(|held| (StatusCode::OK, held))
			.ok_or(Refused::MISSING)
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		// 1. every request asks for JSON and says who is asking, as the
		// [introduction](https://docs.api.cliniko.com/) has it
		if parts.headers().first_raw("accept") != Some("application/json") {
			return Err(Refused(StatusCode::new(406), None));
		}
		let is_named = parts
			.headers()
			.first_raw("user-agent")
			.is_some_and(|agent| agent.contains("(desk@example.com)"));
		if !is_named {
			return Err(Refused(StatusCode::FORBIDDEN, None));
		}
		let path = parts.path().clone();
		let path = path.iter().map(|part| part.as_str()).collect::<Vec<_>>();
		let body = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| Refused(StatusCode::BAD_REQUEST, None))
		};
		// 2. and is answered by its path
		match (*parts.method(), &path[1..]) {
			(HttpMethod::Get, ["user"]) => Ok((
				StatusCode::OK,
				json!({
					"id": "7",
					"first_name": "Dee",
					"last_name": "Desk",
					"email": "desk@example.com",
					"role": "receptionist",
					"time_zone": "Sydney",
					"time_zone_identifier": SYDNEY,
				}),
			)),
			(HttpMethod::Get, ["businesses"]) => {
				Self::list(parts, "businesses", Self::businesses())
			}
			(HttpMethod::Get, ["businesses", id, "practitioners"]) => {
				let here: &[i64] = match *id {
					"1" => &[BUSY, FREE, TEACHER],
					"2" => &[BUSY, REMOTE],
					_ => return Err(Refused::MISSING),
				};
				Self::list(parts, "practitioners", Self::practitioners(here))
			}
			(HttpMethod::Get, ["appointment_types"]) => {
				Self::list(parts, "appointment_types", Self::types())
			}
			(HttpMethod::Get, ["appointment_types", id]) => {
				Self::one(parts, Self::types(), id)
			}
			(HttpMethod::Get, ["appointment_types", id, "practitioners"]) => {
				let give: &[i64] = match *id {
					"1" => &[BUSY, FREE, REMOTE],
					"2" => &[TEACHER],
					_ => &[],
				};
				Self::list(parts, "practitioners", Self::practitioners(give))
			}
			(
				HttpMethod::Get,
				[
					"businesses",
					business,
					"practitioners",
					practitioner,
					"appointment_types",
					"1",
					"available_times",
				],
			) => self.times(parts, business, practitioner),
			(HttpMethod::Get, ["bookings"]) => {
				Self::list(parts, "bookings", self.bookings.clone())
			}
			(HttpMethod::Get, ["bookings", id]) => {
				Self::one(parts, self.bookings.clone(), id)
			}
			(HttpMethod::Get, ["group_appointments"]) => {
				Self::list(parts, "group_appointments", self.classes())
			}
			(HttpMethod::Get, ["group_appointments", id]) => {
				Self::one(parts, self.classes(), id)
			}
			(HttpMethod::Get, ["attendees"]) => {
				Self::list(parts, "attendees", self.attendees.clone())
			}
			(HttpMethod::Get, ["attendees", id]) => {
				Self::one(parts, self.attendees.clone(), id)
			}
			(HttpMethod::Get, ["patients"]) => {
				Self::list(parts, "patients", self.patients.clone())
			}
			(HttpMethod::Get, ["patients", id]) => {
				Self::one(parts, self.patients.clone(), id)
			}
			(HttpMethod::Post, ["patients"]) => {
				let asked = body()?;
				// the lengths of the schema's request
				for (field, most) in [("first_name", 50), ("last_name", 255)] {
					let name = asked[field]
						.as_str()
						.filter(|name| !name.is_empty())
						.ok_or(Refused::invalid(field, "can't be blank"))?;
					if name.chars().count() > most {
						return Err(Refused::invalid(field, "is too long"));
					}
				}
				self.made += 1;
				let patient = Self::patient(self.made, &asked);
				self.patients.push(patient.clone());
				Ok((StatusCode::CREATED, patient))
			}
			(HttpMethod::Post, ["individual_appointments"]) => {
				self.book(&body()?)
			}
			(HttpMethod::Post, ["attendees"]) => {
				let asked = body()?;
				let named = |field: &'static str| {
					asked[field]
						.as_str()
						.and_then(|id| id.parse::<i64>().ok())
						.ok_or(Refused::invalid(field, "must exist"))
				};
				let (booking, patient) =
					(named("booking_id")?, named("patient_id")?);
				Self::find(&mut self.bookings, &booking.to_string())?;
				Self::find(&mut self.patients, &patient.to_string())?;
				self.made += 1;
				let made = self.made;
				self.attend(made, booking, patient, &asked["notes"]);
				let held = self.attendee(made);
				held["updated_at"] = Self::now();
				Ok((StatusCode::CREATED, held.clone()))
			}
			(HttpMethod::Patch, ["individual_appointments", id]) => {
				let asked = body()?;
				let held = Self::find(&mut self.bookings, id)?;
				if !Self::is_kind(held, "individual_appointments") {
					return Err(Refused::MISSING);
				}
				for field in ["starts_at", "ends_at"] {
					if asked[field].is_string() {
						held[field] = asked[field].clone();
					}
				}
				held["updated_at"] = Self::now();
				Ok((StatusCode::OK, held.clone()))
			}
			(HttpMethod::Patch, [table, id, "cancel"]) => {
				let asked = body()?;
				if ![10, 20, 30, 40, 50, 60]
					.map(|reason| json!(reason))
					.contains(&asked["cancellation_reason"])
				{
					return Err(Refused::invalid(
						"cancellation_reason",
						"is not included in the list",
					));
				}
				let held = match *table {
					"attendees" => Self::find(&mut self.attendees, id)?,
					"individual_appointments" => {
						Self::find(&mut self.bookings, id)?
					}
					_ => return Err(Refused::MISSING),
				};
				// one canceled is there no more unless asked for as one
				if !held["cancelled_at"].is_null()
					|| !Self::is_kind(held, table)
				{
					return Err(Refused::MISSING);
				}
				held["cancelled_at"] = Self::now();
				held["updated_at"] = Self::now();
				held["cancellation_reason"] =
					asked["cancellation_reason"].clone();
				held["cancellation_note"] = asked["cancellation_note"].clone();
				Ok((StatusCode::NO_CONTENT, json!(null)))
			}
			_ => Err(Refused::MISSING),
		}
	}

	fn classes(&self) -> Vec<Json> {
		self.bookings
			.iter()
			.filter(|held| Self::is_kind(held, "group_appointments"))
			.cloned()
			.collect()
	}

	/// When each is free for a consult, by the clock of their clinic.
	fn hours(practitioner: i64) -> (&'static str, &'static [i64]) {
		match practitioner {
			FREE => (SYDNEY, &[9 * 60, 9 * 60 + 20, 14 * 60, 14 * 60 + 20]),
			REMOTE => (PERTH, &[10 * 60, 23 * 60]),
			_ => (SYDNEY, &[]),
		}
	}

	/// By the days of the practice's own clock, the reference naming no other.
	fn times(
		&self,
		parts: &RequestParts,
		business: &str,
		practitioner: &str,
	) -> Answer {
		// 1. a week at most, from today
		let day = |name: &'static str| {
			parts
				.get_param(name)
				.and_then(|text| Date::parse(text).ok())
				.ok_or(Refused::invalid(name, "is not a date"))
		};
		let (from, to) = (day("from")?, day("to")?);
		let today = ZonedTime::new(Timestamp::now(), Self::zone(SYDNEY))
			.date()
			.unwrap();
		if from < today || to < from {
			return Err(Refused::invalid("from", "is in the past"));
		}
		if from.days_until(to) > 7 {
			return Err(Refused::invalid("to", "is more than 7 days after"));
		}
		// 2. of somebody who gives it there
		let practitioner = practitioner.parse::<i64>().unwrap_or_default();
		if !matches!(
			(business, practitioner),
			("1", BUSY | FREE) | ("2", BUSY | REMOTE)
		) {
			return Err(Refused::MISSING);
		}
		let (zone, hours) = Self::hours(practitioner);
		let since = Self::at(from, 0, SYDNEY);
		let until = Self::at(to.add_days(1), 0, SYDNEY);
		let times = (-1..=8)
			.flat_map(|day| {
				hours.iter().map(move |minute| {
					Self::at(from.add_days(day), *minute, zone)
				})
			})
			.filter(|start| (since..until).contains(start))
			.filter(|start| !self.is_taken(practitioner, *start))
			.map(|start| json!({ "appointment_start": Self::time(start) }))
			.collect();
		Self::page(parts, "available_times", times)
	}

	fn is_taken(&self, practitioner: i64, start: Timestamp) -> bool {
		self.bookings.iter().any(|held| {
			held["cancelled_at"].is_null()
				&& held["archived_at"].is_null()
				&& Self::id_of(&held["practitioner"]) == practitioner
				&& Self::parsed(&held["starts_at"]) <= start
				&& start < Self::parsed(&held["ends_at"])
		})
	}

	/// Written down whoever has the time already, nothing saying otherwise.
	fn book(&mut self, asked: &Json) -> Answer {
		let named = |field: &'static str| {
			asked[field]
				.as_str()
				.and_then(|id| id.parse::<i64>().ok())
				.ok_or(Refused::invalid(field, "must exist"))
		};
		let start = asked["starts_at"]
			.as_str()
			.and_then(Timestamp::parse_rfc3339)
			.ok_or(Refused::invalid("starts_at", "can't be blank"))?;
		if named("appointment_type_id")? != CONSULT {
			return Err(Refused::invalid("appointment_type_id", "must exist"));
		}
		let patient = named("patient_id")?;
		Self::find(&mut self.patients, &patient.to_string())?;
		let (business, practitioner) =
			(named("business_id")?, named("practitioner_id")?);
		self.made += 1;
		let id = self.made;
		self.individual(id, business, practitioner, start, patient);
		let held = self.booking(id);
		held["notes"] = asked["notes"].clone();
		held["updated_at"] = Self::now();
		if asked["ends_at"].is_string() {
			held["ends_at"] = asked["ends_at"].clone();
		}
		Ok((StatusCode::CREATED, held.clone()))
	}
}

impl VendorMock for MockCliniko {
	fn install(&self, app: &mut App) { app.add_plugins(ClinikoPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.practice().answer(&parts, &body) {
				Ok((status, answer)) => Self::respond(status, &answer),
				Err(refused) => Self::refusal(&refused),
			}
			.xok()
		})
	}

	/// By status alone, the schema having no body for any of them.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => StatusCode::UNAUTHORIZED,
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				StatusCode::FORBIDDEN
			}
			MockRefusal::NotFound => StatusCode::NOT_FOUND,
			MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
			MockRefusal::Throttled { wait } => {
				// a second past it, the header holding whole ones
				let over = Timestamp::now() + wait + Duration::from_secs(1);
				return Response::from_status(StatusCode::TOO_MANY_REQUESTS)
					.with_header("x-ratelimit-reset", &over.secs().to_string())
					.xsome();
			}
			// no limit of a day is documented, and a page is a number
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xmap(Response::from_status)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut practice = self.practice();
		match event {
			MockEvent::Arrives { .. } => {
				practice.made += 1;
				let id = practice.made;
				let start = MockPractice::at(MockPractice::open(), 480, SYDNEY);
				practice.individual(id, CROWN, BUSY, start, 1);
				practice.booking(id)["updated_at"] = MockPractice::now();
			}
			MockEvent::Changes { .. } => {
				practice.booking(1)["updated_at"] = MockPractice::now();
			}
			MockEvent::Vanishes { .. } => {
				let first = practice.booking(1);
				first["archived_at"] = MockPractice::now();
				first["updated_at"] = MockPractice::now();
			}
		}
	}
}

mod test {
	use super::*;

	/// The practice's account, and what `product` says of its desk.
	fn scene(product: &str) -> String {
		format!(
			r#"<ClinikoAccount bx:ref="clinic" name="clinic" secret="cliniko" shard="au1" contact="desk@example.com"/>
			<Cliniko account=$entity:clinic {product}/>"#
		)
	}

	fn booking(id: i64) -> BookingId {
		BookingId::parse(&id.to_string()).unwrap()
	}

	fn place(booking: i64, attendee: i64) -> BookingId {
		BookingId::parse(&format!("{booking}:{attendee}")).unwrap()
	}

	fn service(id: i64) -> ServiceId {
		ServiceId::parse(&id.to_string()).unwrap()
	}

	fn days(first: Date, count: i64) -> DateRange {
		DateRange::days(first, first.add_days(count - 1)).unwrap()
	}

	/// So many minutes from `start`, by the clock of `zone`.
	fn span(start: Timestamp, minutes: u64, zone: &str) -> TimeSpan {
		let end = start + Duration::from_secs(minutes * 60);
		TimeSpan::new(
			ZonedTime::new(start, MockPractice::zone(zone)),
			ZonedTime::new(end, MockPractice::zone(zone)),
		)
		.unwrap()
	}

	fn guest() -> BookFor {
		BookFor::New {
			name: "Mary Jane Hill".into(),
			email: "mary@example.com".into(),
			phone: Some("+61255505678".into()),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_bookings() {
		let first = MockPractice::first();
		let free = MockPractice::at(first.add_days(60), 9 * 60, SYDNEY);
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
				phone: Some("+61255501234".into()),
			},
			channel: None,
			requests: Vec::new(),
			free: EventSpan::Times(span(free, 20, SYDNEY)),
			missing: booking(999_999),
			// a patient is told by settings nothing here answers
			told: Arc::new(|_| 0),
		};
		MockTransport::new(MockCliniko::default())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				Bookings::run(bookings, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_appointments() {
		let mock = MockCliniko::default();
		let noted = mock.clone();
		// past the week answered at once, and past a clock put back
		let first = MockPractice::open();
		let mut open = Vec::new();
		for day in 0..21 {
			for person in [FREE, REMOTE] {
				let (zone, hours) = MockPractice::hours(person);
				for minute in hours {
					let start =
						MockPractice::at(first.add_days(day), *minute, zone);
					open.push(span(start, 20, zone));
				}
			}
		}
		open.sort_by_key(|span| span.start.at);
		let services = [(CONSULT, "Consult", 20), (CLASS, "Stretching", 60)]
			.map(|(id, name, minutes)| Service {
				id: service(id),
				name: name.into(),
				duration: Duration::from_secs(minutes * 60),
			})
			.to_vec();
		MockTransport::new(mock)
			.run(
				&scene(r#"verbs=["bookings", "appointments"]"#),
				async move |scene| {
					let ids = AppointmentsMockIds {
						bookings: scene.handle::<Bookings>().await?,
						services,
						service: service(CONSULT),
						days: days(first, 21),
						open,
						class: Some(service(CLASS)),
						guest: guest(),
						known: Some(ContactId::parse("1")?),
						told: Arc::new(|_| 0),
						noted: Arc::new(move |id| {
							let mut practice = noted.practice();
							let held = match id.as_str().split_once(':') {
								Some((_, place)) => {
									practice.attendee(place.parse().unwrap())
								}
								None => practice
									.booking(id.as_str().parse().unwrap()),
							};
							held["notes"].as_str().unwrap_or_default().into()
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
		MockTransport::new(MockCliniko::default())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// Who comes to a class is told, though nothing of the class moves, and
	/// one of somebody's own is told once and not as its attendee.
	#[beet::test]
	async fn feeds_a_place_at_a_class() {
		let mock = MockCliniko::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				feed.pass().await?.landed.xpect_eq(0);
				let soon = MockPractice::time(
					Timestamp::now() + Duration::from_secs(1),
				);
				mock.practice().attendee(PLACE)["updated_at"] = soon.clone();
				mock.practice().attendee(20_001)["updated_at"] = soon.clone();
				feed.pass().await?.landed.xpect_eq(1);
				// counted with what landed before
				mock.practice().booking(1)["updated_at"] = soon;
				feed.pass().await?.landed.xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// Somebody who came is said to have, and somebody at a class is let go
	/// alone.
	#[beet::test]
	async fn reads_who_came() {
		let mock = MockCliniko::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let status = async |id: BookingId| -> Result<BookingStatus> {
					let found = bookings.get(id).await?;
					found.map(|found| found.status).unwrap().xok()
				};
				let class = place(SHARED, PLACE);
				// 1. at a class to come, nobody having been marked
				status(class.clone())
					.await?
					.xpect_eq(BookingStatus::Confirmed);
				mock.practice().attendee(PLACE)["arrived"] = json!(true);
				status(class.clone())
					.await?
					.xpect_eq(BookingStatus::Started);
				// 2. and at one that was
				for (field, time) in [
					("starts_at", "2026-12-01T01:00:00Z"),
					("ends_at", "2026-12-01T02:00:00Z"),
				] {
					for id in [SHARED, 1] {
						mock.practice().booking(id)[field] = json!(time);
					}
				}
				status(class.clone())
					.await?
					.xpect_eq(BookingStatus::Finished);
				mock.practice().attendee(PLACE)["arrived"] = json!(false);
				status(class.clone()).await?.xpect_eq(BookingStatus::NoShow);
				status(booking(1)).await?.xpect_eq(BookingStatus::Confirmed);
				mock.practice().booking(1)["did_not_arrive"] = json!(true);
				status(booking(1)).await?.xpect_eq(BookingStatus::NoShow);
				// 3. moving a class would move everybody at it
				let start = MockPractice::at(MockPractice::open(), 540, SYDNEY);
				bookings
					.reschedule(
						class,
						EventSpan::Times(span(start, 60, SYDNEY)),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("everybody at it");
				OK
			})
			.await
			.unwrap();
	}

	/// Cliniko holds no first name past 50 characters.
	#[beet::test]
	async fn splits_a_long_name() {
		let mock = MockCliniko::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["appointments"]"#), async move |scene| {
				let appointments = scene.handle::<Appointments>().await?;
				let slot = appointments
					.open_slots(service(CONSULT), days(MockPractice::open(), 7))
					.await?
					.remove(0);
				appointments
					.book(
						NewAppointment {
							slot,
							guest: BookFor::New {
								name: "Anna Maria Louisa Theresa Josephine \
								       Wilhelmina Charlotte Hill"
									.into(),
								email: "anna@example.com".into(),
								phone: None,
							},
							note: String::new(),
							notice: None,
						},
						CallToken::mint(),
					)
					.await?;
				let patient = mock.practice().patients.last().cloned().unwrap();
				patient["first_name"]
					.as_str()
					.unwrap()
					.xpect_eq("Anna Maria Louisa Theresa Josephine Wilhelmina");
				patient["last_name"]
					.as_str()
					.unwrap()
					.xpect_eq("Charlotte Hill");
				OK
			})
			.await
			.unwrap();
	}

	/// A record made for somebody is named where their appointment was not, so
	/// that trying again makes no second.
	#[beet::test]
	async fn names_a_record_left_behind() {
		let mock = MockCliniko::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["appointments"]"#), async move |scene| {
				let appointments = scene.handle::<Appointments>().await?;
				let slot = appointments
					.open_slots(service(CLASS), days(MockPractice::open(), 21))
					.await?
					.remove(0);
				let count = mock.practice().patients.len();
				// 1. a class that filled up, before any record is made
				let class = MockPractice::id_of(
					&mock.practice().attendee(9003)["booking"],
				);
				mock.practice().booking(class)["max_attendees"] = json!(1);
				let book = |slot: OpenSlot| {
					appointments.book(
						NewAppointment {
							slot,
							guest: guest(),
							note: String::new(),
							notice: None,
						},
						CallToken::mint(),
					)
				};
				let refused = book(slot.clone()).await.unwrap_err();
				refused
					.downcast_ref::<BookingError>()
					.xpect_eq(Some(&BookingError::Taken));
				mock.practice().patients.len().xpect_eq(count);
				// 2. an appointment Cliniko refuses, after one is
				let slot = OpenSlot {
					service: service(CLASS),
					reference: "time:1:21".into(),
					..slot
				};
				let refused = book(slot).await.unwrap_err().to_string();
				mock.practice().patients.len().xpect_eq(count + 1);
				let made = mock.practice().made;
				refused.xpect_contains(format!("known contact `{made}`"));
				OK
			})
			.await
			.unwrap();
	}
}
