//! [`MockEmploymentHero`], one organization at Employment Hero, and the suite
//! run over it.
//!
//! Written from
//! [its reference](https://developer.employmenthero.com/llms.txt), whose pages
//! of [shifts](https://developer.employmenthero.com/api-references/rostered-shift.md),
//! [positions](https://developer.employmenthero.com/api-references/position.md),
//! [timesheets](https://developer.employmenthero.com/api-references/timesheet-entry.md),
//! [clocking](https://developer.employmenthero.com/api-references/clock-event.md),
//! [leave](https://developer.employmenthero.com/api-references/leave-request.md)
//! and [errors](https://developer.employmenthero.com/api-references/introduction#errors)
//! each answer here follows.
//!
//! The reference does not say how clocking on twice is refused. Its mock
//! refuses it with the `409` that approving twice is documented to answer.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const HOUR: i64 = 60 * 60;
/// More than two pages of a hundred, one more having left.
const PEOPLE: usize = 205;
/// How many shifts, and how many timesheets, make three pages.
const MANY: usize = 210;
/// How many of the timesheets nobody has approved.
const FINISHED: usize = 40;
/// Gone to payroll with nobody having approved it.
const EXPORTED: usize = 903;
/// How many hold each position.
const HOLDERS: usize = 5;
const SYDNEY: &str = "Australia/Sydney";
const PERTH: &str = "Australia/Perth";

/// What each kind of id begins with.
const ORGANIZATION: u32 = 1;
const PERSON: u32 = 2;
const POSITION: u32 = 3;
const SITE: u32 = 4;
const COST_CENTRE: u32 = 5;
const SHIFT: u32 = 6;
const SHEET: u32 = 7;
const LEAVE: u32 = 8;

/// A clone is the same organization.
#[derive(Clone)]
struct MockEmploymentHero(Arc<Mutex<MockOrganization>>);

struct MockOrganization {
	/// The hour the oldest timesheet began, in seconds.
	worked: i64,
	shifts: Vec<Json>,
	timesheets: Vec<Json>,
	leave: Vec<Json>,
	/// Timesheets gone to payroll, which no listing says.
	exported: BTreeSet<String>,
	/// Every publishing of a shift staff could not see, by its id.
	told: Vec<String>,
	/// Who is clocked on, which nothing answers.
	working: BTreeSet<String>,
	jobs: Vec<MockJob>,
	/// Whether a job takes until its second look.
	is_slow: bool,
	/// Whether it rosters by cost centre, having no positions.
	is_by_cost_centre: bool,
	/// Shifts a rule keeps from staff.
	blocked: BTreeSet<String>,
	made: usize,
}

struct MockJob {
	id: String,
	act: String,
	body: Json,
	looks: usize,
	/// How it went, once it is done.
	done: Option<Json>,
}

/// The status and message of a refusal.
struct Refused(u16, &'static str);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	const MISSING: Self =
		Self(404, "The specified resource could not be found");
	const BAD: Self = Self(400, "Invalid request body or parameters");

	/// By the errors page, of which only the names of the fields are sure.
	fn response(&self) -> Response {
		MockEmploymentHero::respond(
			self.0,
			&json!({
				"code": self.0.to_string(),
				"error": { "message": self.1 },
				"errors": [],
			}),
		)
	}
}

/// The `number`th id of a `kind`.
fn id(kind: u32, number: usize) -> String {
	format!("{kind:08x}-0000-4000-8000-{number:012x}")
}

fn zone(name: &str) -> TimeZoneId { TimeZoneId::parse(name).unwrap() }

/// `secs` as a roster writes it, by the clock of `place` with a false `Z`.
fn false_utc(secs: i64, place: &str) -> String {
	let local = ZonedTime::new(Timestamp::from_secs(secs), zone(place))
		.format_local()
		.unwrap();
	format!("{local}.000Z")
}

/// `secs` as a timesheet writes it, which is truly.
fn with_offset(secs: i64, place: &str) -> String {
	ZonedTime::new(Timestamp::from_secs(secs), zone(place))
		.format_rfc3339()
		.unwrap()
}

impl MockEmploymentHero {
	fn organization(&self) -> MutexGuard<'_, MockOrganization> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(status: u16, body: &Json) -> Response {
		Response::from_status_body(
			StatusCode::new(status),
			body.to_string(),
			MediaType::Json,
		)
	}
}

