//! What Employment Hero answers, by its
//! [reference](https://developer.employmenthero.com/llms.txt), only the fields
//! read here.
//!
//! It answers what somebody is paid, where they live, and the kind of leave
//! they take and why, beside what is read here: none of it is named, so none is
//! parsed.
use crate::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What every answer is wrapped in.
#[derive(Deserialize)]
pub(crate) struct WireData<T> {
	pub data: T,
}

/// A page of a listing.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	items: Vec<T>,
	#[serde(default)]
	total_pages: usize,
}

impl<T: DeserializeOwned> WirePage<T> {
	/// How many a page holds, the most that most listings allow.
	const MOST: usize = 100;

	/// The page of `path` that `page` names, narrowed by `params`.
	pub async fn read(
		api: &ApiClient,
		action: &'static str,
		path: &str,
		params: &[(&str, String)],
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let index = match page {
			Some(page) => page.as_str().parse::<usize>()?,
			None => 1,
		};
		let request = params
			.iter()
			.fold(Request::get(path), |request, (name, value)| {
				request.with_param(name, value)
			})
			.with_param("page_index", &index.to_string())
			.with_param("item_per_page", &Self::MOST.to_string());
		let answer = api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireData<Self>>()?
			.data;
		Paged {
			// a page of none is the last, whatever the total says
			next: (!answer.items.is_empty() && index < answer.total_pages)
				.then(|| PageCursor::new((index + 1).to_string())),
			items: answer.items,
		}
		.xok()
	}

	/// Every record of `path`, narrowed by `params`.
	pub async fn all(
		api: &ApiClient,
		action: &'static str,
		path: &str,
		params: &[(&str, String)],
	) -> Result<Vec<T>> {
		let mut records = Vec::new();
		let mut page = None;
		loop {
			let answer = Self::read(api, action, path, params, page).await?;
			records.extend(answer.items);
			page = answer.next;
			if page.is_none() {
				return records.xok();
			}
		}
	}
}

/// An id, which every record here has as a uuid.
pub(crate) struct WireId;

impl WireId {
	/// The `id` of a `kind` as part of a path, which it cannot leave.
	pub fn path<'a>(kind: &str, id: &'a str) -> Result<&'a str> {
		let is_id = !id.is_empty()
			&& id
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '-');
		match is_id {
			true => id.xok(),
			false => bevybail!("Employment Hero has no {kind} `{id}`"),
		}
	}
}

/// A roster's time: the wall clock's where the work is, its `Z` meaning
/// nothing, by
/// [Update Rostered Shift](https://developer.employmenthero.com/api-references/rostered-shift/update-rostered-shift/v1.md).
pub(crate) struct WireTime;

impl WireTime {
	/// The wall clock's reading alone, ie `2024-06-14T09:00:00`.
	fn local(text: &str) -> &str { text.get(..19).unwrap_or(text) }

	pub fn read(text: &str, zone: &TimeZoneId) -> Result<Timestamp> {
		ZonedTime::from_local(Self::local(text), zone.clone())?
			.at
			.xok()
	}

	pub fn write(time: Timestamp, zone: &TimeZoneId) -> Result<String> {
		let local = ZonedTime::new(time, zone.clone()).format_local()?;
		format!("{local}Z").xok()
	}

	/// `text` as much later as `until` is than `since`, all three as this
	/// writes them.
	fn shifted(text: &str, since: &str, until: &str) -> Result<String> {
		let utc = TimeZoneId::utc();
		let read = |text: &str| Self::read(text, &utc).map(|at| at.millis());
		let millis = read(text)? + read(until)? - read(since)?;
		Self::write(Timestamp::from_millis(millis), &utc)
	}
}

// ---- who signed in ----

#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub id: SmolStr,
	#[serde(default)]
	pub memberships: Vec<WireMembership>,
}

