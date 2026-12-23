//! What Deputy answers, by its
//! [schemas](https://developer.deputy.com/openapi), only the fields read here.
//!
//! Its first version names a shift a `Roster`, an area an `OperationalUnit` and
//! a location a `Company`, writes its fields in `PascalCase` and its times in
//! seconds. Its second does none of that. Either answers what somebody is paid,
//! the kind of leave they take and why beside what is read here: none of it is
//! named, so none is parsed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// An id, a number in most answers and a string in some.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "WireIdOr")]
pub(crate) struct WireId(SmolStr);

#[derive(Deserialize)]
#[serde(untagged)]
enum WireIdOr {
	Number(i64),
	Text(SmolStr),
}

impl From<WireIdOr> for WireId {
	fn from(value: WireIdOr) -> Self {
		match value {
			WireIdOr::Number(number) => number.to_string().into(),
			WireIdOr::Text(text) => text,
		}
		.xmap(Self)
	}
}

impl WireId {
	pub fn as_str(&self) -> &str { &self.0 }

	/// `None` for nobody and nothing, whose id is zero.
	pub fn some(held: Option<Self>) -> Option<SmolStr> {
		held.map(|id| id.0).filter(|id| !id.is_empty() && id != "0")
	}

	/// The number a request writes for the `id` of a `kind`.
	pub fn number(kind: &str, id: &str) -> Result<i64> {
		id.parse::<i64>()
			.ok()
			.filter(|number| *number > 0)
			.ok_or_else(|| {
				bevyhow!("Deputy has no {kind} `{id}`, each being a number")
			})
	}

	/// As [`Self::number`], of each.
	pub fn numbers<'a>(
		kind: &str,
		ids: impl IntoIterator<Item = &'a str>,
	) -> Result<Vec<i64>> {
		ids.into_iter().map(|id| Self::number(kind, id)).collect()
	}
}

// ---- the first version ----

/// A search of one table of the
/// [Resource API](https://developer.deputy.com/docs/resource-api-objects), by
/// every one of its clauses.
#[derive(Debug, Default, Clone)]
pub(crate) struct WireSearch(serde_json::Map<String, Json>);

impl WireSearch {
	/// How many a page holds. No order of its own is documented, nor that a
	/// page is ever short before the last.
	pub const PAGE: usize = 100;

	/// Only those whose `field` is `kind` of `data`, ie `lt`.
	pub fn and(
		mut self,
		field: &str,
		kind: &str,
		data: impl Into<Json>,
	) -> Self {
		let name = format!("s{}", self.0.len() + 1);
		let clause = json!({
			"field": field,
			"type": kind,
			"data": data.into(),
		});
		self.0.insert(name, clause);
		self
	}

	/// Only those of `people`, all of them where it is empty.
	pub fn of(self, people: &[StaffId]) -> Result<Self> {
		match people.is_empty() {
			true => self,
			false => {
				let ids = people.iter().map(|person| person.as_str());
				self.and("Employee", "in", WireId::numbers("employee", ids)?)
			}
		}
		.xok()
	}

	/// The page `page` names, and where it starts.
	pub fn body(&self, page: Option<&PageCursor>) -> Result<(Json, usize)> {
		let start = match page {
			Some(page) => page.as_str().parse::<usize>()?,
			None => 0,
		};
		let mut body = json!({
			"sort": { "Id": "asc" },
			"start": start,
			"max": Self::PAGE,
		});
		// one of no clauses is left out, an empty list being no object
		if !self.0.is_empty() {
			body["search"] = Json::Object(self.0.clone());
		}
		(body, start).xok()
	}
}

/// A [shift](https://developer.deputy.com/docs/getting-shifts).
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireRoster {
	id: WireId,
	start_time: i64,
	end_time: i64,
	#[serde(default)]
	operational_unit: Option<WireId>,
	#[serde(default)]
	employee: Option<WireId>,
	#[serde(default)]
	comment: Option<String>,
	#[serde(default)]
	published: Option<bool>,
}

impl WireRoster {
	pub fn shift(self) -> Result<Shift> {
		Shift {
			id: ShiftId::parse(self.id.as_str())?,
			person: WireId::some(self.employee)
				.map(|id| StaffId::parse(&id))
				.transpose()?,
			area: WireShift::area_id(self.operational_unit)?,
			hours: TimeRange::new(
				Timestamp::from_secs(self.start_time),
				Timestamp::from_secs(self.end_time),
			)?,
			note: WireShift::note(self.comment),
			state: WireShift::state(self.published),
		}
		.xok()
	}
}

