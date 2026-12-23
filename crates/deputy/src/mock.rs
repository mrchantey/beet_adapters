//! [`MockDeputy`], one business at Deputy, and the suite run over it.
//!
//! Written from Deputy's own
//! [schemas](https://developer.deputy.com/openapi) of both versions, and from
//! its guides to the
//! [Resource API](https://developer.deputy.com/docs/resource-api-objects),
//! [shifts](https://developer.deputy.com/docs/getting-shifts),
//! [timesheets](https://developer.deputy.com/docs/timesheet-management-calls),
//! [leave](https://developer.deputy.com/docs/leave),
//! [errors](https://developer.deputy.com/docs/common-errors-supporting-your-customers)
//! and [webhooks](https://developer.deputy.com/docs/webhook-overview).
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

const HOUR: i64 = 60 * 60;
/// How many work there, one more having left.
const PEOPLE: i64 = 45;
/// How many shifts make three pages of a hundred.
const MANY: i64 = 210;
/// How many of the timesheets are finished and not approved.
const FINISHED: i64 = 40;
/// Timesheets of none of the hours worked: leave, and one thrown out.
const LEAVE: i64 = 901;
const DISCARDED: i64 = 902;
/// Gone to payroll with nobody having approved it.
const EXPORTED: i64 = 903;
const CHEF: i64 = 1;
const FLOOR: i64 = 2;

/// A clone is the same business.
#[derive(Clone)]
struct MockDeputy(Arc<Mutex<MockBusiness>>);

/// Each table as the first version of the API answers it.
struct MockBusiness {
	shifts: Vec<Json>,
	timesheets: Vec<Json>,
	leave: Vec<Json>,
	webhooks: Vec<Json>,
	/// The shifts of each publishing, and how staff were told of them.
	published: Vec<(Vec<i64>, Json)>,
	/// Shifts taken to be published, and not yet so.
	publishing: Vec<i64>,
	/// Shifts the business's rules block from being published.
	blocked: Vec<i64>,
	made: i64,
}

/// The status and message of a refusal.
struct Refused(StatusCode, &'static str);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	const MISSING: Self = Self(StatusCode::NOT_FOUND, "Resource not found");

	const fn invalid(message: &'static str) -> Self {
		Self(StatusCode::BAD_REQUEST, message)
	}
}

impl MockDeputy {
	fn business(&self) -> MutexGuard<'_, MockBusiness> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(status: StatusCode, body: &Json) -> Response {
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}

	/// In the format of the guide to errors.
	fn refusal(refused: &Refused) -> Response {
		Self::respond(
			refused.0,
			&json!({
				"success": false,
				"error": {
					"code": refused.0.as_u16(),
					"message": refused.1,
					"details": [],
				},
			}),
		)
	}
}

