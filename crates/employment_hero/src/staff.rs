//! [`StaffClient`] over an [`EmploymentHeroRoster`].
//!
//! Whose shifts, and of which hours exactly, is told apart here: how a listing
//! takes several ids is not documented, and whether it reads its own times by
//! the clock of the place or of UTC is said both ways.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

impl StaffProvider for EmploymentHeroRoster {
	fn lacks(&self, ability: StaffAbility) -> Option<&'static str> {
		match ability {
			StaffAbility::ApproveTimesheets | StaffAbility::Absences => None,
			StaffAbility::Unassign => Some(
				"a shift's `member_id` cannot be null, and one made in its \
				 place would be another shift: remove it and create an open one",
			),
			StaffAbility::RunningTimesheets => Some(
				"nothing it answers tells who is clocked on, their hours \
				 being entered as they clock off",
			),
			StaffAbility::Keyed => {
				Some("the job that makes a shift takes no key to know it by")
			}
		}
	}

	fn people(&self, page: Option<PageCursor>) -> Reply<Paged<StaffMember>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.page::<WireEmployee>("list people", "employees", &[], page)
				.await?;
			Paged {
				next: found.next,
				items: found
					.items
					.into_iter()
					.filter(WireEmployee::is_active)
					.map(WireEmployee::member)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn areas(&self) -> Reply<Vec<RosterArea>> {
		let this = self.clone();
		Box::pin(async move {
			let organization = this.organization.get().await?.name;
			this.places()
				.await?
				.iter()
				.map(|place| place.area(&organization))
				.collect()
		})
	}

	fn shifts(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Shift>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.page::<WireShift>(
					"list shifts",
					"rostered_shifts",
					&Self::overlapping(filter.range),
					page,
				)
				.await?;
			let mut items = Vec::new();
			for shift in found.items {
				let shift = this.placed(&shift).await?;
				let TimeRange { since, until } = shift.hours;
				if Self::overlaps(filter.range, since, until)
					&& (filter.people.is_empty()
						|| shift.person.as_ref().is_some_and(|person| {
							filter.people.contains(person)
						})) {
					items.push(shift);
				}
			}
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}

	fn shift(&self, shift: ShiftId) -> Reply<Option<Shift>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find(&shift).await? {
				Some(held) => this.placed(&held).await?.xsome().xok(),
				None => None.xok(),
			}
		})
	}

	/// By a job that names no shift it made, so its own is the one that is
	/// there after and was not before.
	fn create_shift(&self, new: NewShift, _: CallToken) -> Reply<Shift> {
		const ACTION: &str = "create shift";
		const LOOK: &str = "list the shifts of those hours";
		let this = self.clone();
		Box::pin(async move {
			// 1. what there is
			let range = new.hours;
			let place = this.place(ACTION, &new.area).await?;
			let zone = this.zone_of(&place.workplace().each_ref()).await?;
			let asked = WireNewShift::new(new, place, &zone)?;
			let _making = this.making.lock().await;
			let before = this.same_as(&asked, range).await?;
			// 2. one more, a draft
			this.job(ACTION, "bulk_create", &asked.draft()?, LOOK)
				.await?;
			// 3. which it is
			let unknown = |said: String| {
				Self::failure(
					ACTION,
					ApiFailureKind::OutcomeUnknown,
					format!("Employment Hero made it, and {said}: {LOOK}"),
				)
			};
			let mut made = this
				.same_as(&asked, range)
				.await
				.map_err(|err| unknown(err.to_string()))?
				.into_iter()
				.filter(|shift| !before.iter().any(|held| held.id == shift.id));
			match (made.next(), made.next()) {
				(Some(made), None) => this.placed(&made).await,
				(None, _) => Err(unknown("it is not listed yet".into())),
				(Some(_), Some(_)) => {
					Err(unknown("somebody made the same one just now".into()))
				}
			}
		})
	}

	fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift> {
		const ACTION: &str = "update shift";
		let this = self.clone();
		Box::pin(async move {
			// 1. as it stands
			let held = this.held(ACTION, &shift).await?;
			if new.person.is_none() && held.member_id.is_some() {
				let ability = StaffAbility::Unassign;
				return Err(Unsupported {
					product: this.id(),
					ability: format!("{ability:?}").into(),
					tried: this.lacks(ability).unwrap_or_default(),
				}
				.into());
			}
			let place = this.place(ACTION, &new.area).await?;
			let zone = this.zone_of(&place.workplace().each_ref()).await?;
			let body = WireNewShift::new(new, place, &zone)?.change(&held)?;
			// 2. as asked
			let path = this.path(&Self::shift_path(&shift)?).await?;
			let look = Resend::Once {
				look: "read the shift, or change it again",
			};
			let answer = this
				.api
				.send(ACTION, Request::patch(path).with_json_body(&body)?, look)
				.await?
				.json::<WireData<WireShift>>()?
				.data;
			this.placed(&answer).await
		})
	}

	/// One staff can see is hidden from them first, Employment Hero removing no
	/// other.
	fn remove_shift(&self, shift: ShiftId) -> Reply {
		const ACTION: &str = "remove shift";
		const LOOK: &str = "read the shift, or remove it again";
		let this = self.clone();
		Box::pin(async move {
			let Some(held) = this.find(&shift).await? else {
				return OK;
			};
			let ids = [shift.clone()];
			let mut done = OK;
			if held.state() == ShiftState::Published {
				done = this
					.job_of(ACTION, "bulk_unpublish", &ids, LOOK)
					.await
					.map(|_| ());
			}
			if done.is_ok() {
				done = this
					.job_of(ACTION, "bulk_destroy", &ids, LOOK)
					.await
					.map(|_| ());
			}
			match done {
				Ok(()) => OK,
				// somebody else may have, just now
				Err(err)
					if Self::refusal(&err) == Some(ApiFailureKind::Invalid) =>
				{
					match this.find(&shift).await? {
						None => OK,
						Some(_) => Err(err),
					}
				}
				Err(err) => Err(err),
			}
		})
	}

	/// Those staff can see already are left alone, so that nobody is told
	/// again.
	fn publish_shifts(
		&self,
		shifts: Vec<ShiftId>,
		_: CallToken,
	) -> Reply<Vec<Shift>> {
		const ACTION: &str = "publish shifts";
		const LOOK: &str =
			"read the shifts, one that is published being published already";
		let this = self.clone();
		Box::pin(async move {
			// 1. each must be there, so that none is told of the rest
			let mut hidden = Vec::new();
			for shift in &shifts {
				let held = this.held(ACTION, shift).await?;
				if held.state() != ShiftState::Published
					&& !hidden.contains(shift)
				{
					hidden.push(shift.clone());
				}
			}
			// 2. a job for so many of them
			for ids in hidden.chunks(Self::JOB) {
				let job =
					this.job_of(ACTION, "bulk_publish", ids, LOOK).await?;
				if job.blocked_count > 0 {
					let rule = job.blocked_rule_name.unwrap_or_default();
					return Err(Self::failure(
						ACTION,
						ApiFailureKind::Invalid,
						format!(
							"the rule `{rule}` keeps {} of them from staff, \
							 who may see the rest",
							job.blocked_count
						),
					));
				}
			}
			// 3. as they then are
			let mut shown = Vec::new();
			for shift in &shifts {
				let held = match this.held(ACTION, shift).await {
					Ok(held) => this.placed(&held).await,
					Err(err) => Err(err),
				};
				shown.push(held.map_err(|err| {
					Self::failure(
						ACTION,
						ApiFailureKind::OutcomeUnknown,
						format!("they are published, and {err}: {LOOK}"),
					)
				})?);
			}
			shown.xok()
		})
	}

	fn timesheets(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Timesheet>> {
		let this = self.clone();
		Box::pin(async move {
			let zone = this.zone().await?;
			let found = this
				.page::<WireTimesheet>(
					"list timesheets",
					"timesheet_entries",
					&Self::worked_within(filter.range, &zone)?,
					page,
				)
				.await?;
			let mut items = Vec::new();
			for sheet in found.items {
				let sheet = sheet.timesheet(&zone)?;
				let until = sheet.until.unwrap_or_else(Timestamp::now);
				if Self::overlaps(filter.range, sheet.since, until)
					&& (filter.people.is_empty()
						|| filter.people.contains(&sheet.person))
				{
					items.push(sheet);
				}
			}
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}

	fn clock_on(&self, person: StaffId, area: AreaId) -> Reply {
		const ACTION: &str = "clock on";
		let this = self.clone();
		Box::pin(async move {
			let place = this.place(ACTION, &area).await?;
			let details = match &place {
				WirePlace::Position(held) => {
					let id = held
						.roster_positions
						.iter()
						.find(|held| held.member_id == person.as_str())
						.map(|held| &held.id)
						.ok_or_else(|| {
							Self::failure(
								ACTION,
								ApiFailureKind::Invalid,
								format!(
									"`{person}` does not hold the position \
									 `{area}`"
								),
							)
						})?;
					json!({ "position_relation_id": id })
				}
				WirePlace::CostCentre(held) => {
					json!({ "location_id": held.id })
				}
			};
			let zone = this.zone_of(&place.workplace().each_ref()).await?;
			let body = json!({
				"device_timezone": zone.as_str(),
				"shift_details": details,
			});
			this.clock(ACTION, &person, "clock_in", body, true).await
		})
	}

	fn clock_off(&self, person: StaffId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let zone = this.zone().await?;
			let body = json!({ "device_timezone": zone.as_str() });
			this.clock("clock off", &person, "clock_out", body, false)
				.await
		})
	}

	/// One approved already is refused in the same words as one gone to
	/// payroll, and none is read by its id, so which it was is looked for among
	/// those of late.
	fn approve_timesheet(&self, timesheet: TimesheetId) -> Reply<Timesheet> {
		const ACTION: &str = "approve timesheet";
		let this = self.clone();
		Box::pin(async move {
			let zone = this.zone().await?;
			let id = WireId::path("timesheet", timesheet.as_str())?;
			let path = this
				.path(&format!("timesheet_entries/{id}/approve"))
				.await?;
			let look = Resend::Once {
				look: "list the timesheets, or approve it again",
			};
			let answer = this.api.send(ACTION, Request::post(path), look).await;
			match answer {
				Ok(answer) => Timesheet {
					state: TimesheetState::Approved,
					..answer
						.json::<WireData<WireTimesheet>>()?
						.data
						.timesheet(&zone)?
				}
				.xok(),
				Err(err)
					if Self::refusal(&err)
						== Some(ApiFailureKind::Conflict) =>
				{
					match this.recent_timesheet(id, &zone).await? {
						Some(sheet)
							if sheet.state == TimesheetState::Approved =>
						{
							sheet.xok()
						}
						Some(_) => Err(StaffError::Processed.into()),
						None => Err(err),
					}
				}
				Err(err) => Err(err),
			}
		})
	}

	/// Whether a listing's dates hold what overlaps them or what lies within is
	/// not documented, so a year more is asked for on either side.
	fn absences(
		&self,
		days: DateRange,
		people: Vec<StaffId>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Absence>> {
		const YEAR: i64 = 366;
		let this = self.clone();
		Box::pin(async move {
			let (first, last) = days.to_days()?;
			let found = this
				.page::<WireLeave>(
					"list absences",
					"leave_requests",
					&[
						("start_date", first.add_days(-YEAR).to_string()),
						("end_date", last.add_days(YEAR).to_string()),
					],
					page,
				)
				.await?;
			let mut items = Vec::new();
			for leave in found.items {
				let absence = leave.absence(last)?;
				let (begins, ends) = absence.days.to_days()?;
				if begins <= last
					&& ends >= first
					&& (people.is_empty() || people.contains(&absence.person))
				{
					items.push(absence);
				}
			}
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}
}

impl EmploymentHeroRoster {
	/// Everywhere a shift can be: each position, or each cost centre where the
	/// organization has none.
	async fn places(&self) -> Result<Vec<WirePlace>> {
		let positions = self
			.all::<WirePosition>("list positions", "positions", &[])
			.await?;
		match positions.is_empty() {
			false => positions.into_iter().map(WirePlace::Position).collect(),
			true => self
				.all::<WireNamed>("list cost centres", "cost_centres", &[])
				.await?
				.into_iter()
				.map(WirePlace::CostCentre)
				.collect::<Vec<_>>(),
		}
		.xok()
	}

	async fn place(&self, action: &str, area: &AreaId) -> Result<WirePlace> {
		self.places()
			.await?
			.into_iter()
			.find(|place| place.id() == area.as_str())
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no area `{area}`"),
				)
			})
	}

	fn overlaps(range: TimeRange, since: Timestamp, until: Timestamp) -> bool {
		since < range.until && until > range.since
	}

	/// The parameters listing every shift that overlaps `range`, and some that
	/// do not: a day more either side, further than any zone is from UTC. By
	/// [the reference](https://developer.employmenthero.com/api-references/rostered-shift/get-rostered-shifts/v1.md)
	/// a listing holds what began up to a day before it, and no shift is
	/// longer.
	pub fn overlapping(range: TimeRange) -> [(&'static str, String); 2] {
		[
			("from_date", (range.since - DAY).format_iso8601_secs()),
			("to_date", (range.until + DAY).format_iso8601_secs()),
		]
	}

	/// The same of timesheets, which are listed by the day they are entered
	/// for.
	fn worked_within(
		range: TimeRange,
		zone: &TimeZoneId,
	) -> Result<[(&'static str, String); 2]> {
		let day = |time: Timestamp| ZonedTime::new(time, zone.clone()).date();
		[
			("from_date", day(range.since)?.add_days(-1).to_string()),
			("to_date", day(range.until)?.add_days(1).to_string()),
		]
		.xok()
	}

	fn shift_path(shift: &ShiftId) -> Result<String> {
		let id = WireId::path("shift", shift.as_str())?;
		format!("rostered_shifts/{id}").xok()
	}

	/// The shift as Employment Hero has it, `None` for one that is gone or was
	/// never one of its own.
	async fn find(&self, shift: &ShiftId) -> Result<Option<WireShift>> {
		let Ok(path) = Self::shift_path(shift) else {
			return None.xok();
		};
		match self.read::<WireShift>("get shift", &path).await {
			Ok(held) => held.xsome().xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	async fn held(&self, action: &str, shift: &ShiftId) -> Result<WireShift> {
		self.find(shift).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no shift `{shift}`"),
			)
		})
	}

	/// `shift` in the time of where it is.
	async fn placed(&self, shift: &WireShift) -> Result<Shift> {
		let zone = self
			.zone_of(&[
				&shift.work_site_name,
				&shift.work_site_id,
				&shift.location_name,
				&shift.location_id,
			])
			.await?;
		shift.shift(&zone)
	}

	/// The shifts of `range` that are as `asked`.
	async fn same_as(
		&self,
		asked: &WireNewShift,
		range: TimeRange,
	) -> Result<Vec<WireShift>> {
		self.all::<WireShift>(
			"list shifts",
			"rostered_shifts",
			&Self::overlapping(range),
		)
		.await?
		.into_iter()
		.filter(|shift| shift.is_as(asked))
		.collect::<Vec<_>>()
		.xok()
	}

	/// Begin or end somebody's day. How doing either twice is refused is not
	/// documented, so it is known by the status everything else here done twice
	/// answers.
	async fn clock(
		&self,
		action: &'static str,
		person: &StaffId,
		act: &str,
		body: serde_json::Value,
		on: bool,
	) -> Result {
		let id = WireId::path("person", person.as_str())?;
		let path = self.path(&format!("employees/{id}/{act}")).await?;
		let look = Resend::Once {
			look: "ask them, or look in Employment Hero, since it tells \
			       nothing here of who is clocked on",
		};
		let request = Request::post(path).with_json_body(&body)?;
		match self.api.send(action, request, look).await {
			Ok(_) => OK,
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::Conflict) =>
			{
				Err(StaffError::AlreadyClocked { on }.into())
			}
			Err(err) => Err(err),
		}
	}

	/// The timesheet `id`, if it is of the last months.
	async fn recent_timesheet(
		&self,
		id: &str,
		zone: &TimeZoneId,
	) -> Result<Option<Timesheet>> {
		const DAYS: u32 = 120;
		let now = Timestamp::now();
		let range = TimeRange::new(now - DAY * DAYS, now)?;
		let params = Self::worked_within(range, zone)?;
		self.all::<WireTimesheet>(
			"list timesheets",
			"timesheet_entries",
			&params,
		)
		.await?
		.into_iter()
		.find(|sheet| sheet.id == id)
		.map(|sheet| sheet.timesheet(zone))
		.transpose()
	}
}