/// A shift as far as a feed or a delivery reads it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireModified {
	id: WireId,
	modified: SmolStr,
}

impl WireModified {
	pub fn item(self) -> Result<ModifiedItem> {
		ModifiedItem {
			modified: WireShift::time(&self.modified)?,
			id: self.id.0,
		}
		.xok()
	}
}

/// A [timesheet](https://developer.deputy.com/docs/timesheet).
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireTimesheet {
	pub id: WireId,
	employee: WireId,
	start_time: i64,
	#[serde(default)]
	end_time: Option<i64>,
	#[serde(default)]
	time_approved: bool,
	#[serde(default)]
	discarded: Option<bool>,
	#[serde(default)]
	is_in_progress: Option<bool>,
	#[serde(default)]
	is_leave: Option<bool>,
	#[serde(default)]
	exported: Option<bool>,
	#[serde(default)]
	pay_staged: Option<bool>,
}

impl WireTimesheet {
	/// Whether it is of hours worked, and not of leave or thrown out.
	pub fn is_worked(&self) -> bool {
		self.discarded != Some(true) && self.is_leave != Some(true)
	}

	pub fn is_running(&self) -> bool { self.is_in_progress == Some(true) }

	/// Whether its hours have gone to payroll, or been marked as paid.
	pub fn is_processed(&self) -> bool {
		self.exported == Some(true) || self.pay_staged == Some(true)
	}

	pub fn timesheet(self) -> Result<Timesheet> {
		let state = match (self.is_running(), self.time_approved) {
			(true, _) => TimesheetState::Running,
			(false, true) => TimesheetState::Approved,
			(false, false) => TimesheetState::Finished,
		};
		Timesheet {
			id: TimesheetId::parse(self.id.as_str())?,
			person: StaffId::parse(self.employee.as_str())?,
			since: Timestamp::from_secs(self.start_time),
			until: match state {
				TimesheetState::Running => None,
				_ => self.end_time.map(Timestamp::from_secs),
			},
			state,
		}
		.xok()
	}
}

/// A [leave request](https://developer.deputy.com/docs/leave), its kind and
/// what is said of it left where they are.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireLeave {
	id: WireId,
	employee: WireId,
	date_start: SmolStr,
	date_end: SmolStr,
	status: i64,
}

impl WireLeave {
	pub fn absence(self) -> Result<Absence> {
		// dated where they work, whatever time of day follows
		let day = |text: &str| {
			text.get(..10)
				.ok_or_else(|| bevyhow!("`{text}` holds no date"))
				.and_then(Date::parse)
		};
		Absence {
			id: AbsenceId::parse(self.id.as_str())?,
			person: StaffId::parse(self.employee.as_str())?,
			days: DateRange::days(
				day(&self.date_start)?,
				day(&self.date_end)?,
			)?,
			state: match self.status {
				0 => AbsenceState::Requested,
				// 4 is the days approved and 5 the pay
				1 | 4 | 5 => AbsenceState::Approved,
				2 => AbsenceState::Declined,
				3 => AbsenceState::Canceled,
				other => AbsenceState::Unknown(other.to_string().into()),
			},
		}
		.xok()
	}
}

/// A webhook as it is listed, its headers holding a secret and so unread.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireWebhook {
	pub id: WireId,
	#[serde(default)]
	pub topic: SmolStr,
	#[serde(default)]
	pub address: String,
}

// ---- the second version ----

/// An answer of one record.
#[derive(Deserialize)]
pub(crate) struct WireOne<T> {
	pub data: T,
}

/// An answer of a page of records.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WirePage<T> {
	/// People are under a name of their own.
	#[serde(alias = "result")]
	pub data: Vec<T>,
	#[serde(rename = "nextCursor", default)]
	next: Option<SmolStr>,
}

impl<T> WirePage<T> {
	const MOST: usize = 100;

	/// What `request` asks, of the page `page` names.
	pub fn request(request: Request, page: Option<&PageCursor>) -> Request {
		let request = request.with_param("limit", &Self::MOST.to_string());
		match page {
			Some(page) => request.with_param("cursor", page.as_str()),
			None => request,
		}
	}

	/// An empty cursor is none.
	pub fn next(&self) -> Option<PageCursor> {
		self.next
			.as_ref()
			.filter(|next| !next.is_empty())
			.map(|next| PageCursor::new(next.clone()))
	}
}