impl Default for MockDeputy {
	/// A kitchen open all hours in the far future, and what was worked there
	/// before it.
	fn default() -> Self {
		// 1. six hours each, one after another
		let shifts = (0..MANY)
			.map(|index| {
				let start = MockBusiness::monday() + index * 6 * HOUR;
				let is_open = index == 7;
				json!({
					"Id": index + 1,
					"StartTime": start,
					"EndTime": start + 6 * HOUR,
					"OperationalUnit": index % 2 + 1,
					"Employee": if is_open { 0 } else { index % 5 + 1 },
					"Comment": if index == 3 { json!("Stocktake") } else { json!(null) },
					"Published": index % 2 == 1,
					"Open": is_open,
				})
			})
			.map(|shift| MockBusiness::roster(shift, MockBusiness::long_ago()))
			.collect();
		// 2. the same, worked, and three that are not to be listed as such
		let sheet = |id: i64, index: i64| {
			let start = MockBusiness::monday() + index * 6 * HOUR;
			json!({
				"Id": id,
				"Employee": index % 5 + 1,
				"StartTime": start,
				"EndTime": start + 6 * HOUR,
				"OperationalUnit": index % 2 + 1,
				"TimeApproved": id > FINISHED,
			})
		};
		let mut timesheets = (0..MANY)
			.map(|index| MockBusiness::timesheet(sheet(index + 1, index)))
			.collect::<Vec<_>>();
		for (id, field, value) in [
			(LEAVE, "IsLeave", json!(true)),
			(DISCARDED, "Discarded", json!(true)),
			(EXPORTED, "Exported", json!(true)),
		] {
			let mut held = MockBusiness::timesheet(sheet(id, MANY + 100));
			held["TimeApproved"] = json!(false);
			held[field] = value;
			timesheets.push(held);
		}
		// 3. one away for each state a request may be in, and one for none
		let leave = (0..=6)
			.map(|status| {
				let (first, last) = MockBusiness::away(status);
				json!({
					"Id": status + 1,
					"Employee": status % 3 + 1,
					"EmployeeHistory": 1,
					"Company": 1,
					"LeaveRule": 3,
					"DateStart": format!("{first}T00:00:00+10:00"),
					"DateEnd": format!("{last}T23:59:59+10:00"),
					"Days": 2.0,
					"Comment": "It is nobody's business",
					"Status": status,
					"AllDay": true,
					"Modified": MockBusiness::long_ago(),
				})
			})
			.collect();
		Self(Arc::new(Mutex::new(MockBusiness {
			shifts,
			timesheets,
			leave,
			webhooks: Vec::new(),
			published: Vec::new(),
			publishing: Vec::new(),
			blocked: Vec::new(),
			made: 1000,
		})))
	}
}

impl MockBusiness {
	fn long_ago() -> String { "2026-12-01T09:00:00+10:00".into() }

	/// The first of October 2040, in seconds.
	fn monday() -> i64 {
		Timestamp::parse_rfc3339("2040-10-01T00:00:00Z")
			.unwrap()
			.secs()
	}

	/// The days of the leave whose status is `status`, two each.
	fn away(status: i64) -> (Date, Date) {
		let first = Date::from_civil(2040, 10, 1).unwrap().add_days(status * 2);
		(first, first.add_days(1))
	}

	/// A time as Deputy writes one, by the second where the business is.
	fn time(secs: i64) -> String {
		let local = Timestamp::from_secs(secs + 10 * HOUR).format_iso8601();
		format!("{}+10:00", &local[..19])
	}

	fn now() -> String { Self::time(Timestamp::now().secs()) }

	/// What a shift is answered with beside `held`.
	fn roster(mut held: Json, modified: String) -> Json {
		let more = json!({
			"Date": Self::time(held["StartTime"].as_i64().unwrap()),
			"Mealbreak": Self::long_ago(),
			"Slots": [{
				"blnEmptySlot": false,
				"strType": "B",
				"intStart": 900,
				"intEnd": 2700,
				"strTypeName": "Meal Break",
			}],
			"TotalTime": 5.5,
			"Cost": 220,
			"OnCost": 220,
			"Warning": "",
			"ApprovalRequired": false,
			"ConfirmStatus": 0,
			"SwapStatus": 0,
			"ShiftTemplate": 1,
			"Creator": 1,
			"Created": Self::long_ago(),
			"Modified": modified,
			"_DPMetaData": { "System": "Roster" },
		});
		held.as_object_mut()
			.unwrap()
			.extend(more.as_object().unwrap().clone());
		held
	}

	fn timesheet(mut held: Json) -> Json {
		let more = json!({
			"Date": Self::time(held["StartTime"].as_i64().unwrap()),
			"TotalTime": 5.5,
			"Cost": 345,
			"Discarded": null,
			"IsInProgress": false,
			"IsLeave": false,
			"LeaveRule": null,
			"PayRuleApproved": false,
			"Exported": null,
			"PayStaged": false,
			"Modified": Self::long_ago(),
		});
		for (name, value) in more.as_object().unwrap() {
			held[name] = value.clone();
		}
		held
	}

