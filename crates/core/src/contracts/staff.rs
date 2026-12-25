//! 20. Staff: the roster of one business.
//!
//! Pay, tax and bank numbers, superannuation, the kind and reason of leave,
//! birth dates, addresses and phones are in no type here, and belong in no wire
//! type nor verb of an adapter: what is refused is not parsed.
use crate::prelude::*;
use beet::prelude::*;

/// The roster of one business. Holds nothing of pay, tax or health.
pub trait StaffProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: StaffAbility) -> Option<&'static str>;

	fn people(&self, page: Option<PageCursor>) -> Reply<Paged<StaffMember>>;
	fn areas(&self) -> Reply<Vec<RosterArea>>;
	/// Whatever overlaps the filter's range, drafts included, so a night shift
	/// is in both its days.
	fn shifts(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Shift>>;
	/// `None` where it is gone, which a receipt is answered by.
	fn shift(&self, shift: ShiftId) -> Reply<Option<Shift>>;
	/// Staff cannot see it until it is published.
	fn create_shift(&self, new: NewShift, token: CallToken) -> Reply<Shift>;
	/// Staff may see a published one change at once. One somebody has is left
	/// open only by [`StaffAbility::Unassign`].
	fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift>;
	/// Off the roster, as one already gone is.
	fn remove_shift(&self, shift: ShiftId) -> Reply;
	/// Staff may be told by SMS, email or push.
	fn publish_shifts(
		&self,
		shifts: Vec<ShiftId>,
		token: CallToken,
	) -> Reply<Vec<Shift>>;
	/// Whatever overlaps the filter's range, one still running being worked
	/// until now, by [`StaffAbility::RunningTimesheets`].
	fn timesheets(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Timesheet>>;
	/// [`StaffError::AlreadyClocked`] for somebody working already.
	fn clock_on(&self, person: StaffId, area: AreaId) -> Reply;
	/// [`StaffError::AlreadyClocked`] for somebody who is not.
	fn clock_off(&self, person: StaffId) -> Reply;

	// by ability

	/// Accept the hours, which pay is worked out from, and approve no pay.
	/// [`StaffError::Processed`] where they have gone to payroll.
	fn approve_timesheet(&self, _timesheet: TimesheetId) -> Reply<Timesheet> {
		Unsupported::reply(self, StaffAbility::ApproveTimesheets)
	}
	/// Who is away, never why. Everyone when `people` is empty.
	fn absences(
		&self,
		_days: DateRange,
		_people: Vec<StaffId>,
		_page: Option<PageCursor>,
	) -> Reply<Paged<Absence>> {
		Unsupported::reply(self, StaffAbility::Absences)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum StaffAbility {
	ApproveTimesheets,
	Absences,
	/// Take somebody off a shift and leave it open.
	Unassign,
	/// List the hours somebody clocked on for before they clock off.
	RunningTimesheets,
	/// The vendor itself honors the token of a create.
	Keyed,
}

vendor_ids! {
	pub struct StaffId;
	/// An area, a position or a location.
	pub struct AreaId;
	pub struct ShiftId;
	pub struct TimesheetId;
	pub struct AbsenceId;
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct StaffMember {
	pub id: StaffId,
	pub name: SmolStr,
}

/// `Kitchen` at `Crown Street`.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct RosterArea {
	pub id: AreaId,
	pub name: SmolStr,
	pub workplace: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Shift {
	pub id: ShiftId,
	/// `None` for an open shift.
	pub person: Option<StaffId>,
	pub area: AreaId,
	pub hours: TimeRange,
	pub note: Option<String>,
	pub state: ShiftState,
}

/// `Edited` since staff last saw it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum ShiftState {
	Draft,
	Published,
	Edited,
	Unknown(SmolStr),
}

/// Less than 24 hours long.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct NewShift {
	pub person: Option<StaffId>,
	pub area: AreaId,
	pub hours: TimeRange,
	pub note: Option<String>,
}

impl NewShift {
	/// Refuse hours no shift has.
	fn check(&self) -> Result {
		let millis = self.hours.until.millis() - self.hours.since.millis();
		if millis <= 0 || millis >= 24 * 60 * 60 * 1000 {
			bevybail!(
				"a shift ends after it starts and is less than 24 hours long"
			);
		}
		OK
	}
}

/// Required, since a product's own default hides next week. Everyone when
/// `people` is empty.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct RosterFilter {
	pub range: TimeRange,
	#[serde(default)]
	pub people: Vec<StaffId>,
}

/// `until` is `None` while they are still working.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Timesheet {
	pub id: TimesheetId,
	pub person: StaffId,
	#[serde(with = "timestamp_iso8601")]
	pub since: Timestamp,
	#[serde(
		default,
		skip_serializing_if = "Option::is_none",
		with = "timestamp_iso8601::option"
	)]
	pub until: Option<Timestamp>,
	pub state: TimesheetState,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum TimesheetState {
	Running,
	Finished,
	Approved,
	Unknown(SmolStr),
}