/// [Somebody](https://developer.deputy.com/reference/employeesv2controller_list),
/// each in an envelope of their own.
#[derive(Deserialize)]
pub(crate) struct WireEmployee {
	pub data: WirePerson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePerson {
	id: WireId,
	#[serde(default)]
	display_name: SmolStr,
	/// Left out, as a `false` may be, for somebody who has gone.
	#[serde(default)]
	pub active: bool,
}

impl WirePerson {
	/// All that is asked for of anybody.
	pub const FIELDS: &'static str = "id,displayName,active";

	pub fn member(self) -> Result<StaffMember> {
		StaffMember {
			id: StaffId::parse(self.id.as_str())?,
			name: self.display_name,
		}
		.xok()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireArea {
	pub id: WireId,
	pub name: SmolStr,
	#[serde(default)]
	pub location_id: Option<WireId>,
}

#[derive(Deserialize)]
pub(crate) struct WireLocation {
	pub id: WireId,
	pub name: SmolStr,
}

/// A [shift](https://developer.deputy.com/reference/scheduleshiftv2controller_list).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireShift {
	id: WireId,
	start: SmolStr,
	end: SmolStr,
	#[serde(default)]
	area: Option<WireId>,
	#[serde(default)]
	employee: Option<WireId>,
	#[serde(default)]
	note: Option<String>,
	#[serde(default)]
	is_published: Option<bool>,
	/// What a change says again, as nothing says that leaving it out keeps it.
	#[serde(flatten)]
	kept: WireKept,
}

/// What a shift holds that no contract names, sent back as it came.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireKept {
	/// Each by how far into its shift it is, and by its own dates.
	mealbreak_slots: Vec<serde_json::Map<String, Json>>,
	#[serde(skip_serializing_if = "Option::is_none")]
	approval_required: Option<bool>,
	#[serde(skip_serializing_if = "Option::is_none")]
	shift_template: Option<i64>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	custom_fields: Vec<Json>,
}

impl WireShift {
	pub fn shift(self) -> Result<Shift> {
		Shift {
			id: ShiftId::parse(self.id.as_str())?,
			person: WireId::some(self.employee)
				.map(|id| StaffId::parse(&id))
				.transpose()?,
			area: Self::area_id(self.area)?,
			hours: TimeRange::new(
				Self::time(&self.start)?,
				Self::time(&self.end)?,
			)?,
			note: Self::note(self.note),
			state: Self::state(self.is_published),
		}
		.xok()
	}

	/// The body writing `new`, as a draft.
	pub fn draft(new: &NewShift) -> Result<Json> {
		json!({
			"start": new.hours.since.format_iso8601(),
			"end": new.hours.until.format_iso8601(),
			"area": WireId::number("area", new.area.as_str())?,
			// nobody is zero, by the guide to shift offers
			"employee": match &new.person {
				Some(person) => WireId::number("employee", person.as_str())?,
				None => 0,
			},
			"note": new.note.as_deref().unwrap_or_default(),
			"isOpen": new.person.is_none(),
			"isPublished": false,
		})
		.xok()
	}

	/// The body writing `new` over this one, seen by staff if this one is.
	pub fn change(&self, new: &NewShift) -> Result<Json> {
		let mut body = Self::draft(new)?;
		body["id"] = json!(WireId::number("shift", self.id.as_str())?);
		body["isPublished"] = json!(self.is_published == Some(true));
		let mut kept = self.kept.clone();
		for slot in &mut kept.mealbreak_slots {
			// the shift may move, and its breaks with it
			slot.remove("startDateTime");
			slot.remove("endDateTime");
		}
		if let (Json::Object(body), Json::Object(kept)) =
			(&mut body, serde_json::to_value(&kept)?)
		{
			body.extend(kept);
		}
		body.xok()
	}

	pub fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no time of Deputy's"))
	}

	/// An open shift is in an area too.
	fn area_id(area: Option<WireId>) -> Result<AreaId> {
		let area = WireId::some(area)
			.ok_or_else(|| bevyhow!("a shift of Deputy's names no area"))?;
		AreaId::parse(&area)
	}

	fn note(note: Option<String>) -> Option<String> {
		note.filter(|note| !note.is_empty())
	}

	/// Nothing tells a published shift changed since from one that is not.
	fn state(is_published: Option<bool>) -> ShiftState {
		match is_published {
			Some(true) => ShiftState::Published,
			_ => ShiftState::Draft,
		}
	}
}

/// What approving a timesheet answers.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireApproved {
	pub processed_timesheet: WireProcessed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProcessed {
	#[serde(default)]
	pub time_approved: bool,
}

/// The product's own error, for what it was never asked or answered with none.
pub(crate) struct DeputyError;

impl DeputyError {
	pub fn new(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Deputy::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What `err` was refused as, `None` where it is no refusal.
	pub fn kind(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}
}