	/// A shift as the second version of the API answers it.
	fn shift(held: &Json) -> Json {
		let start = held["StartTime"].as_i64().unwrap();
		json!({
			"id": held["Id"],
			"start": Self::time(start),
			"end": Self::time(held["EndTime"].as_i64().unwrap()),
			"mealbreakDuration": 30.0,
			"mealbreakSlots": [{
				"slotType": "BREAK",
				"start": 900,
				"end": 2700,
				"state": "NOT_START",
				"isMandatory": true,
				"type": "MEAL_BREAK",
				"typeLabel": "Meal Break",
				"startDateTime": Self::time(start + 900),
				"endDateTime": Self::time(start + 2700),
			}],
			"duration": 5.5,
			"cost": 220.0,
			"area": held["OperationalUnit"],
			"employee": held["Employee"],
			"note": held["Comment"].as_str().unwrap_or_default(),
			"warning": "",
			"isPublished": held["Published"],
			"timesheet": 0,
			"isOpen": held["Open"],
			"approvalRequired": held["ApprovalRequired"],
			"shiftTemplate": held["ShiftTemplate"],
			"customFields": [],
			"canEdit": true,
			"creator": 1,
			"createdAt": Self::long_ago(),
			"modifiedAt": held["Modified"],
			"location": 1,
		})
	}