impl Default for MockEmploymentHero {
	/// A kitchen and a stall open all hours in the far future, and what was
	/// worked there up to a week ago.
	fn default() -> Self {
		let worked = (Timestamp::now().secs() / HOUR - 60 * 24) * HOUR;
		// 1. six hours each, one after another
		let shifts = (0..MANY)
			.map(|index| {
				let start =
					MockOrganization::monday() + index as i64 * 6 * HOUR;
				MockOrganization::shift(
					id(SHIFT, index + 1),
					index % 2,
					false_utc(start, MockOrganization::zone_at(index % 2)),
					false_utc(
						start + 6 * HOUR,
						MockOrganization::zone_at(index % 2),
					),
					(index != 7).then(|| id(PERSON, index % 5)),
					if index == 3 {
						json!("Stocktake")
					} else {
						json!(null)
					},
					// each of the two words for one that staff cannot see
					match index % 4 {
						0 => "draft",
						2 => "unpublished",
						_ => "published",
					},
				)
			})
			.collect();
		// 2. the same, worked, and one gone to payroll that is not listed
		let mut timesheets = (0..MANY)
			.map(|index| {
				let start = worked + index as i64 * 6 * HOUR;
				MockOrganization::timesheet(
					index + 1,
					index % 5,
					start,
					start + 6 * HOUR,
					if index < FINISHED {
						"pending"
					} else {
						"approved"
					},
				)
			})
			.collect::<Vec<_>>();
		let last = worked + MANY as i64 * 6 * HOUR + 2 * HOUR;
		timesheets.push(MockOrganization::timesheet(
			EXPORTED,
			9,
			last,
			last + HOUR,
			"pending",
		));
		// 3. two days away for each status a request may have
		let leave = ["Pending", "Approved", "Declined", "Approved"]
			.into_iter()
			.enumerate()
			.map(|(index, status)| {
				let (first, last) = MockOrganization::away(index);
				json!({
					"id": id(LEAVE, index + 1),
					"start_date": format!("{first}T00:00:00+00:00"),
					"end_date": format!("{last}T00:00:00+00:00"),
					"total_hours": 15.2,
					"total_units": 15.2,
					"unit_type": "hours",
					"comment": "Nobody's business",
					"status": status,
					"leave_balance_amount": 0,
					"leave_category_name": "Nobody's business",
					"reason": "Nobody's business",
					"employee_id": id(PERSON, index % 3),
					"employee_name": MockOrganization::name(index % 3),
					"is_open_ended": false,
					"day_part": null,
					"processed": false,
				})
			})
			.collect();
		Self(Arc::new(Mutex::new(MockOrganization {
			worked,
			shifts,
			timesheets,
			leave,
			exported: BTreeSet::from([id(SHEET, EXPORTED)]),
			told: Vec::new(),
			working: default(),
			jobs: Vec::new(),
			is_slow: false,
			is_by_cost_centre: false,
			blocked: default(),
			made: 1000,
		})))
	}
}

impl MockOrganization {
	/// The first of October 2040, in seconds. Sydney's clocks go forward
	/// within the week, and Perth's do not.
	fn monday() -> i64 {
		Timestamp::parse_rfc3339("2040-10-01T00:00:00Z")
			.unwrap()
			.secs()
	}

	fn away(index: usize) -> (Date, Date) {
		let first = Date::from_civil(2040, 10, 1)
			.unwrap()
			.add_days(index as i64 * 2);
		(first, first.add_days(1))
	}

	fn name(index: usize) -> String { format!("Person {index}") }
	fn site(index: usize) -> &'static str { ["Crown Street", "Harbor"][index] }
	fn zone_at(index: usize) -> &'static str { [SYDNEY, PERTH][index] }

	/// A shift at the position of number `place`, by the reference's example.
	fn shift(
		id_of_it: String,
		place: usize,
		start: String,
		end: String,
		member: Option<String>,
		notes: Json,
		status: &str,
	) -> Json {
		json!({
			"id": id_of_it,
			"start_time": start,
			"end_time": end,
			"status": status,
			"notes": notes,
			"is_open_shift": member.is_none(),
			"location_id": id(COST_CENTRE, place),
			"location_name": (["Front", "Back"][place]),
			"work_site_id": id(SITE, place),
			"work_site_name": Self::site(place),
			"work_site_status": "active",
			"position_id": id(POSITION, place),
			"position_name": (["Chef", "Barista"][place]),
			"position_status": "active",
			"member_id": member,
			"member_full_name": member.is_some().then_some("Somebody"),
			"shift_swap_cutoff_time": null,
			"type": "RosteredShift",
			"work_type_id": null,
			"work_type_name": null,
			"role_id": null,
			"role_name": null,
			"certification_ids": [],
			"shift_swap": null,
			"breaks": [],
		})
	}