#[derive(Deserialize)]
pub(crate) struct WireMembership {
	#[serde(default)]
	pub name: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireOrganization {
	pub id: SmolStr,
	pub name: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireOrganizationZone {
	#[serde(default)]
	pub time_zone: Option<SmolStr>,
}

// ---- who and where ----

/// A [person](https://developer.employmenthero.com/api-references/employee/get-employees/v1.md),
/// of whose hundred fields these are all that is read.
#[derive(Deserialize)]
pub(crate) struct WireEmployee {
	id: SmolStr,
	#[serde(default)]
	full_name: Option<SmolStr>,
	#[serde(default)]
	known_as: Option<SmolStr>,
	#[serde(default)]
	status: SmolStr,
}

impl WireEmployee {
	/// Whether they work there: not one who left, nor one yet to begin.
	pub fn is_active(&self) -> bool { self.status == "active" }

	pub fn member(self) -> Result<StaffMember> {
		StaffMember {
			id: StaffId::parse(&self.id)?,
			name: self
				.full_name
				.or(self.known_as)
				.unwrap_or_else(|| self.id.clone()),
		}
		.xok()
	}
}

/// A [position](https://developer.employmenthero.com/api-references/position/get-positions/v1.md),
/// a title at one work site, which is what most organizations roster by.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePosition {
	pub id: SmolStr,
	#[serde(default)]
	pub hr_position_title: Option<WireNamed>,
	#[serde(default)]
	pub work_site: Option<WireNamed>,
	#[serde(default)]
	pub roster_positions: Vec<WireRosterPosition>,
}

/// Something with a name of its own, ie a
/// [cost centre](https://developer.employmenthero.com/api-references/cost-centre/get-cost-centres/v1.md).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
}

/// One person's place in a position.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRosterPosition {
	/// A number by one page of the reference and a uuid by another.
	pub id: Json,
	pub member_id: SmolStr,
}

/// Where a shift is.
#[derive(Debug, Clone)]
pub(crate) enum WirePlace {
	Position(WirePosition),
	/// Where the organization has no positions.
	CostCentre(WireNamed),
}

impl WirePlace {
	pub fn id(&self) -> &SmolStr {
		match self {
			Self::Position(held) => &held.id,
			Self::CostCentre(held) => &held.id,
		}
	}

	/// `organization` is where a cost centre is, which names no workplace.
	pub fn area(&self, organization: &SmolStr) -> Result<RosterArea> {
		let name = |held: &Option<WireNamed>| {
			held.as_ref().and_then(|held| held.name.clone())
		};
		let (area, workplace) = match self {
			Self::Position(held) => (
				name(&held.hr_position_title),
				name(&held.work_site).unwrap_or_default(),
			),
			Self::CostCentre(held) => (held.name.clone(), organization.clone()),
		};
		RosterArea {
			id: AreaId::parse(self.id())?,
			name: area.unwrap_or_else(|| self.id().clone()),
			workplace,
		}
		.xok()
	}

	/// The workplace a [`WorkplaceZone`] may name, by name and by id.
	pub fn workplace(&self) -> [Option<SmolStr>; 2] {
		let held = match self {
			Self::Position(held) => held.work_site.as_ref(),
			Self::CostCentre(held) => Some(held),
		};
		[
			held.and_then(|held| held.name.clone()),
			held.map(|held| held.id.clone()),
		]
	}

	/// The fields that say so of a shift.
	fn fields(&self) -> Result<serde_json::Map<String, Json>> {
		let mut fields = serde_json::Map::new();
		match self {
			Self::Position(held) => {
				let site = held.work_site.as_ref().ok_or_else(|| {
					bevyhow!("the position `{}` is at no work site", held.id)
				})?;
				fields.insert("work_site_id".into(), json!(site.id));
				fields.insert("position_id".into(), json!(held.id));
			}
			Self::CostCentre(held) => {
				fields.insert("location_id".into(), json!(held.id));
			}
		}
		fields.xok()
	}
}

// ---- shifts ----

/// A [shift](https://developer.employmenthero.com/api-references/rostered-shift/get-rostered-shift/v1.md).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireShift {
	pub id: SmolStr,
	pub start_time: String,
	pub end_time: String,
	#[serde(default)]
	pub status: SmolStr,
	#[serde(default)]
	pub notes: Option<String>,
	#[serde(default)]
	pub location_id: Option<SmolStr>,
	#[serde(default)]
	pub location_name: Option<SmolStr>,
	#[serde(default)]
	pub work_site_id: Option<SmolStr>,
	#[serde(default)]
	pub work_site_name: Option<SmolStr>,
	#[serde(default)]
	pub position_id: Option<SmolStr>,
	#[serde(default)]
	pub member_id: Option<SmolStr>,
	#[serde(default)]
	pub breaks: Vec<WireBreak>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBreak {
	start_time: String,
	end_time: String,
}

impl WireShift {
	/// What names a shift that is nowhere, which neither kind of organization
	/// is said to have.
	const NOWHERE: &'static str = "nowhere";