	fn find<'a>(
		table: &'a mut [Json],
		id: &str,
	) -> std::result::Result<&'a mut Json, Refused> {
		let id = id.parse::<i64>().map_err(|_| Refused::MISSING)?;
		table
			.iter_mut()
			.find(|held| held["Id"] == json!(id))
			.ok_or(Refused::MISSING)
	}

	/// Whether `held` is what a clause asks for. A date is compared by its
	/// day, and a time by its instant.
	fn holds(held: &Json, clause: &Json) -> std::result::Result<bool, Refused> {
		let field = clause["field"]
			.as_str()
			.ok_or(Refused::invalid("a clause names no field"))?;
		let wanted = &clause["data"];
		let value = held.get(field).ok_or(Refused::invalid("no such field"))?;
		let number = |value: &Json| match value {
			Json::Bool(value) => Some(i64::from(*value)),
			Json::Number(value) => value.as_i64(),
			Json::String(text) => match Timestamp::parse_rfc3339(text) {
				Some(time) if field == "Modified" => Some(time.secs()),
				_ => Date::parse(text.get(..10)?)
					.ok()
					.map(|day| day.timestamp().secs()),
			},
			_ => None,
		};
		let (left, right) = (number(value), number(wanted));
		Ok(match clause["type"].as_str() {
			Some("eq") => left.is_some() && left == right,
			Some("lt") => left < right,
			Some("le") => left <= right,
			Some("gt") => left > right,
			Some("ge") => left >= right,
			Some("in") => wanted
				.as_array()
				.ok_or(Refused::invalid("a set is an array"))?
				.contains(value),
			_ => return Err(Refused::invalid("no such operator")),
		})
	}

	/// A search of a table, by its body.
	fn query(table: &[Json], body: &Json) -> Answer {
		let clauses = match &body["search"] {
			Json::Null => Vec::new(),
			Json::Object(clauses) => clauses.values().collect(),
			_ => return Err(Refused::invalid("a search is an object")),
		};
		let mut found = Vec::new();
		for held in table {
			let mut is_found = true;
			for clause in &clauses {
				is_found &= Self::holds(held, clause)?;
			}
			if is_found {
				found.push(held.clone());
			}
		}
		if body["sort"]["Id"] == json!("asc") {
			found.sort_by_key(|held| held["Id"].as_i64());
		}
		let start = body["start"].as_u64().unwrap_or_default() as usize;
		let max = body["max"].as_u64().unwrap_or(100).min(500) as usize;
		Ok(found.into_iter().skip(start).take(max).collect())
	}

	/// A page of the second version, twenty at most whatever is asked.
	fn page(parts: &RequestParts, name: &str, items: Vec<Json>) -> Answer {
		let first = match parts.get_param("cursor") {
			Some(cursor) => cursor
				.strip_prefix("from-")
				.and_then(|first| first.parse::<usize>().ok())
				.ok_or(Refused::invalid("Invalid cursor"))?,
			None => 0,
		};
		let last = first + 20;
		let next = match last < items.len() {
			true => format!("from-{last}"),
			false => String::new(),
		};
		let items = items.into_iter().skip(first).take(20).collect::<Json>();
		Ok(json!({ "success": true, name: items, "nextCursor": next }))
	}

	/// Only what is active, as the filter of areas and locations asks.
	fn active(
		parts: &RequestParts,
		items: Vec<Json>,
	) -> std::result::Result<Vec<Json>, Refused> {
		match parts.get_param("filters[]") {
			Some("isActive:1") => Ok(items
				.into_iter()
				.filter(|item| item["isActive"] == json!(true))
				.collect()),
			None => Ok(items),
			Some(_) => Err(Refused::invalid("Invalid filter")),
		}
	}

	fn answer(
		&mut self,
		parts: &RequestParts,
		body: std::result::Result<Json, Refused>,
	) -> Answer {
		let path = parts.path().clone();
		let path = path.iter().map(|part| part.as_str()).collect::<Vec<_>>();
		match (*parts.method(), &path[1..]) {
			(HttpMethod::Get, ["v1", "me"]) => {
				Ok(json!({ "Name": "Ada Hill", "Employee": 1 }))
			}
			(HttpMethod::Post, ["v1", "resource", table, "QUERY"]) => {
				let body = body?;
				if *table == "Roster" {
					// what was taken to be published is, a look later
					let shown = core::mem::take(&mut self.publishing);
					let found = Self::query(&self.shifts, &body);
					for id in shown {
						if let Ok(shift) =
							Self::find(&mut self.shifts, &id.to_string())
						{
							shift["Published"] = json!(true);
							shift["Modified"] = json!(Self::now());
						}
					}
					return found;
				}
				let table = match *table {
					"Timesheet" => &self.timesheets,
					"Leave" => &self.leave,
					"Webhook" => &self.webhooks,
					_ => return Err(Refused::MISSING),
				};
				Self::query(table, &body)
			}
			(HttpMethod::Get, ["v1", "resource", "Roster", id]) => {
				Self::find(&mut self.shifts, id).cloned()
			}
			(HttpMethod::Get, ["v1", "resource", "Timesheet", id]) => {
				Self::find(&mut self.timesheets, id).cloned()
			}
			(HttpMethod::Post, ["v1", "resource", "Webhook"]) => {
				self.add_webhook(body?)
			}
			(HttpMethod::Delete, ["v1", "resource", "Webhook", id]) => {
				Self::find(&mut self.webhooks, id)?;
				self.webhooks.retain(|held| held["Id"].to_string() != **id);
				Ok(json!({ "success": true }))
			}
			(method, ["management", "v2", rest @ ..]) => {
				let rest = rest.to_vec();
				self.manage(method, &rest, parts, body)
			}
			(HttpMethod::Post, ["tsa", "v2", "timesheets", act]) => {
				let id = act
					.strip_suffix(":approve-time-sync")
					.ok_or(Refused::MISSING)?;
				let sheet = Self::find(&mut self.timesheets, id)?;
				sheet["TimeApproved"] = json!(true);
				Ok(json!({
					"success": true,
					"processedTimesheet": {
						"id": sheet["Id"],
						"employeeId": sheet["Employee"],
						"timeApproved": true,
						"payRuleApproved": false,
						"payReturns": [],
					},
					"otherAffectedTimesheets": [],
				}))
			}
			_ => Err(Refused::MISSING),
		}
	}

	/// The second version's calls of a manager.
	fn manage(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		parts: &RequestParts,
		body: std::result::Result<Json, Refused>,
	) -> Answer {
		let done = |data: Json| Ok(json!({ "success": true, "data": data }));
		match (method, path) {
			(HttpMethod::Get, ["employees"]) => {
				if parts.get_param("fieldMask") != Some("id,displayName,active")
				{
					return Err(Refused::invalid("more than is needed"));
				}
				let people = (1..=PEOPLE + 1)
					.map(|id| {
						let person = json!({
							"id": id.to_string(),
							"displayName": Self::name(id),
							"active": id <= PEOPLE,
						});
						json!({ "data": person, "externalId": "" })
					})
					.collect();
				Self::page(parts, "result", people)
			}
			(HttpMethod::Get, ["areas"]) => {
				let areas = [
					(CHEF, "Chef", 1, true),
					(FLOOR, "Floor", 2, true),
					(3, "Drive-through", 1, false),
					(4, "Stall", 3, true),
					(5, "Pop-up", 1, true),
				]
				.map(|(id, name, location, is_active)| {
					json!({
						"id": id,
						"name": name,
						"locationId": location,
						"isActive": is_active,
						"isOnRoster": true,
					})
				});
				// the last is in the trash, still active, and listed unless
				// left out, by
				// https://developer.deputy.com/openapi/deputy-v2-api.json
				let is_all = parts.get_param("excludeSoft") != Some("1");
				let areas = areas
					.into_iter()
					.filter(|area| is_all || area["id"] != json!(5))
					.collect::<Vec<_>>();
				Self::page(parts, "data", Self::active(parts, areas)?)
			}
			(HttpMethod::Get, ["locations"]) => {
				let locations = [
					(1, "Crown Street", true),
					(2, "Harbor", true),
					(3, "Old Market", false),
				]
				.map(|(id, name, is_active)| {
					json!({ "id": id, "name": name, "isActive": is_active })
				});
				Self::page(
					parts,
					"data",
					Self::active(parts, locations.into())?,
				)
			}
			(HttpMethod::Get, ["shifts", id]) => {
				done(Self::shift(Self::find(&mut self.shifts, id)?))
			}
			(HttpMethod::Post, ["shifts"]) => {
				let asked = &body?["shift"];
				self.made += 1;
				let mut held = Self::roster(
					json!({ "Id": self.made, "StartTime": 0 }),
					Self::now(),
				);
				Self::write(&mut held, asked)?;
				let answer = Self::shift(&held);
				self.shifts.push(held);
				done(answer)
			}
			(HttpMethod::Put, ["shifts", id]) => {
				let held = Self::find(&mut self.shifts, id)?;
				let asked = &body?["shift"];
				if asked["id"] != held["Id"]
					|| asked["mealbreakSlots"][0]["start"] != json!(900)
					|| asked["shiftTemplate"] != json!(1)
				{
					return Err(Refused::invalid("a break was dropped"));
				}
				Self::write(held, asked)?;
				held["Modified"] = json!(Self::now());
				done(Self::shift(held))
			}
			(HttpMethod::Delete, ["shifts", id]) => {
				Self::find(&mut self.shifts, id)?;
				self.shifts.retain(|held| held["Id"].to_string() != **id);
				Ok(json!({ "success": true }))
			}
			(HttpMethod::Post, ["shifts:publish"]) => {
				let body = body?;
				if body["isAllLocationsMode"] != json!(false) {
					return Err(Refused::invalid("everybody would be told"));
				}
				let ids = body["shiftIds"]
					.as_array()
					.ok_or(Refused::invalid("shiftIds"))?
					.iter()
					.filter_map(Json::as_i64)
					.collect::<Vec<_>>();
				for id in &ids {
					Self::find(&mut self.shifts, &id.to_string())?;
				}
				// a block is told in the answer, by
				// https://developer.deputy.com/reference/scheduleshiftv2controller_publish
				if ids.iter().any(|id| self.blocked.contains(id)) {
					return Ok(json!({
						"success": true,
						"data": { "validation": {
							"errors": [{
								"reason": "Unavailable",
								"employeeId": 1,
								"employeeName": Self::name(1),
							}],
							"isHardBlock": true,
						}},
					}));
				}
				self.publishing.extend(&ids);
				self.published.push((ids, body["notificationMode"].clone()));
				Ok(json!({
					"success": true,
					"data": {},
					"metadata": { "operation": { "operationId": "op-1" } },
				}))
			}
			(HttpMethod::Post, ["timesheets:start"]) => {
				let body = body?;
				let person = &body["employeeId"];
				let is_on = self.timesheets.iter().any(|sheet| {
					sheet["Employee"] == *person
						&& sheet["IsInProgress"] == json!(true)
				});
				if is_on {
					return Err(Refused(
						StatusCode::CONFLICT,
						"You already have another timesheet in progress",
					));
				}
				self.made += 1;
				let mut sheet = Self::timesheet(json!({
					"Id": self.made,
					"Employee": person,
					"StartTime": Timestamp::now().secs(),
					"EndTime": null,
					"OperationalUnit": body["areaId"],
					"TimeApproved": false,
				}));
				sheet["IsInProgress"] = json!(true);
				self.timesheets.push(sheet);
				done(json!({ "id": self.made, "inProgress": true }))
			}
			(HttpMethod::Post, ["timesheets", act]) => {
				let id = act.strip_suffix(":end").ok_or(Refused::MISSING)?;
				let sheet = Self::find(&mut self.timesheets, id)?;
				if sheet["IsInProgress"] != json!(true) {
					return Err(Refused(
						StatusCode::PRECONDITION_FAILED,
						"Your timesheet is no longer in progress so cannot be \
						 submitted",
					));
				}
				sheet["IsInProgress"] = json!(false);
				sheet["EndTime"] = json!(Timestamp::now().secs());
				done(json!({ "id": sheet["Id"], "inProgress": false }))
			}
			_ => Err(Refused::MISSING),
		}
	}

	/// Write what is asked over a shift, by the fields the reference has.
	fn write(
		held: &mut Json,
		asked: &Json,
	) -> std::result::Result<(), Refused> {
		let time = |field: &'static str| {
			asked[field]
				.as_str()
				.and_then(Timestamp::parse_rfc3339)
				.map(|time| json!(time.secs()))
				.ok_or(Refused::invalid(field))
		};
		let (start, end) = (time("start")?, time("end")?);
		if ![json!(CHEF), json!(FLOOR)].contains(&asked["area"]) {
			return Err(Refused::invalid("area"));
		}
		let is_open = asked["isOpen"] == json!(true);
		if is_open != (asked["employee"] == json!(0)) {
			return Err(Refused::invalid("employee"));
		}
		for (name, value) in [
			("StartTime", start),
			("EndTime", end),
			("OperationalUnit", asked["area"].clone()),
			("Employee", asked["employee"].clone()),
			("Comment", asked["note"].clone()),
			("Open", asked["isOpen"].clone()),
			("Published", asked["isPublished"].clone()),
		] {
			held[name] = value;
		}
		Ok(())
	}

	fn add_webhook(&mut self, mut body: Json) -> Answer {
		for field in ["Topic", "Enabled", "Type", "Address"] {
			if body[field].is_null() {
				return Err(Refused::invalid("Bad request"));
			}
		}
		self.made += 1;
		body["Id"] = json!(self.made);
		body["Modified"] = json!(Self::now());
		self.webhooks.push(body.clone());
		Ok(body)
	}

	fn name(id: i64) -> String { format!("Person {id}") }
}