	fn timesheet(
		number: usize,
		person: usize,
		start: i64,
		end: i64,
		status: &str,
	) -> Json {
		let day = ZonedTime::new(Timestamp::from_secs(start), zone(SYDNEY))
			.date()
			.unwrap();
		json!({
			"id": id(SHEET, number),
			"employee_id": id(PERSON, person),
			"date": format!("{day}T00:00:00+00:00"),
			"start_time": with_offset(start, SYDNEY),
			"end_time": with_offset(end, SYDNEY),
			"status": status,
			"units": 5.5,
			"unit_type": "hours",
			"total_hours": 5.5,
			"break_units": 0.5,
			"breaks": [],
			"reason": null,
			"comment": "Regular shift",
			"time": 19800,
			"cost_centre": { "id": id(COST_CENTRE, 0), "name": "Front" },
			"work_site_id": id(SITE, 0),
			"work_site_name": Self::site(0),
			"position_id": id(POSITION, 0),
			"position_name": "Chef",
			"shift_condition": [],
		})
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

	/// A page, twenty unless more are asked for and `most` at most.
	fn page(parts: &RequestParts, items: Vec<Json>, most: usize) -> Answer {
		let number = |name: &str, usual: usize| match parts.get_param(name) {
			Some(value) => value
				.parse::<usize>()
				.ok()
				.filter(|value| *value > 0)
				.ok_or(Refused::BAD),
			None => Ok(usual),
		};
		let index = number("page_index", 1)?;
		let size = number("item_per_page", 20)?;
		if size > most {
			return Err(Refused(422, "item_per_page is too large"));
		}
		let total = items.len();
		Ok(json!({
			"items": items
				.into_iter()
				.skip((index - 1) * size)
				.take(size)
				.collect::<Json>(),
			"page_index": index,
			"item_per_page": size,
			"total_items": total,
			"total_pages": total.div_ceil(size),
		}))
	}

	fn time(text: &Json) -> std::result::Result<i64, Refused> {
		text.as_str()
			.and_then(Timestamp::parse_rfc3339)
			.map(|time| time.secs())
			.ok_or(Refused::BAD)
	}

	/// By the times as they are written, the filter being said to be in UTC
	/// and a shift's own `Z` to mean nothing.
	fn shifts_within(&self, parts: &RequestParts) -> Answer {
		const DAY: i64 = 24 * HOUR;
		let bound = |name: &str| {
			let text = parts.get_param(name).ok_or(Refused::BAD)?;
			Self::time(&json!(text))
		};
		let (from, to) = (bound("from_date")?, bound("to_date")?);
		let mut found = Vec::new();
		for shift in &self.shifts {
			let start = Self::time(&shift["start_time"])?;
			let end = Self::time(&shift["end_time"])?;
			if (from - DAY..to).contains(&start)
				&& end > from
				&& end <= to + DAY
			{
				found.push(shift.clone());
			}
		}
		Self::page(parts, found, 100)
	}

	/// The entries whose day is within the dates, and leave wholly within
	/// them, the narrowest either page may be read as.
	fn days_within(
		parts: &RequestParts,
		names: [&str; 2],
		held: &[Json],
		fields: [&str; 2],
	) -> std::result::Result<Vec<Json>, Refused> {
		let bound = |name: &str| {
			parts
				.get_param(name)
				.map(|text| Date::parse(text).map_err(|_| Refused::BAD))
				.transpose()
		};
		let (from, to) = (bound(names[0])?, bound(names[1])?);
		let day =
			|value: &Json| Date::parse(&value.as_str().unwrap()[..10]).unwrap();
		Ok(held
			.iter()
			.filter(|held| {
				from.is_none_or(|from| day(&held[fields[0]]) >= from)
					&& to.is_none_or(|to| day(&held[fields[1]]) <= to)
			})
			.cloned()
			.collect())
	}

	fn answer(
		&mut self,
		parts: &RequestParts,
		body: std::result::Result<Json, Refused>,
	) -> std::result::Result<(u16, Json), Refused> {
		let path = parts.path().clone();
		let path = path.iter().map(|part| part.as_str()).collect::<Vec<_>>();
		let ["api", "v1", path @ ..] = path.as_slice() else {
			return Err(Refused::MISSING);
		};
		// what is done in the background is done a moment later
		if !self.is_slow {
			self.finish_jobs();
		}
		let organization = id(ORGANIZATION, 1);
		let ok = |data: Json| Ok((200, data));
		let (method, path) = match (*parts.method(), path) {
			(HttpMethod::Get, ["user_info"]) => {
				return ok(json!({
					"id": id(PERSON, 0),
					"memberships": [{
						"member_id": id(PERSON, 0),
						"organisation_id": organization,
						"organisation_name": "Corner Cafe",
						"role": "owner",
						"email": "person@example.com",
						"name": Self::name(0),
					}],
				}));
			}
			(HttpMethod::Get, ["organisations"]) => {
				let held = json!({
					"id": organization,
					"name": "Corner Cafe",
					"phone": null,
					"country": "AU",
					"logo_url": null,
				});
				return Self::page(parts, vec![held], 100)
					.map(|page| (200, page));
			}
			(HttpMethod::Get, ["organisations", held])
				if **held == organization =>
			{
				return ok(json!({
					"id": organization,
					"name": "Corner Cafe",
					"time_zone": SYDNEY,
				}));
			}
			(method, ["organisations", held, rest @ ..])
				if **held == organization =>
			{
				(method, rest)
			}
			_ => return Err(Refused::MISSING),
		};
		match (method, path) {
			(HttpMethod::Get, ["employees"]) => {
				let people = (0..=PEOPLE)
					.map(|index| {
						json!({
							"id": id(PERSON, index),
							"account_email": "person@example.com",
							"known_as": "Somebody",
							"full_name": Self::name(index),
							"date_of_birth": "1995-02-13T00:00:00+00:00",
							"status": match index < PEOPLE {
								true => "active",
								false => "terminated",
							},
						})
					})
					.collect();
				Self::page(parts, people, 100)
			}
			(HttpMethod::Get, ["positions"]) => {
				let positions = match self.is_by_cost_centre {
					true => Vec::new(),
					false => (0..2).map(Self::position).collect(),
				};
				Self::page(parts, positions, 100)
			}
			(HttpMethod::Get, ["cost_centres"]) => {
				let held = ["Front", "Back"]
					.into_iter()
					.enumerate()
					.map(
						|(index, name)| json!({ "id": id(COST_CENTRE, index), "name": name }),
					)
					.collect();
				Self::page(parts, held, 100)
			}
			(HttpMethod::Get, ["rostered_shifts"]) => self.shifts_within(parts),
			(HttpMethod::Get, ["rostered_shifts", "job_status", job]) => {
				self.job_status(job)
			}
			(HttpMethod::Get, ["rostered_shifts", held]) => {
				Self::find(&mut self.shifts, held).cloned()
			}
			(HttpMethod::Patch, ["rostered_shifts", held]) => {
				let body = body?;
				self.change(held, &body)
			}
			(HttpMethod::Post, ["rostered_shifts", act]) => {
				let body = body?;
				return self.begin(act, body);
			}
			(HttpMethod::Get, ["timesheet_entries"]) => {
				let found = Self::days_within(
					parts,
					["from_date", "to_date"],
					&self.timesheets,
					["date", "date"],
				)?;
				Self::page(parts, found, 200)
			}
			(HttpMethod::Post, ["timesheet_entries", held, "approve"]) => {
				let is_exported = self.exported.contains(*held);
				let sheet = Self::find(&mut self.timesheets, held)?;
				if is_exported || sheet["status"] == json!("approved") {
					return Err(Refused(409, "Conflict"));
				}
				let mut answer = sheet.clone();
				sheet["status"] = json!("approved");
				// the reference's own example answers the status it had
				answer["status"] = json!("pending");
				Ok(answer)
			}
			(HttpMethod::Get, ["leave_requests"]) => {
				let found = Self::days_within(
					parts,
					["start_date", "end_date"],
					&self.leave,
					["start_date", "end_date"],
				)?;
				Self::page(parts, found, 100)
			}
			(HttpMethod::Post, ["employees", person, act]) => {
				let body = body?;
				self.clock(person, act, &body)
			}
			_ => Err(Refused::MISSING),
		}
		.map(|data| (200, data))
	}

	/// By the example of its page, which spells the id of whoever holds it as a
	/// number.
	fn position(index: usize) -> Json {
		let holders = (0..HOLDERS)
			.map(|person| {
				json!({
					"id": 1000 * (index + 1) + person,
					"member_id": id(PERSON, person),
					"member_name": Self::name(person),
				})
			})
			.collect::<Vec<_>>();
		json!({
			"id": id(POSITION, index),
			"status": "active",
			"hr_position_title": {
				"id": id(9, index),
				"name": (["Chef", "Barista"][index]),
			},
			"roster_positions_count": HOLDERS,
			"cost_centre": { "id": id(COST_CENTRE, index), "name": "Front" },
			"color": "smalt",
			"team_assign_mode": "auto_assign",
			"team_ids": [],
			"member_ids": [],
			"roster_positions": holders,
			"work_site": { "id": id(SITE, index), "name": Self::site(index) },
		})
	}

	/// The number of the place a body names, by whichever fields its
	/// organization uses.
	fn place(&self, body: &Json) -> std::result::Result<usize, Refused> {
		(0..2)
			.find(|index| match self.is_by_cost_centre {
				true => body["location_id"] == json!(id(COST_CENTRE, *index)),
				false => {
					body["location_id"].is_null()
						&& body["position_id"] == json!(id(POSITION, *index))
						&& body["work_site_id"] == json!(id(SITE, *index))
				}
			})
			.ok_or(Refused(422, "Position is invalid"))
	}

	/// A time as a request writes one: any offset but `Z` is refused.
	fn local(value: &Json) -> std::result::Result<String, Refused> {
		let text = value.as_str().ok_or(Refused::BAD)?;
		let local = text.strip_suffix('Z').unwrap_or(text);
		let is_local = local.len() >= 19
			&& ZonedTime::from_local(local, TimeZoneId::utc()).is_ok();
		match is_local {
			true => Ok(format!("{}.000Z", &local[..19])),
			false => Err(Refused(400, "Time zone offsets are not supported")),
		}
	}

	/// [Update Rostered Shift](https://developer.employmenthero.com/api-references/rostered-shift/update-rostered-shift/v1.md).
	fn change(&mut self, held: &str, body: &Json) -> Answer {
		let mut changed = Self::find(&mut self.shifts, held)?.clone();
		let body = body.as_object().ok_or(Refused::BAD)?;
		for (field, value) in body {
			match field.as_str() {
				"start_date_time" => {
					changed["start_time"] = json!(Self::local(value)?)
				}
				"end_date_time" => {
					changed["end_time"] = json!(Self::local(value)?)
				}
				"notes" if value.is_string() => {
					changed["notes"] = value.clone()
				}
				"member_id" if value.is_string() => {
					changed["member_id"] = value.clone();
					changed["is_open_shift"] = json!(false);
				}
				"position_id" => {
					let place = self.place(&json!(body))?;
					changed["position_id"] = value.clone();
					changed["work_site_id"] = json!(id(SITE, place));
					changed["work_site_name"] = json!(Self::site(place));
				}
				"work_site_id" => {}
				"breaks" => {
					let mut breaks = Vec::new();
					for held in value.as_array().ok_or(Refused::BAD)? {
						breaks.push(json!({
							"start_time": Self::local(&held["start_time"])?,
							"end_time": Self::local(&held["end_time"])?,
						}));
					}
					changed["breaks"] = json!(breaks);
				}
				_ => return Err(Refused(422, "Unknown field")),
			}
		}
		let (start, end) = (
			Self::time(&changed["start_time"])?,
			Self::time(&changed["end_time"])?,
		);
		if end <= start || end - start >= 24 * HOUR {
			return Err(Refused(422, "Shift must be shorter than 24 hours"));
		}
		for held in changed["breaks"].as_array().ok_or(Refused::BAD)? {
			if Self::time(&held["start_time"])? < start
				|| Self::time(&held["end_time"])? > end
			{
				return Err(Refused(422, "Breaks must be within the shift"));
			}
		}
		*Self::find(&mut self.shifts, held)? = changed.clone();
		Ok(changed)
	}

	/// Take a job, which is done later.
	fn begin(
		&mut self,
		act: &str,
		body: Json,
	) -> std::result::Result<(u16, Json), Refused> {
		self.made += 1;
		let is_create = act == "bulk_create";
		let job = match is_create {
			true => id(10, self.made),
			false => format!("{act}_{}", id(10, self.made)),
		};
		if is_create {
			self.place(&body)?;
			Self::local(&body["start_date_time"])?;
			Self::local(&body["end_date_time"])?;
			if body["number_of_shifts"].as_u64().is_none() {
				return Err(Refused::BAD);
			}
		} else {
			let count = body["ids"].as_array().map(Vec::len);
			if !matches!(count, Some(1..=30))
				|| !["bulk_publish", "bulk_unpublish", "bulk_destroy"]
					.contains(&act)
			{
				return Err(Refused::BAD);
			}
		}
		self.jobs.push(MockJob {
			id: job.clone(),
			act: act.into(),
			body,
			looks: 0,
			done: None,
		});
		Ok(match is_create {
			true => (
				200,
				json!({ "id": job, "status": "not_started", "job_errors": [] }),
			),
			false => (202, json!({ "job_id": job })),
		})
	}

	fn job_status(&mut self, job: &str) -> Answer {
		let held = self
			.jobs
			.iter_mut()
			.find(|held| held.id == job)
			.ok_or(Refused::MISSING)?;
		held.looks += 1;
		if held.looks > 1 {
			self.finish_jobs();
		}
		self.jobs
			.iter()
			.find(|held| held.id == job)
			.map(|held| {
				held.done.clone().unwrap_or(json!({
					"id": job,
					"status": "in_progress",
					"job_errors": [],
				}))
			})
			.ok_or(Refused::MISSING)
	}

	fn finish_jobs(&mut self) {
		let mut jobs = core::mem::take(&mut self.jobs);
		for job in jobs.iter_mut().filter(|job| job.done.is_none()) {
			let mut done = json!({
				"id": job.id,
				"status": "completed",
				"job_errors": [],
			});
			match self.finish(&job.act, &job.body) {
				Ok(Some(more)) => {
					for (name, value) in more.as_object().unwrap() {
						done[name] = value.clone();
					}
				}
				Ok(None) => {}
				Err(said) => {
					done["status"] = json!("failed");
					done["job_errors"] = json!([said]);
				}
			}
			job.done = Some(done);
		}
		self.jobs = jobs;
	}

	fn finish(
		&mut self,
		act: &str,
		body: &Json,
	) -> std::result::Result<Option<Json>, &'static str> {
		const HIDDEN: [&str; 2] = ["draft", "unpublished"];
		if act == "bulk_create" {
			let members = body["member_ids"].as_array().cloned();
			let members = members.unwrap_or_default();
			let count = body["number_of_shifts"].as_u64().unwrap() as usize;
			for index in 0..count {
				self.made += 1;
				let place = self.place(body).map_err(|refused| refused.1)?;
				let time = |field: &str| {
					Self::local(&body[field]).map_err(|refused| refused.1)
				};
				let mut shift = Self::shift(
					id(SHIFT, self.made),
					place,
					time("start_date_time")?,
					time("end_date_time")?,
					members
						.get(index)
						.and_then(|member| member.as_str())
						.map(str::to_string),
					body["notes"].clone(),
					match body["published"].as_bool() {
						Some(true) => "published",
						_ => "draft",
					},
				);
				if self.is_by_cost_centre {
					for field in ["position_id", "work_site_id"] {
						shift[field] = json!(null);
					}
				}
				self.shifts.push(shift);
			}
			return Ok(None);
		}
		let ids = body["ids"]
			.as_array()
			.unwrap()
			.iter()
			.map(|id| id.as_str().unwrap().to_string())
			.collect::<Vec<_>>();
		// all of them, or none
		for id in &ids {
			let held = Self::find(&mut self.shifts, id)
				.map_err(|_| "Shift is not found")?;
			let is_hidden = HIDDEN.contains(&held["status"].as_str().unwrap());
			match act {
				"bulk_unpublish" if is_hidden => {
					return Err("Shift is not currently published");
				}
				"bulk_destroy" if !is_hidden => {
					return Err("Shift is published");
				}
				_ => {}
			}
		}
		let mut blocked = 0;
		for id in &ids {
			match act {
				"bulk_destroy" => {
					self.shifts.retain(|held| held["id"] != json!(id));
					continue;
				}
				"bulk_publish" if self.blocked.contains(id) => {
					blocked += 1;
					continue;
				}
				"bulk_publish" => self.told.push(id.clone()),
				_ => {}
			}
			if let Ok(held) = Self::find(&mut self.shifts, id) {
				held["status"] = match act {
					"bulk_publish" => json!("published"),
					_ => json!("unpublished"),
				};
			}
		}
		Ok(match (act, blocked) {
			("bulk_publish", 0) => {
				Some(json!({ "published_count": ids.len() }))
			}
			("bulk_publish", blocked) => Some(json!({
				"published_count": ids.len() - blocked,
				"blocked_count": blocked,
				"blocked_rule_name": "Weekly hours",
			})),
			_ => None,
		})
	}