	/// The position or the cost centre it is at.
	pub fn area(&self) -> SmolStr {
		self.position_id
			.clone()
			.or_else(|| self.location_id.clone())
			.unwrap_or_else(|| Self::NOWHERE.into())
	}

	/// Its status, however its words are joined: the reference publishes
	/// `published` alone, and names the others in prose.
	pub fn state(&self) -> ShiftState {
		match self.status.to_lowercase().replace(['_', '-'], " ").as_str() {
			"draft" | "unpublished" => ShiftState::Draft,
			// staff have it, and are asked to say they will come
			"published" | "awaiting confirmation" => ShiftState::Published,
			_ => ShiftState::Unknown(self.status.clone()),
		}
	}

	/// `zone` is that of where it is.
	pub fn shift(&self, zone: &TimeZoneId) -> Result<Shift> {
		Shift {
			id: ShiftId::parse(&self.id)?,
			person: self
				.member_id
				.as_deref()
				.map(StaffId::parse)
				.transpose()?,
			area: AreaId::parse(&self.area())?,
			hours: TimeRange::new(
				WireTime::read(&self.start_time, zone)?,
				WireTime::read(&self.end_time, zone)?,
			)?,
			note: self.notes.clone().filter(|notes| !notes.is_empty()),
			state: self.state(),
		}
		.xok()
	}

	/// Whether it is what `asked` makes.
	pub fn is_as(&self, asked: &WireNewShift) -> bool {
		let is_same = |held: &str, asked: &str| {
			WireTime::local(held) == WireTime::local(asked)
		};
		is_same(&self.start_time, &asked.start)
			&& is_same(&self.end_time, &asked.end)
			&& self.area() == *asked.place.id()
			&& self.member_id == asked.person
			&& self.notes.as_deref().unwrap_or_default() == asked.notes
	}
}

/// A shift as it is written.
pub(crate) struct WireNewShift {
	start: String,
	end: String,
	place: WirePlace,
	person: Option<SmolStr>,
	notes: String,
}

impl WireNewShift {
	/// `new` at `place`, whose zone is `zone`.
	pub fn new(
		new: NewShift,
		place: WirePlace,
		zone: &TimeZoneId,
	) -> Result<Self> {
		Self {
			start: WireTime::write(new.hours.since, zone)?,
			end: WireTime::write(new.hours.until, zone)?,
			place,
			person: new.person.map(|person| person.as_str().into()),
			notes: new.note.unwrap_or_default(),
		}
		.xok()
	}

	/// The body of
	/// [Bulk Create Rostered Shifts](https://developer.employmenthero.com/api-references/rostered-shift/bulk-create-rostered-shifts/v1.md),
	/// one draft.
	pub fn draft(&self) -> Result<Json> {
		let mut body = self.place.fields()?;
		body.extend([
			("start_date_time".to_string(), json!(self.start)),
			("end_date_time".into(), json!(self.end)),
			("number_of_shifts".into(), json!(1)),
			("notes".into(), json!(self.notes)),
			("published".into(), json!(false)),
		]);
		if let Some(person) = &self.person {
			body.insert("member_ids".into(), json!([person]));
		}
		Json::Object(body).xok()
	}

	/// The body that makes `held` this, by
	/// [Update Rostered Shift](https://developer.employmenthero.com/api-references/rostered-shift/update-rostered-shift/v1.md).
	/// Its breaks move with its start, since one outside it is refused.
	pub fn change(&self, held: &WireShift) -> Result<Json> {
		let mut body = match self.place.id() == &held.area() {
			true => default(),
			false => match &self.place {
				WirePlace::Position(_) => self.place.fields()?,
				WirePlace::CostCentre(_) => {
					return Err(EmploymentHeroRoster::failure(
						"update shift",
						ApiFailureKind::Invalid,
						"it moves no shift to another cost centre: remove it \
						 and create one there",
					));
				}
			},
		};
		body.extend([
			("start_date_time".to_string(), json!(self.start)),
			("end_date_time".into(), json!(self.end)),
			("notes".into(), json!(self.notes)),
		]);
		if let Some(person) = &self.person
			&& held.member_id.as_ref() != Some(person)
		{
			body.insert("member_id".into(), json!(person));
		}
		let is_moved =
			WireTime::local(&held.start_time) != WireTime::local(&self.start);
		if is_moved && !held.breaks.is_empty() {
			let moved = |text: &str| {
				WireTime::shifted(text, &held.start_time, &self.start)
			};
			let breaks = held
				.breaks
				.iter()
				.map(|pause| {
					json!({
						"start_time": moved(&pause.start_time)?,
						"end_time": moved(&pause.end_time)?,
					})
					.xok()
				})
				.collect::<Result<Vec<_>>>()?;
			body.insert("breaks".into(), json!(breaks));
		}
		Json::Object(body).xok()
	}
}