impl VendorMock for MockDeputy {
	fn install(&self, app: &mut App) { app.add_plugins(DeputyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let body = serde_json::from_slice::<Json>(&body)
				.map_err(|_| Refused::invalid("Invalid request payload"));
			match this.business().answer(&parts, body) {
				Ok(answer) => Self::respond(StatusCode::OK, &answer),
				Err(refused) => Self::refusal(&refused),
			}
			.xok()
		})
	}

	/// The statuses of the schema of the first version.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Refused(
				StatusCode::UNAUTHORIZED,
				"Authentication required or invalid token",
			),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => Refused(
				StatusCode::FORBIDDEN,
				"Forbidden: token lacks access to this resource",
			),
			MockRefusal::NotFound => Refused::MISSING,
			MockRefusal::Unavailable => {
				return Some(Response::from_status(
					StatusCode::SERVICE_UNAVAILABLE,
				));
			}
			// no limit is documented, nor that a cursor lapses
			MockRefusal::Throttled { .. }
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xmap(|refused| Self::refusal(&refused))
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut business = self.business();
		match event {
			MockEvent::Arrives { .. } => {
				business.made += 1;
				let mut made = business.shifts[0].clone();
				made["Id"] = json!(business.made);
				made["Modified"] = json!(MockBusiness::now());
				business.shifts.push(made);
			}
			MockEvent::Changes { .. } => {
				business.shifts[0]["Modified"] = json!(MockBusiness::now());
			}
			MockEvent::Vanishes { .. } => {
				business.shifts.remove(0);
			}
		}
	}
}