/// Its kind and reason are never read, since either can be health information.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Absence {
	pub id: AbsenceId,
	pub person: StaffId,
	pub days: DateRange,
	pub state: AbsenceState,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum AbsenceState {
	Requested,
	Approved,
	Declined,
	Canceled,
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum StaffError {
	#[error("they are already clocked {}", if *on { "on" } else { "off" })]
	AlreadyClocked { on: bool },
	/// The hours have gone to payroll.
	#[error("the hours have already gone to payroll")]
	Processed,
}

contract_handle! {
	/// The roster of one business.
	pub struct StaffClient(StaffProvider, StaffAbility);
	fn people(page: Option<PageCursor>) -> Paged<StaffMember>;
	fn areas() -> Vec<RosterArea>;
	fn shifts(filter: RosterFilter, page: Option<PageCursor>) -> Paged<Shift>;
	fn shift(shift: ShiftId) -> Option<Shift>;
	fn remove_shift(shift: ShiftId) -> ();
	fn timesheets(filter: RosterFilter, page: Option<PageCursor>) -> Paged<Timesheet>;
	fn clock_on(person: StaffId, area: AreaId) -> ();
	fn clock_off(person: StaffId) -> ();
	fn approve_timesheet(timesheet: TimesheetId) -> Timesheet, needs ApproveTimesheets;
	fn absences(days: DateRange, people: Vec<StaffId>, page: Option<PageCursor>) -> Paged<Absence>, needs Absences;
}

impl StaffClient {
	/// [`StaffProvider::create_shift`], once for each token.
	pub fn create_shift(
		&self,
		new: NewShift,
		token: CallToken,
	) -> Reply<Shift> {
		if let Err(err) = new.check() {
			return Box::pin(async move { Err(err) });
		}
		let provider = self.provider.clone();
		let reader = self.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"staff/create-shift",
			token,
			new.clone(),
			move |token| provider.create_shift(new, token),
			|shift: &Shift| vec![shift.id.as_str().into()],
			move |ids| {
				Box::pin(async move {
					reader.read_again(ids).await?.pop().ok_or_else(|| {
						bevyhow!("the shift's receipt holds no id")
					})
				})
			},
		)
	}

	/// [`StaffProvider::update_shift`].
	pub fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift> {
		match new.check() {
			Ok(()) => self.provider.update_shift(shift, new),
			Err(err) => Box::pin(async move { Err(err) }),
		}
	}

	/// [`StaffProvider::publish_shifts`], once for each token.
	pub fn publish_shifts(
		&self,
		shifts: Vec<ShiftId>,
		token: CallToken,
	) -> Reply<Vec<Shift>> {
		let provider = self.provider.clone();
		let reader = self.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"staff/publish-shifts",
			token,
			shifts.clone(),
			move |token| provider.publish_shifts(shifts, token),
			|shifts: &Vec<Shift>| {
				shifts
					.iter()
					.map(|shift| shift.id.as_str().into())
					.collect()
			},
			move |ids| Box::pin(async move { reader.read_again(ids).await }),
		)
	}

	/// The shifts a receipt names, as they now stand.
	async fn read_again(&self, ids: Vec<SmolStr>) -> Result<Vec<Shift>> {
		let mut shifts = Vec::new();
		for id in ids {
			let shift = self
				.provider
				.shift(ShiftId::parse(&id)?)
				.await?
				.ok_or_else(|| {
					bevyhow!("shift `{id}` was written and is no longer there")
				})?;
			shifts.push(shift);
		}
		shifts.xok()
	}
}

// ---- verbs ----

impl Contract for StaffClient {
	const PREFIX: &'static str = "staff";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<StaffPeople>("staff/people"),
			Verb::read::<StaffAreas>("staff/areas"),
			Verb::read::<StaffShifts>("staff/shifts"),
			Verb::read::<StaffTimesheets>("staff/timesheets"),
			Verb::read::<StaffAbsences>("staff/absences"),
			Verb::write::<StaffCreateShift>("staff/create-shift"),
			Verb::shared::<StaffUpdateShift>("staff/update-shift")
				.shows(describe_updated_shift),
			Verb::shared::<StaffRemoveShift>("staff/remove-shift")
				.shows(describe_removed_shift),
			Verb::shared::<StaffPublishShifts>("staff/publish-shifts")
				.shows(describe_published_shifts),
			Verb::shared::<StaffClockOn>("staff/clock-on")
				.shows(describe_clocked),
			Verb::shared::<StaffClockOff>("staff/clock-off")
				.shows(describe_clocked),
			Verb::shared::<StaffApproveTimesheet>("staff/approve-timesheet")
				.and(VerbLabel::Permanent),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// Who works here, by name.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffPeople(
	/// Where the last page left off.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let people = StaffClient::of(&cx.caller)
		.await?
		.people(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &people)
}