/// Work done [in the background](https://developer.employmenthero.com/api-references/rostered-shift/get-rostered-shifts-bulk-create-status/v1.md).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireJob {
	/// `job_id` as it is begun.
	#[serde(alias = "job_id")]
	pub id: SmolStr,
	/// `not_started`, `in_progress`, `completed` or `failed`.
	pub status: SmolStr,
	pub job_errors: Vec<String>,
	pub blocked_count: usize,
	pub blocked_rule_name: Option<String>,
}

// ---- hours ----

/// A [timesheet](https://developer.employmenthero.com/api-references/timesheet-entry/get-organisation-timesheet-entries/v1.md).
/// Its times are true ones, each with its offset.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTimesheet {
	pub id: SmolStr,
	employee_id: SmolStr,
	date: String,
	#[serde(default)]
	start_time: Option<String>,
	#[serde(default)]
	end_time: Option<String>,
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	units: Option<f64>,
	#[serde(default)]
	break_units: Option<f64>,
	#[serde(default)]
	unit_type: SmolStr,
}

impl WireTimesheet {
	/// How long they were there, by the hours it was entered as.
	fn length(&self) -> Duration {
		let hours = match self.unit_type.as_str() {
			"hours" => {
				self.units.unwrap_or_default()
					+ self.break_units.unwrap_or_default()
			}
			// a count of something else
			_ => 0.,
		};
		Duration::from_secs_f64((hours * 60. * 60.).clamp(0., 86_400.))
	}

	/// One entered as so many hours of a day, with no times, is said to begin
	/// with that day in `zone`.
	pub fn timesheet(&self, zone: &TimeZoneId) -> Result<Timesheet> {
		let time = |text: &Option<String>| {
			text.as_deref()
				.map(|text| {
					Timestamp::parse_rfc3339(text)
						.ok_or_else(|| bevyhow!("`{text}` is no time"))
				})
				.transpose()
		};
		let since = match time(&self.start_time)? {
			Some(since) => since,
			None => {
				let day = self.date.get(..10).unwrap_or(&self.date);
				ZonedTime::start_of_day(Date::parse(day)?, zone.clone())?.at
			}
		};
		Timesheet {
			id: TimesheetId::parse(&self.id)?,
			person: StaffId::parse(&self.employee_id)?,
			since,
			until: match time(&self.end_time)? {
				Some(until) => until,
				None => since + self.length(),
			}
			.xsome(),
			state: match self.status.as_str() {
				"pending" => TimesheetState::Finished,
				"approved" => TimesheetState::Approved,
				_ => TimesheetState::Unknown(self.status.clone()),
			},
		}
		.xok()
	}
}

/// [Leave](https://developer.employmenthero.com/api-references/leave-request/get-leave-requests/v1.md),
/// and nothing of its kind or its reason.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireLeave {
	id: SmolStr,
	employee_id: SmolStr,
	start_date: String,
	#[serde(default)]
	end_date: Option<String>,
	#[serde(default)]
	is_open_ended: Option<bool>,
	#[serde(default)]
	status: SmolStr,
}

impl WireLeave {
	/// One with no end is said to last until `last`, the last day asked for.
	pub fn absence(&self, last: Date) -> Result<Absence> {
		let day = |text: &str| Date::parse(text.get(..10).unwrap_or(text));
		let first = day(&self.start_date)?;
		let end = match &self.end_date {
			Some(end) if self.is_open_ended != Some(true) => day(end)?,
			_ => last.max(first),
		};
		Absence {
			id: AbsenceId::parse(&self.id)?,
			person: StaffId::parse(&self.employee_id)?,
			days: DateRange::days(first, end)?,
			state: match self.status.to_lowercase().as_str() {
				"pending" => AbsenceState::Requested,
				"approved" => AbsenceState::Approved,
				"declined" => AbsenceState::Declined,
				_ => AbsenceState::Unknown(self.status.clone()),
			},
		}
		.xok()
	}
}