mod test {
	use super::*;

	/// The business's account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<DeputyAccount bx:ref="cafe" name="cafe" secret="deputy" install="cornercafe.au"/>
			<Deputy account=$entity:cafe {product}/>"#
		)
	}

	fn person(id: i64) -> StaffId { StaffId::parse(&id.to_string()).unwrap() }
	fn sheet(id: i64) -> TimesheetId {
		TimesheetId::parse(&id.to_string()).unwrap()
	}

	/// So many hours, from the hour `first` of the first shift.
	fn hours(first: i64, count: i64) -> TimeRange {
		let hour = |hour: i64| {
			Timestamp::from_secs(MockBusiness::monday() + hour * HOUR)
		};
		TimeRange::new(hour(first), hour(first + count)).unwrap()
	}

	fn ids(mock: &MockDeputy) -> StaffMockIds {
		let told = mock.clone();
		let area = |id: i64, name: &str, workplace: &str| RosterArea {
			id: AreaId::parse(&id.to_string()).unwrap(),
			name: name.into(),
			workplace: workplace.into(),
		};
		StaffMockIds {
			people: (1..=PEOPLE)
				.map(|id| StaffMember {
					id: person(id),
					name: MockBusiness::name(id).into(),
				})
				.collect(),
			areas: vec![
				area(CHEF, "Chef", "Crown Street"),
				area(FLOOR, "Floor", "Harbor"),
			],
			// an hour into the first, and to an hour before the end of the last
			rostered: hours(1, MANY * 6 - 2),
			shifts: (0..MANY)
				.map(|index| Shift {
					id: ShiftId::parse(&(index + 1).to_string()).unwrap(),
					person: (index != 7).then(|| person(index % 5 + 1)),
					area: AreaId::parse(&(index % 2 + 1).to_string()).unwrap(),
					hours: hours(index * 6, 6),
					note: (index == 3).then(|| "Stocktake".into()),
					state: match index % 2 {
						0 => ShiftState::Draft,
						_ => ShiftState::Published,
					},
				})
				.collect(),
			missing: ShiftId::parse("999999").unwrap(),
			free: hours(-24 * 60, 24 * 30),
			told: Arc::new(move |id| {
				told.business()
					.published
					.iter()
					.filter(|(ids, _)| {
						ids.iter().any(|held| held.to_string() == id.as_str())
					})
					.count()
			}),
			worked: hours(1, MANY * 6 - 2),
			timesheets: (0..MANY)
				.map(|index| {
					let TimeRange { since, until } = hours(index * 6, 6);
					Timesheet {
						id: sheet(index + 1),
						person: person(index % 5 + 1),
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
			working: None,
			processed: Some(sheet(EXPORTED)),
			// from the second day of the first to the first day of the last
			away: DateRange::days(
				MockBusiness::away(0).1,
				MockBusiness::away(6).0,
			)
			.unwrap(),
			absences: [
				AbsenceState::Requested,
				AbsenceState::Approved,
				AbsenceState::Declined,
				AbsenceState::Canceled,
				AbsenceState::Approved,
				AbsenceState::Approved,
				AbsenceState::Unknown("6".into()),
			]
			.into_iter()
			.zip(0..)
			.map(|(state, status)| {
				let (first, last) = MockBusiness::away(status);
				Absence {
					id: AbsenceId::parse(&(status + 1).to_string()).unwrap(),
					person: person(status % 3 + 1),
					days: DateRange::days(first, last).unwrap(),
					state,
				}
			})
			.collect(),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_staff() {
		let mock = MockDeputy::default();
		let ids = ids(&mock);
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				StaffClient::run(staff, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// Nobody is told by an SMS, which the business would pay for.
	#[beet::test]
	async fn tells_staff_for_nothing() {
		let mock = MockDeputy::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let shift = ShiftId::parse("1")?;
				staff.publish_shifts(vec![shift], CallToken::mint()).await?;
				mock.business().published.xpect_eq(vec![(
					vec![1],
					json!("PUBLISH_NOTIFICATION_EMAIL_PUSH"),
				)]);
				OK
			})
			.await
			.unwrap();
	}

	/// A hard block is a refusal, whatever else the answer says.
	#[beet::test]
	async fn hears_a_publishing_blocked() {
		let mock = MockDeputy::default();
		mock.business().blocked.push(1);
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				let shift = ShiftId::parse("1")?;
				staff
					.publish_shifts(vec![shift], CallToken::mint())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("the shifts of employee 1");
				mock.business().published.len().xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever forgot to clock off is still found days later, and their hours
	/// are not approved while they run.
	#[beet::test]
	async fn finds_a_forgotten_clock() {
		let mock = MockDeputy::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
				let staff = scene.handle::<StaffClient>().await?;
				staff.clock_on(person(9), AreaId::parse("1")?).await?;
				let now = Timestamp::now();
				const DAY: Duration = Duration::from_secs(24 * 60 * 60);
				if let Some(running) = mock.business().timesheets.last_mut() {
					running["StartTime"] = json!((now - DAY * 4).secs());
				}
				let filter = RosterFilter {
					range: TimeRange::new(now - DAY, now)?,
					people: vec![person(9)],
				};
				let found = staff.timesheets(filter, None).await?.items;
				found.len().xpect_eq(1);
				found[0].until.xpect_none();
				staff
					.approve_timesheet(found[0].id.clone())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("clock them off first");
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		MockTransport::new(MockDeputy::default())
			.run(&scene(r#"watch=["shifts"]"#), async move |scene| {
				let feed = scene.feed("shifts").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// By the headers it was registered with, each a line.
	fn delivery(topic: &str, data: Json, headers: &str) -> Request {
		headers
			.lines()
			.filter_map(|line| line.split_once(": "))
			.fold(
				Request::post("changes/hook/deputy"),
				|request, (name, value)| request.with_header_raw(name, value),
			)
			.with_header_raw("content-type", "application/json")
			.with_body(json!({ "topic": topic, "data": data }).to_string())
	}

	/// One webhook is held for each topic, and a delivery names the shifts it
	/// is of.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockDeputy::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["shifts"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				// 1. subscribed, and again in place of the last
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				let held = mock.business().webhooks.clone();
				held.iter()
					.map(|held| held["Topic"].as_str().unwrap())
					.collect::<Vec<_>>()
					.xpect_eq(DeputyHook::TOPICS.to_vec());
				let headers = held[0]["Headers"].as_str().unwrap();
				// 2. a delivery proves itself by its header
				let shift = mock.business().shifts[0].clone();
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: delivery("Roster.Update", shift.clone(), headers),
						old: None,
					})
					.await?;
				// 3. and says which changed, one removed being a change of its
				// own
				let mut found = Vec::new();
				for (topic, data) in [
					("Roster.Update", shift.clone()),
					("Roster.Delete", json!([shift])),
				] {
					let (parts, body) =
						delivery(topic, data, headers).into_parts();
					let body = body.into_bytes().await?;
					let HookDelivery::Changes(changes) =
						hook.hook.read(parts, body).await?
					else {
						bevybail!("expected the change it is about");
					};
					found.extend(changes);
				}
				found.len().xpect_eq(2);
				for change in &found {
					change
						.event
						.clone()
						.xpect_eq(ChangeEvent::Changed { item: "1".into() });
				}
				(found[0].id != found[1].id).xpect_true();
				// 4. ended, another's address and topic being its own
				let mut business = mock.business();
				for (id, field, value) in [
					(1, "Address", "https://other.example.com/hook"),
					(2, "Topic", "Employee.Insert"),
				] {
					let mut other = held[0].clone();
					other["Id"] = json!(id);
					other[field] = json!(value);
					business.webhooks.push(other);
				}
				drop(business);
				hook.hook.unregister(hook.url(base)).await?;
				mock.business()
					.webhooks
					.iter()
					.map(|held| held["Id"].as_i64().unwrap())
					.collect::<Vec<_>>()
					.xpect_eq(vec![1, 2]);
				OK
			})
			.await
			.unwrap();
	}
}