/// Where people are rostered.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffAreas(cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
	let areas = StaffClient::of(&cx.caller).await?.areas().await?;
	MediaBytes::serialize(MediaType::Json, &areas)
}

/// What [`StaffShifts`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffShiftsInput {
	pub filter: RosterFilter,
	/// Where the last page left off.
	#[serde(default)]
	pub page: Option<PageCursor>,
}

/// The shifts of some hours, drafts included.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffShifts(
	cx: ActionContext<StaffShiftsInput>,
) -> Result<MediaBytes> {
	let shifts = StaffClient::of(&cx.caller)
		.await?
		.shifts(cx.input.filter, cx.input.page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &shifts)
}

/// What [`StaffTimesheets`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffTimesheetsInput {
	pub filter: RosterFilter,
	/// Where the last page left off.
	#[serde(default)]
	pub page: Option<PageCursor>,
}

/// The hours people worked.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffTimesheets(
	cx: ActionContext<StaffTimesheetsInput>,
) -> Result<MediaBytes> {
	let timesheets = StaffClient::of(&cx.caller)
		.await?
		.timesheets(cx.input.filter, cx.input.page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &timesheets)
}

/// What [`StaffAbsences`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffAbsencesInput {
	pub days: DateRange,
	/// Everyone where left out.
	#[serde(default)]
	pub people: Vec<StaffId>,
	/// Where the last page left off.
	#[serde(default)]
	pub page: Option<PageCursor>,
}

/// Who is away, never why.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffAbsences(
	cx: ActionContext<StaffAbsencesInput>,
) -> Result<MediaBytes> {
	let absences = StaffClient::of(&cx.caller)
		.await?
		.absences(cx.input.days, cx.input.people, cx.input.page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &absences)
}

/// What [`StaffCreateShift`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffCreateShiftInput {
	pub new: NewShift,
	/// Names this act, so asking again writes one shift. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Write a shift, which staff cannot see until it is published.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffCreateShift(
	cx: ActionContext<StaffCreateShiftInput>,
) -> Result<MediaBytes> {
	let staff = StaffClient::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let shift = staff.create_shift(cx.input.new, token).await?;
	MediaBytes::serialize(MediaType::Json, &shift)
}

/// What [`StaffUpdateShift`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffUpdateShiftInput {
	pub shift: ShiftId,
	/// The whole of what it becomes.
	pub new: NewShift,
}

/// Change a shift, which its person may see at once.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffUpdateShift(
	cx: ActionContext<StaffUpdateShiftInput>,
) -> Result<MediaBytes> {
	let shift = StaffClient::of(&cx.caller)
		.await?
		.update_shift(cx.input.shift, cx.input.new)
		.await?;
	MediaBytes::serialize(MediaType::Json, &shift)
}

/// Take a shift off the roster.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffRemoveShift(
	/// The shift's id.
	#[param(path)]
	shift: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let shift = ShiftId::parse(&shift)?;
	StaffClient::of(&cx.caller)
		.await?
		.remove_shift(shift.clone())
		.await?;
	MediaBytes::serialize(MediaType::Json, &shift)
}

/// What [`StaffPublishShifts`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffPublishShiftsInput {
	pub shifts: Vec<ShiftId>,
	/// Names this act, so asking again tells nobody twice. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Show shifts to the people working them, who may be told by SMS, email or
/// push.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffPublishShifts(
	cx: ActionContext<StaffPublishShiftsInput>,
) -> Result<MediaBytes> {
	let staff = StaffClient::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let shifts = staff.publish_shifts(cx.input.shifts, token).await?;
	MediaBytes::serialize(MediaType::Json, &shifts)
}

/// Start somebody's working day.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffClockOn(
	/// The person's id.
	#[param(path)]
	person: SmolStr,
	/// The id of the area they work in.
	#[param(path)]
	area: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let person = StaffId::parse(&person)?;
	StaffClient::of(&cx.caller)
		.await?
		.clock_on(person.clone(), AreaId::parse(&area)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &person)
}

/// End somebody's working day.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffClockOff(
	/// The person's id.
	#[param(path)]
	person: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let person = StaffId::parse(&person)?;
	StaffClient::of(&cx.caller)
		.await?
		.clock_off(person.clone())
		.await?;
	MediaBytes::serialize(MediaType::Json, &person)
}