	/// [Clock In and Clock Out](https://developer.employmenthero.com/api-references/clock-event.md).
	fn clock(&mut self, person: &str, act: &str, body: &Json) -> Answer {
		if ![json!(SYDNEY), json!(PERTH)].contains(&body["device_timezone"]) {
			return Err(Refused(422, "device_timezone is invalid"));
		}
		match act {
			"clock_in" => {
				let details = &body["shift_details"];
				let is_theirs = match self.is_by_cost_centre {
					true => details["location_id"].is_string(),
					false => (0..2).any(|index| {
						Self::position(index)["roster_positions"]
							.as_array()
							.unwrap()
							.iter()
							.any(|held| {
								held["id"] == details["position_relation_id"]
									&& held["member_id"] == json!(person)
							})
					}),
				};
				if !is_theirs {
					return Err(Refused(422, "Position is invalid"));
				}
				match self.working.insert(person.into()) {
					true => Ok(json!({
						"clock_in_time": false_utc(
							Timestamp::now().secs(),
							"UTC",
						),
						"status": "clocked_in",
					})),
					false => Err(Refused(409, "Conflict")),
				}
			}
			"clock_out" => match self.working.remove(person) {
				true => Ok(json!({
					"total_working_time": 28800,
					"total_break_time": 1800,
				})),
				false => Err(Refused(409, "Conflict")),
			},
			_ => Err(Refused::MISSING),
		}
	}
}

