//! [`StaffClient`] over a [`DeputyBusiness`].
//!
//! Reads that narrow a table ask the first version of the API, whose search
//! says exactly what overlaps what and of whom. Whatever is written goes to the
//! second, which answers what it wrote.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl StaffProvider for DeputyBusiness {
	fn lacks(&self, ability: StaffAbility) -> Option<&'static str> {
		match ability {
			StaffAbility::Keyed => {
				Some("no call that makes a shift takes a key to know it by")
			}
			StaffAbility::ApproveTimesheets
			| StaffAbility::Absences
			| StaffAbility::Unassign
			| StaffAbility::RunningTimesheets => None,
		}
	}

	fn people(&self, page: Option<PageCursor>) -> Reply<Paged<StaffMember>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get("management/v2/employees")
				.with_param("fieldMask", WirePerson::FIELDS);
			let answer = this
				.read::<WirePage<WireEmployee>>(
					"list people",
					WirePage::<WireEmployee>::request(request, page.as_ref()),
				)
				.await?;
			Paged {
				next: answer.next(),
				items: answer
					.data
					.into_iter()
					.map(|held| held.data)
					.filter(|person| person.active)
					.map(WirePerson::member)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn areas(&self) -> Reply<Vec<RosterArea>> {
		let this = self.clone();
		Box::pin(async move {
			let active = |path: &'static str| {
				move || Request::get(path).with_param("filters[]", "isActive:1")
			};
			let locations = this
				.all::<WireLocation>(
					"list locations",
					active("management/v2/locations"),
				)
				.await?;
			// those removed are listed too, unless left out
			let areas = active("management/v2/areas");
			this.all::<WireArea>("list areas", move || {
				areas().with_param("excludeSoft", "1")
			})
				.await?
				.into_iter()
				// one of a location put away is no place to work
				.filter_map(|area| {
					let location = locations.iter().find(|location| {
						area.location_id.as_ref() == Some(&location.id)
					})?;
					Some((area, location.name.clone()))
				})
				.map(|(area, workplace)| {
					RosterArea {
						id: AreaId::parse(area.id.as_str())?,
						name: area.name,
						workplace,
					}
					.xok()
				})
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
			let search = WireSearch::default()
				.and("StartTime", "lt", filter.range.until.secs())
				.and("EndTime", "gt", filter.range.since.secs())
				.of(&filter.people)?;
			let found = this
				.search::<WireRoster>(
					"list shifts",
					"Roster",
					&search,
					page.as_ref(),
				)
				.await?;
			Paged {
				next: found.next,
				items: found
					.items
					.into_iter()
					.map(WireRoster::shift)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn shift(&self, shift: ShiftId) -> Reply<Option<Shift>> {
		let this = self.clone();
		Box::pin(async move {
			// one of another product's making is none of Deputy's
			let Ok(id) = WireId::number("shift", shift.as_str()) else {
				return None.xok();
			};
			let request = Request::get(format!("v1/resource/Roster/{id}"));
			match this.read::<WireRoster>("get shift", request).await {
				Ok(held) => held.shift()?.xsome().xok(),
				Err(err)
					if DeputyError::kind(&err)
						== Some(ApiFailureKind::NotFound) =>
				{
					None.xok()
				}
				Err(err) => Err(err),
			}
		})
	}

	/// Its checks of hours, breaks and training are never overridden.
	fn create_shift(&self, new: NewShift, _: CallToken) -> Reply<Shift> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::post("management/v2/shifts")
				.with_json_body(&json!({ "shift": WireShift::draft(&new)? }))?;
			let look = Resend::Once {
				look: "list the shifts of those hours",
			};
			this.api
				.send("create shift", request, look)
				.await?
				.json::<WireOne<WireShift>>()?
				.data
				.shift()
		})
	}

	fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift> {
		let this = self.clone();
		Box::pin(async move {
			let id = WireId::number("shift", shift.as_str())?;
			let path = format!("management/v2/shifts/{id}");
			let held = this
				.read::<WireOne<WireShift>>(
					"get shift",
					Request::get(path.as_str()),
				)
				.await?
				.data;
			let request = Request::put(path.as_str())
				.with_json_body(&json!({ "shift": held.change(&new)? }))?;
			let look = Resend::Once {
				look: "read the shift, or change it again",
			};
			this.api
				.send("update shift", request, look)
				.await?
				.json::<WireOne<WireShift>>()?
				.data
				.shift()
		})
	}

	fn remove_shift(&self, shift: ShiftId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let id = WireId::number("shift", shift.as_str())?;
			let request = Request::delete(format!("management/v2/shifts/{id}"));
			match this.api.send("remove shift", request, Resend::Safe).await {
				Err(err)
					if DeputyError::kind(&err)
						!= Some(ApiFailureKind::NotFound) =>
				{
					Err(err)
				}
				_ => OK,
			}
		})
	}

	/// By email and push. An SMS is a cost to the business.
	fn publish_shifts(
		&self,
		shifts: Vec<ShiftId>,
		_: CallToken,
	) -> Reply<Vec<Shift>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. each must be there, so that none is told of the rest
			let ids =
				WireId::numbers("shift", shifts.iter().map(ShiftId::as_str))?;
			this.each_shift(&shifts, &ids).await?;
			// 2. asked for, which is not yet done
			let request = Request::post("management/v2/shifts:publish")
				.with_json_body(&json!({
					"shiftIds": ids,
					"notificationMode": "PUBLISH_NOTIFICATION_EMAIL_PUSH",
					// else every location's shifts may be published with these
					"isAllLocationsMode": false,
					"force": false,
				}))?;
			let look = Resend::Once {
				look: "read the shifts, since publishing again tells staff \
				       again",
			};
			this.api.send("publish shifts", request, look).await?;
			// 3. until it is
			this.published(&shifts, &ids).await
		})
	}

	fn timesheets(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Timesheet>> {
		let this = self.clone();
		Box::pin(async move {
			let mut sheets = Vec::new();
			// 1. those still running, first, no end being documented of one
			if page.is_none() && filter.range.since < Timestamp::now() {
				let search = WireSearch::default()
					.and("StartTime", "lt", filter.range.until.secs())
					.of(&filter.people)?;
				sheets = this.running(search).await?;
			}
			// 2. and a page of those finished
			let search = WireSearch::default()
				.and("StartTime", "lt", filter.range.until.secs())
				.and("EndTime", "gt", filter.range.since.secs())
				.of(&filter.people)?;
			let found = this
				.search::<WireTimesheet>(
					"list timesheets",
					"Timesheet",
					&search,
					page.as_ref(),
				)
				.await?;
			sheets.extend(
				found.items.into_iter().filter(|sheet| !sheet.is_running()),
			);
			Paged {
				next: found.next,
				items: sheets
					.into_iter()
					.filter(WireTimesheet::is_worked)
					.map(WireTimesheet::timesheet)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn clock_on(&self, person: StaffId, area: AreaId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let already = || StaffError::AlreadyClocked { on: true };
			let body = json!({
				"employeeId": WireId::number("employee", person.as_str())?,
				"areaId": WireId::number("area", area.as_str())?,
			});
			if this.running_of(&person).await?.is_some() {
				return Err(already().into());
			}
			let request = Request::post("management/v2/timesheets:start")
				.with_json_body(&body)?;
			let look = Resend::Once {
				look: "list the timesheets of today",
			};
			match this.api.send("clock on", request, look).await {
				// somebody else clocked them on just now
				Err(err)
					if DeputyError::kind(&err)
						== Some(ApiFailureKind::Conflict) =>
				{
					Err(already().into())
				}
				Err(err) => Err(err),
				Ok(_) => OK,
			}
		})
	}

	fn clock_off(&self, person: StaffId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let Some(running) = this.running_of(&person).await? else {
				return Err(StaffError::AlreadyClocked { on: false }.into());
			};
			let path =
				format!("management/v2/timesheets/{}:end", running.id.as_str());
			let look = Resend::Once {
				look: "list the timesheets of today",
			};
			this.api
				.send(
					"clock off",
					Request::post(path).with_json_body(&json!({}))?,
					look,
				)
				.await?;
			OK
		})
	}

	/// Its time alone, which Deputy tells apart from its pay.
	fn approve_timesheet(&self, timesheet: TimesheetId) -> Reply<Timesheet> {
		const ACTION: &str = "approve timesheet";
		let this = self.clone();
		Box::pin(async move {
			// 1. as it stands
			let id = WireId::number("timesheet", timesheet.as_str())?;
			let request = Request::get(format!("v1/resource/Timesheet/{id}"));
			let held =
				this.read::<WireTimesheet>("get timesheet", request).await?;
			let (is_running, is_processed) =
				(held.is_running(), held.is_processed());
			let sheet = held.timesheet()?;
			if sheet.state == TimesheetState::Approved {
				return sheet.xok();
			}
			if is_processed {
				return Err(StaffError::Processed.into());
			}
			if is_running {
				return Err(DeputyError::new(
					ACTION,
					ApiFailureKind::Invalid,
					"they are still working: clock them off first",
				));
			}
			// 2. approved
			let path = format!("tsa/v2/timesheets/{id}:approve-time-sync");
			let look = Resend::Once {
				look: "list the timesheets, or approve it again",
			};
			let answer = this
				.api
				.send(
					ACTION,
					Request::post(path).with_json_body(&json!({}))?,
					look,
				)
				.await?
				.json::<WireApproved>()?;
			match answer.processed_timesheet.time_approved {
				true => Timesheet {
					state: TimesheetState::Approved,
					..sheet
				}
				.xok(),
				false => Err(DeputyError::new(
					ACTION,
					ApiFailureKind::Invalid,
					"Deputy did not approve it",
				)),
			}
		})
	}

	fn absences(
		&self,
		days: DateRange,
		people: Vec<StaffId>,
		page: Option<PageCursor>,
	) -> Reply<Paged<Absence>> {
		let this = self.clone();
		Box::pin(async move {
			let (first, last) = days.to_days()?;
			let search = WireSearch::default()
				.and("DateStart", "le", last.to_string())
				.and("DateEnd", "ge", first.to_string())
				.of(&people)?;
			let found = this
				.search::<WireLeave>(
					"list absences",
					"Leave",
					&search,
					page.as_ref(),
				)
				.await?;
			Paged {
				next: found.next,
				items: found
					.items
					.into_iter()
					.map(WireLeave::absence)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}
}

impl DeputyBusiness {
	/// Each shift of `shifts` as it stands, in their order, `ids` being their
	/// numbers.
	async fn each_shift(
		&self,
		shifts: &[ShiftId],
		ids: &[i64],
	) -> Result<Vec<Shift>> {
		const ACTION: &str = "read shifts";
		let mut held = Vec::new();
		for ids in ids.chunks(WireSearch::PAGE) {
			let search = WireSearch::default().and("Id", "in", ids.to_vec());
			let found = self
				.search::<WireRoster>(ACTION, "Roster", &search, None)
				.await?
				.items;
			for shift in found {
				held.push(shift.shift()?);
			}
		}
		shifts
			.iter()
			.map(|id| {
				held.iter()
					.find(|shift| shift.id == *id)
					.cloned()
					.ok_or_else(|| {
						DeputyError::new(
							ACTION,
							ApiFailureKind::NotFound,
							format!("there is no shift `{id}`"),
						)
					})
			})
			.collect()
	}

	/// `shifts` once each of them is published, which Deputy does a moment
	/// after it is asked.
	async fn published(
		&self,
		shifts: &[ShiftId],
		ids: &[i64],
	) -> Result<Vec<Shift>> {
		/// How long after each look to look again.
		const WAITS: [u64; 6] = [0, 1, 2, 4, 8, 15];
		let mut said = "they do not read as published yet".to_string();
		for wait in WAITS {
			Self::wait(Duration::from_secs(wait)).await;
			match self.each_shift(shifts, ids).await {
				Ok(held)
					if held
						.iter()
						.all(|shift| shift.state == ShiftState::Published) =>
				{
					return held.xok();
				}
				Ok(_) => {}
				Err(err) => {
					said = err.to_string();
					break;
				}
			}
		}
		Err(DeputyError::new(
			"publish shifts",
			ApiFailureKind::OutcomeUnknown,
			format!(
				"Deputy took them, and {said}: read the shifts, since \
				 publishing again tells staff again"
			),
		))
	}

	/// Sleep for `wait`, the future `Send` on every target: a js timer is
	/// polled only on the thread that made it.
	async fn wait(wait: Duration) {
		if wait.is_zero() {
			return;
		}
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(wait)).await;
			} else {
				time_ext::sleep(wait).await;
			}
		}
	}

	/// The timesheets `search` finds that are still running, which are never
	/// more than there are people.
	async fn running(&self, search: WireSearch) -> Result<Vec<WireTimesheet>> {
		let search = search.and("IsInProgress", "eq", 1);
		let mut sheets = Vec::new();
		let mut page = None;
		loop {
			let found = self
				.search::<WireTimesheet>(
					"list running timesheets",
					"Timesheet",
					&search,
					page.as_ref(),
				)
				.await?;
			sheets.extend(
				found
					.items
					.into_iter()
					.filter(|sheet| sheet.is_running() && sheet.is_worked()),
			);
			page = found.next;
			if page.is_none() {
				return sheets.xok();
			}
		}
	}

	/// What `person` is working now.
	async fn running_of(
		&self,
		person: &StaffId,
	) -> Result<Option<WireTimesheet>> {
		let search = WireSearch::default().of(core::slice::from_ref(person))?;
		self.running(search).await?.pop().xok()
	}
}