/// Accept somebody's hours, which their pay is worked out from.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaffApproveTimesheet(
	/// The timesheet's id.
	#[param(path)]
	timesheet: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let timesheet = StaffClient::of(&cx.caller)
		.await?
		.approve_timesheet(TimesheetId::parse(&timesheet)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &timesheet)
}

/// The shift a call would change, and what it would become, for whoever is
/// asked to consent to it.
async fn describe_updated_shift(cx: ActionContext<Request>) -> Result<String> {
	let StaffUpdateShiftInput { shift, new } =
		cx.input.body.into_json().await?;
	let names = StaffNames::read(&cx.caller).await?;
	let now = names.shift(shift).await?;
	let new = names.hours(new.person.as_ref(), &new.area, &new.hours);
	format!("{now}, becoming {new}").xok()
}

/// Whose shift a call would remove, where and when.
async fn describe_removed_shift(cx: ActionContext<Request>) -> Result<String> {
	let shift = ShiftId::parse(&Verb::argument(&cx.input, "shift")?)?;
	StaffNames::read(&cx.caller).await?.shift(shift).await
}

/// Each shift a call would show to the person working it.
async fn describe_published_shifts(
	cx: ActionContext<Request>,
) -> Result<String> {
	let input = cx.input.body.into_json::<StaffPublishShiftsInput>().await?;
	let names = StaffNames::read(&cx.caller).await?;
	let mut shifts = Vec::with_capacity(input.shifts.len());
	for shift in input.shifts {
		shifts.push(names.shift(shift).await?);
	}
	shifts.join(", ").xok()
}

/// Whom a call would clock on or off, and where it says so.
async fn describe_clocked(cx: ActionContext<Request>) -> Result<String> {
	let person = StaffId::parse(&Verb::argument(&cx.input, "person")?)?;
	let area = Verb::find_argument(&cx.input, "area")?
		.map(|area| AreaId::parse(&area))
		.transpose()?;
	let names = StaffNames::read(&cx.caller).await?;
	match area {
		Some(area) => {
			format!("{} in {}", names.person(&person), names.area(&area))
		}
		None => names.person(&person),
	}
	.xok()
}

/// Everybody and everywhere on a roster, to call a shift's ids by name. One
/// the product does not list is called by its id.
struct StaffNames {
	staff: StaffClient,
	people: Vec<StaffMember>,
	areas: Vec<RosterArea>,
}

impl StaffNames {
	async fn read(caller: &AsyncEntity) -> Result<Self> {
		let staff = StaffClient::of(caller).await?;
		let mut people = Vec::new();
		let mut page = None;
		loop {
			let listed = staff.people(page).await?;
			people.extend(listed.items);
			page = listed.next;
			if page.is_none() {
				break;
			}
		}
		let areas = staff.areas().await?;
		Self {
			staff,
			people,
			areas,
		}
		.xok()
	}

	fn person(&self, id: &StaffId) -> String {
		match self.people.iter().find(|person| person.id == *id) {
			Some(person) => person.name.to_string(),
			None => format!("the person of id `{id}`"),
		}
	}

	fn area(&self, id: &AreaId) -> String {
		match self.areas.iter().find(|area| area.id == *id) {
			Some(area) => format!("{} at {}", area.name, area.workplace),
			None => format!("the area of id `{id}`"),
		}
	}

	fn hours(
		&self,
		person: Option<&StaffId>,
		area: &AreaId,
		hours: &TimeRange,
	) -> String {
		format!(
			"{} in {}, {} to {}",
			person.map_or_else(|| "nobody yet".into(), |id| self.person(id)),
			self.area(area),
			hours.since.format_iso8601_mins(),
			hours.until.format_iso8601_mins()
		)
	}

	/// The shift as it now stands.
	async fn shift(&self, id: ShiftId) -> Result<String> {
		let shift = self
			.staff
			.shift(id.clone())
			.await?
			.ok_or_else(|| bevyhow!("there is no shift `{id}`"))?;
		self.hours(shift.person.as_ref(), &shift.area, &shift.hours)
			.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A shift of `hours`, refused where nobody works that.
	fn check(hours: i64) -> Result {
		let since = Timestamp::from_secs(1_800_000_000);
		NewShift {
			person: None,
			area: AreaId::parse("kitchen").unwrap(),
			hours: TimeRange {
				since,
				until: Timestamp::from_secs(since.secs() + hours * 3600),
			},
			note: None,
		}
		.check()
	}

	#[beet::test]
	fn refuses_impossible_hours() {
		check(8).unwrap();
		check(0).unwrap_err();
		check(-1).unwrap_err();
		check(24).unwrap_err();
	}
}