impl VendorMock for MockEmploymentHero {
	fn install(&self, app: &mut App) { app.add_plugins(EmploymentHeroPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let body =
				serde_json::from_slice::<Json>(&body).map_err(|_| Refused::BAD);
			match this.organization().answer(&parts, body) {
				Ok((status, data)) => {
					Self::respond(status, &json!({ "data": data }))
				}
				Err(refused) => refused.response(),
			}
			.xok()
		})
	}

	/// By the errors page, which answers a limit with `429` and says to wait
	/// for its window to pass. It names no header, so `retry-after` stands in
	/// for the window.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => {
				Refused(401, "Invalid or missing authentication token")
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => Refused(
				403,
				"Insufficient platform user permissions to access requested \
				 resource",
			),
			MockRefusal::NotFound => Refused::MISSING,
			MockRefusal::Unavailable => {
				return Some(Response::from_status(
					StatusCode::SERVICE_UNAVAILABLE,
				));
			}
			MockRefusal::Throttled { wait } => {
				return Refused(429, "You have exceeded the rate limit")
					.response()
					.with_header(
						"retry-after",
						&wait.as_secs_f64().ceil().to_string(),
					)
					.xsome();
			}
			// there is no quota nor cursor
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.response()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut organization = self.organization();
		let soon = Timestamp::now().secs() + 24 * HOUR;
		let near = organization
			.shifts
			.iter()
			.position(|held| held["start_time"].as_str() < Some("2040"));
		match (event, near) {
			(MockEvent::Arrives { .. }, _) => {
				organization.made += 1;
				let made = MockOrganization::shift(
					id(SHIFT, organization.made),
					0,
					false_utc(soon, SYDNEY),
					false_utc(soon + 6 * HOUR, SYDNEY),
					None,
					json!(null),
					"draft",
				);
				organization.shifts.push(made);
			}
			(MockEvent::Changes { .. }, Some(index)) => {
				organization.shifts[index]["notes"] = json!("Bring the float");
			}
			(MockEvent::Vanishes { .. }, Some(index)) => {
				organization.shifts.remove(index);
			}
			_ => {}
		}
	}
}

mod test {
	use super::*;

	/// The organization's account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<EmploymentHeroAccount bx:ref="cafe" name="cafe" client_id="cafe-client" secret="session" client_secret="client"/>
			<EmploymentHero account=$entity:cafe zones=[{{workplace:"Harbor", zone:"{PERTH}"}}] {product}/>"#
		)
	}

	fn transport(mock: &MockEmploymentHero) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("client", "mock-credential-client")
	}

	fn person(index: usize) -> StaffId {
		StaffId::parse(&id(PERSON, index)).unwrap()
	}
	fn shift(number: usize) -> ShiftId {
		ShiftId::parse(&id(SHIFT, number)).unwrap()
	}
	fn sheet(number: usize) -> TimesheetId {
		TimesheetId::parse(&id(SHEET, number)).unwrap()
	}
	fn area(index: usize) -> AreaId {
		AreaId::parse(&id(POSITION, index)).unwrap()
	}

	/// So many hours, from the hour `first` after `start`.
	fn hours(start: i64, first: i64, count: i64) -> TimeRange {
		let hour = |hour: i64| Timestamp::from_secs(start + hour * HOUR);
		TimeRange::new(hour(first), hour(first + count)).unwrap()
	}

	fn ids(mock: &MockEmploymentHero) -> StaffMockIds {
		let (told, working) = (mock.clone(), mock.clone());
		let monday = MockOrganization::monday();
		let worked = mock.organization().worked;
		let many = MANY as i64;
		StaffMockIds {
			people: (0..PEOPLE)
				.map(|index| StaffMember {
					id: person(index),
					name: MockOrganization::name(index).into(),
				})
				.collect(),
			areas: ["Chef", "Barista"]
				.into_iter()
				.enumerate()
				.map(|(index, name)| RosterArea {
					id: area(index),
					name: name.into(),
					workplace: MockOrganization::site(index).into(),
				})
				.collect(),
			// an hour into the first, and to an hour before the end of the last
			rostered: hours(monday, 1, many * 6 - 2),
			shifts: (0..MANY)
				.map(|index| Shift {
					id: shift(index + 1),
					person: (index != 7).then(|| person(index % 5)),
					area: area(index % 2),
					hours: hours(monday, index as i64 * 6, 6),
					note: (index == 3).then(|| "Stocktake".into()),
					state: match index % 2 {
						0 => ShiftState::Draft,
						_ => ShiftState::Published,
					},
				})
				.collect(),
			missing: shift(999_999),
			free: hours(monday, -24 * 60, 24 * 30),
			told: Arc::new(move |id| {
				let mut organization = told.organization();
				organization.finish_jobs();
				organization
					.told
					.iter()
					.filter(|told| *told == id.as_str())
					.count()
			}),
			worked: hours(worked, 1, many * 6 - 2),
			timesheets: (0..MANY)
				.map(|index| {
					let TimeRange { since, until } =
						hours(worked, index as i64 * 6, 6);
					Timesheet {
						id: sheet(index + 1),
						person: person(index % 5),
						since,
						until: Some(until),
						state: match index < FINISHED {
							true => TimesheetState::Finished,
							false => TimesheetState::Approved,
						},
					}
				})
				.collect(),
			finished: (1..=FINISHED).map(sheet).collect(),
			working: Some(Arc::new(move |id| {
				working.organization().working.contains(id.as_str())
			})),
			processed: Some(sheet(EXPORTED)),
			// from the second day of the first to the first day of the last
			away: DateRange::days(
				MockOrganization::away(0).1,
				MockOrganization::away(3).0,
			)
			.unwrap(),
			absences: [
				AbsenceState::Requested,
				AbsenceState::Approved,
				AbsenceState::Declined,
				AbsenceState::Approved,
			]
			.into_iter()
			.enumerate()
			.map(|(index, state)| {
				let (first, last) = MockOrganization::away(index);
				Absence {
					id: AbsenceId::parse(&id(LEAVE, index + 1)).unwrap(),
					person: person(index % 3),
					days: DateRange::days(first, last).unwrap(),
					state,
				}
			})
			.collect(),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_staff() {
		let mock = MockEmploymentHero::default();
		let ids = ids(&mock);
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				StaffClient::run(staff, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockEmploymentHero::default())
			.run(&scene(r#"watch=["shifts"]"#), async move |scene| {
				let feed = scene.feed("shifts").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// A shift is not said to be made, shown or gone until it is.
	#[beet::test(timeout_ms = 30_000)]
	async fn waits_for_its_jobs() {
		let mock = MockEmploymentHero::default();
		mock.organization().is_slow = true;
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let new = NewShift {
					person: Some(person(1)),
					area: area(1),
					hours: hours(MockOrganization::monday(), -48, 4),
					note: None,
				};
				let made =
					staff.create_shift(new.clone(), CallToken::mint()).await?;
				made.hours.xpect_eq(new.hours);
				// written by the clock of the place it is at
				let held = mock.organization().shifts.last().unwrap().clone();
				held["start_time"].xpect_eq(json!("2040-09-29T08:00:00.000Z"));
				let ids = vec![made.id.clone()];
				staff.publish_shifts(ids, CallToken::mint()).await?[0]
					.state
					.xpect_eq(ShiftState::Published);
				staff.remove_shift(made.id.clone()).await?;
				staff.shift(made.id).await?.xpect_none();
				OK
			})
			.await
			.unwrap();
	}

	/// More than one job takes are published, nobody is told of one they can
	/// see, and a rule that keeps one back is named.
	#[beet::test(timeout_ms = 30_000)]
	async fn tells_staff_once() {
		let mock = MockEmploymentHero::default();
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				// 1. every other one of these is published already
				let shifts = (1..=70).map(shift).collect::<Vec<_>>();
				let shown = staff
					.publish_shifts(shifts.clone(), CallToken::mint())
					.await?;
				shown
					.iter()
					.map(|shift| shift.id.clone())
					.collect::<Vec<_>>()
					.xpect_eq(shifts);
				let told = mock.organization().told.clone();
				told.xpect_eq(
					(0..35)
						.map(|index| id(SHIFT, 2 * index + 1))
						.collect::<Vec<_>>(),
				);
				// 2. one a rule keeps back
				mock.organization().blocked.insert(id(SHIFT, 71));
				staff
					.publish_shifts(vec![shift(71)], CallToken::mint())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("the rule `Weekly hours` keeps 1 of them");
				OK
			})
			.await
			.unwrap();
	}

	/// A shift moved takes its breaks along, which would else be outside it.
	#[beet::test]
	async fn moves_a_break_with_its_shift() {
		let mock = MockEmploymentHero::default();
		let monday = MockOrganization::monday();
		mock.organization().shifts[0]["breaks"] = json!([{
			"start_time": false_utc(monday + 2 * HOUR, SYDNEY),
			"end_time": false_utc(monday + 3 * HOUR, SYDNEY),
		}]);
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let new = NewShift {
					person: Some(person(0)),
					area: area(0),
					hours: hours(monday, -72, 5),
					note: None,
				};
				staff.update_shift(shift(1), new).await?;
				let held = mock.organization().shifts[0].clone();
				held["start_time"].xpect_eq(json!("2040-09-28T10:00:00.000Z"));
				held["breaks"].xpect_eq(json!([{
					"start_time": "2040-09-28T12:00:00.000Z",
					"end_time": "2040-09-28T13:00:00.000Z",
				}]));
				OK
			})
			.await
			.unwrap();
	}

	/// An organization with no positions rosters by its cost centres, and moves
	/// no shift between them.
	#[beet::test]
	async fn rosters_by_cost_centre() {
		let mock = MockEmploymentHero::default();
		mock.organization().is_by_cost_centre = true;
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let areas = staff.areas().await?;
				areas
					.iter()
					.map(|area| (area.name.as_str(), area.workplace.as_str()))
					.collect::<Vec<_>>()
					.xpect_eq(vec![
						("Front", "Corner Cafe"),
						("Back", "Corner Cafe"),
					]);
				let mut new = NewShift {
					person: Some(person(1)),
					area: areas[0].id.clone(),
					hours: hours(MockOrganization::monday(), -48, 4),
					note: None,
				};
				let made =
					staff.create_shift(new.clone(), CallToken::mint()).await?;
				made.area.clone().xpect_eq(areas[0].id.clone());
				staff.clock_on(person(1), areas[0].id.clone()).await?;
				new.area = areas[1].id.clone();
				staff
					.update_shift(made.id, new)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no shift to another cost centre");
				OK
			})
			.await
			.unwrap();
	}

	/// Hours entered with no times, and leave with no end, are still listed.
	#[beet::test]
	async fn lists_what_has_no_times() {
		let mock = MockEmploymentHero::default();
		let day = Date::from_civil(2026, 3, 10).unwrap();
		{
			let mut organization = mock.organization();
			let mut sheet = organization.timesheets[0].clone();
			sheet["id"] = json!(id(SHEET, 800));
			sheet["date"] = json!(format!("{day}T00:00:00+00:00"));
			sheet["start_time"] = json!(null);
			sheet["end_time"] = json!(null);
			organization.timesheets.push(sheet);
			let mut leave = organization.leave[0].clone();
			leave["id"] = json!(id(LEAVE, 800));
			leave["is_open_ended"] = json!(true);
			organization.leave.push(leave);
		}
		transport(&mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let midnight = ZonedTime::start_of_day(day, zone(SYDNEY))?.at;
				let filter = RosterFilter {
					range: TimeRange::new(
						midnight + Duration::from_secs(5 * 60 * 60),
						midnight + Duration::from_secs(7 * 60 * 60),
					)?,
					people: Vec::new(),
				};
				let found = staff.timesheets(filter, None).await?.items;
				found.len().xpect_eq(1);
				found[0].since.xpect_eq(midnight);
				// their break is time they were there
				found[0].until.xpect_eq(Some(
					midnight + Duration::from_secs(6 * 60 * 60),
				));
				let (first, _) = MockOrganization::away(0);
				let days = DateRange::days(first, first.add_days(20))?;
				staff
					.absences(days, Vec::new(), None)
					.await?
					.items
					.into_iter()
					.find(|absence| absence.id.as_str() == id(LEAVE, 800))
					.unwrap()
					.days
					.xpect_eq(days);
				OK
			})
			.await
			.unwrap();
	}
}
