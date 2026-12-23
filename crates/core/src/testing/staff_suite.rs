//! The suite of [`StaffClient`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`StaffClient`].
#[derive(Clone)]
pub struct StaffMockIds {
	/// Everybody working there, over three pages or more.
	pub people: Vec<StaffMember>,
	/// Everywhere a shift can be, two or more.
	pub areas: Vec<RosterArea>,
	/// Hours that `shifts` overlap.
	pub rostered: TimeRange,
	/// Every shift overlapping `rostered`, over three pages or more: a draft, a
	/// published one, an open one, one begun before it and one ending after.
	pub shifts: Vec<Shift>,
	pub missing: ShiftId,
	/// A day or more holding no shift.
	pub free: TimeRange,
	/// How often the mock has told somebody of a shift, which no method
	/// answers.
	pub told: Arc<dyn Fn(&ShiftId) -> usize + Send + Sync>,
	/// Hours that `timesheets` overlap.
	pub worked: TimeRange,
	/// Everything worked within `worked`, over three pages or more, one begun
	/// before it.
	pub timesheets: Vec<Timesheet>,
	/// Those of `timesheets` nobody has approved, sixteen or more, empty where
	/// the product lacks [`StaffAbility::ApproveTimesheets`].
	pub finished: Vec<TimesheetId>,
	/// Whether the mock has somebody working, `None` where the product has
	/// [`StaffAbility::RunningTimesheets`], whose `timesheets` tell.
	pub working: Option<Arc<dyn Fn(&StaffId) -> bool + Send + Sync>>,
	/// One whose hours have gone to payroll unapproved, `None` where the
	/// product has none.
	pub processed: Option<TimesheetId>,
	/// Days that `absences` overlap.
	pub away: DateRange,
	/// Everybody away within `away`, one from before it began, empty where the
	/// product lacks [`StaffAbility::Absences`].
	pub absences: Vec<Absence>,
}

impl ContractSuite for StaffClient {
	type MockIds = StaffMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = StaffSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.names().await?;
			suite.shifts().await?;
			suite.creates().await?;
			suite.updates().await?;
			suite.removes().await?;
			suite.publishes().await?;
			suite.timesheets().await?;
			suite.clocks().await?;
			suite.approves().await?;
			suite.absences().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

#[derive(Clone)]
struct StaffSuite {
	checks: ContractChecks,
	handle: StaffClient,
	ids: StaffMockIds,
}

impl StaffSuite {
	const NOTE: &'static str = "Bring \"both\" keys & the float";

	/// Everybody and everywhere, each as it is.
	async fn names(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let people = checks.pages("people", |page| handle.people(page)).await?;
		self.same("people", people, &ids.people, |person| person.id.clone())?;
		checks.read("people", || handle.people(None)).await?;
		let areas = checks.ok("areas", handle.areas().await)?;
		self.same("areas", areas, &ids.areas, |area| area.id.clone())?;
		checks.read("areas", || handle.areas()).await
	}

	/// Whatever overlaps the hours asked for is listed, drafts too, and nothing
	/// else.
	async fn shifts(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. what the mock must hold
		let has = |test: &dyn Fn(&Shift) -> bool| ids.shifts.iter().any(test);
		let is_told = has(&|shift| shift.state == ShiftState::Draft)
			&& has(&|shift| shift.state == ShiftState::Published)
			&& has(&|shift| shift.person.is_none())
			&& has(&|shift| shift.hours.since < ids.rostered.since)
			&& has(&|shift| shift.hours.until > ids.rostered.until);
		if !is_told {
			bevybail!(
				"give the mock a shift of each kind that `shifts` is said to \
				 hold"
			);
		}
		// 2. everybody's
		let ask = |people: Vec<StaffId>| {
			move |page| {
				let filter = RosterFilter {
					range: ids.rostered,
					people: people.clone(),
				};
				handle.shifts(filter, page)
			}
		};
		let all = ask(Vec::new());
		let shifts = checks.pages("shifts", &all).await?;
		self.same("shifts", shifts, &ids.shifts, |shift| shift.id.clone())?;
		// 3. of two of them
		let two = Self::two_of(
			ids.shifts.iter().filter_map(|shift| shift.person.clone()),
		)?;
		let theirs = ids
			.shifts
			.iter()
			.filter(|shift| {
				shift.person.as_ref().is_some_and(|id| two.contains(id))
			})
			.cloned()
			.collect::<Vec<_>>();
		let shifts = checks.listing("shifts", ask(two)).await?;
		self.same("shifts of two people", shifts, &theirs, |shift| {
			shift.id.clone()
		})?;
		checks.read("shifts", || all(None)).await?;
		// 4. each by its id, as it was listed
		for shift in ids.shifts.iter().take(5) {
			let read = handle.shift(shift.id.clone()).await;
			let is_same = checks.ok("shift", read)?.as_ref() == Some(shift);
			self.expect("shift", "shift as it is listed", is_same)?;
		}
		let missing = handle.shift(ids.missing.clone()).await;
		let is_none = checks.ok("shift", missing)?.is_none();
		self.expect("shift", "`None` for one that is not there", is_none)?;
		let ask = || handle.shift(ids.shifts[0].id.clone());
		checks.missing("shift", ask).await?;
		checks.read("shift", ask).await
	}

	/// A shift is written as asked, unseen by staff, once for each token.
	async fn creates(&self) -> Result {
		let Self { checks, handle, .. } = self;
		for person in [self.person(0), None] {
			let new = NewShift {
				person,
				note: Some(Self::NOTE.into()),
				..self.new_shift(checks.next_act())?
			};
			let made = handle.create_shift(new.clone(), CallToken::mint());
			let made = checks.ok("create shift", made.await)?;
			self.is_as_asked("create shift", &made, &new)?;
			let is_unseen = made.state == ShiftState::Draft
				&& (self.ids.told)(&made.id) == 0;
			self.expect("create shift", "draft, told to nobody", is_unseen)?;
			let read = self.shift(&made.id).await?;
			let is_same = read.as_ref() == Some(&made);
			self.expect("create shift", "shift as it then reads", is_same)?;
		}
		checks
			.act(
				"create shift",
				handle.supports(StaffAbility::Keyed),
				|act, token| {
					let this = self.clone();
					Box::pin(async move {
						let new = this.new_shift(act)?;
						this.handle.create_shift(new, token).await
					})
				},
				|act| {
					let this = self.clone();
					Box::pin(async move { this.held(act).await?.len().xok() })
				},
			)
			.await
	}

	/// The whole of a shift is written over, and whether staff see it is not.
	async fn updates(&self) -> Result {
		let Self { checks, handle, .. } = self;
		// 1. every field
		for is_published in [false, true] {
			let made = self.made(checks.next_act()).await?;
			if is_published {
				let ids = vec![made.id.clone()];
				let shown = handle.publish_shifts(ids, CallToken::mint());
				checks.ok("publish shifts", shown.await)?;
			}
			for person in [self.person(1), None] {
				let note = person.is_some().then(|| Self::NOTE.into());
				let new = NewShift {
					person,
					area: self.ids.areas[1].id.clone(),
					note,
					..self.new_shift(checks.next_act())?
				};
				let answer = handle.update_shift(made.id.clone(), new.clone());
				if new.person.is_none()
					&& !handle.supports(StaffAbility::Unassign)
				{
					let before = self.shift(&made.id).await?;
					checks.ability("update shift", false, answer).await?;
					let is_same = self.shift(&made.id).await? == before;
					self.expect(
						"update shift",
						"shift as it was, being refused",
						is_same,
					)?;
					continue;
				}
				let updated = checks.ok("update shift", answer.await)?;
				self.is_as_asked("update shift", &updated, &new)?;
				let is_same = updated.id == made.id;
				self.expect("update shift", "same shift", is_same)?;
				let is_kept = match is_published {
					false => updated.state == ShiftState::Draft,
					true => matches!(
						updated.state,
						ShiftState::Published | ShiftState::Edited
					),
				};
				self.expect("update shift", "state as it was", is_kept)?;
				let read = self.shift(&made.id).await?;
				let is_same = read.as_ref() == Some(&updated);
				self.expect("update shift", "shift as it then reads", is_same)?;
			}
		}
		// 2. one that is not there
		let new = self.new_shift(checks.next_act())?;
		checks
			.missing_parent("update shift", || {
				handle.update_shift(self.ids.shifts[0].id.clone(), new.clone())
			})
			.await?;
		// 3. any reply spoiled, the act marked by the person it is given to
		checks
			.settles(
				"update shift",
				|act| {
					let this = self.clone();
					Box::pin(async move { this.made(act).await.map(|_| ()) })
				},
				|act| {
					let this = self.clone();
					Box::pin(async move {
						let new = NewShift {
							person: this.person(1),
							..this.new_shift(act)?
						};
						let shift = this.only(act).await?;
						this.handle.update_shift(shift.id, new).await
					})
				},
				|act| {
					let this = self.clone();
					Box::pin(async move {
						(this.only(act).await?.person == this.person(1)).xok()
					})
				},
			)
			.await
	}

	/// A shift removed is off the roster, and is so however often it is asked.
	async fn removes(&self) -> Result {
		let Self { checks, handle, .. } = self;
		// 1. twice
		let act = checks.next_act();
		let made = self.made(act).await?;
		for _ in 0..2 {
			let removed = handle.remove_shift(made.id.clone()).await;
			checks.ok("remove shift", removed)?;
		}
		let is_gone = self.shift(&made.id).await?.is_none()
			&& self.held(act).await?.is_empty();
		self.expect("remove shift", "roster without it", is_gone)?;
		// 2. any reply spoiled, each made beforehand
		let made = Arc::new(Mutex::new(None::<ShiftId>));
		checks
			.settles(
				"remove shift",
				|act| {
					let (this, last) = (self.clone(), made.clone());
					Box::pin(async move {
						let shift = this.made(act).await?;
						*last.lock().unwrap_or_else(PoisonError::into_inner) =
							Some(shift.id);
						OK
					})
				},
				|_| {
					let last = made
						.lock()
						.unwrap_or_else(PoisonError::into_inner)
						.clone();
					let handle = handle.clone();
					Box::pin(async move {
						let last =
							last.ok_or_else(|| bevyhow!("none was made"))?;
						handle.remove_shift(last).await
					})
				},
				|act| {
					let this = self.clone();
					Box::pin(
						async move { this.held(act).await?.is_empty().xok() },
					)
				},
			)
			.await
	}

	/// Shifts are shown to staff together, who are told once for each token.
	async fn publishes(&self) -> Result {
		/// More than the checks below do of it.
		const ACTS: usize = 60;
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. two at once, answered in the order asked
		let mut both = Vec::new();
		for _ in 0..2 {
			both.push(self.made(checks.next_act()).await?.id);
		}
		both.reverse();
		let shown = handle.publish_shifts(both.clone(), CallToken::mint());
		let shown = checks.ok("publish shifts", shown.await)?;
		let is_shown = shown.iter().map(|shift| &shift.id).eq(&both)
			&& shown
				.iter()
				.all(|shift| shift.state == ShiftState::Published);
		self.expect("publish shifts", "shifts, each published", is_shown)?;
		for shift in &shown {
			let is_same = self.shift(&shift.id).await?.as_ref() == Some(shift);
			self.expect("publish shifts", "shift as it reads", is_same)?;
			let is_told = (ids.told)(&shift.id) == 1;
			self.expect("publish shifts", "word to staff, once", is_told)?;
		}
		// 2. one that is not there shows none of them
		let hidden = self.made(checks.next_act()).await?.id;
		let missing = vec![hidden.clone(), ids.missing.clone()];
		let answer = handle.publish_shifts(missing, CallToken::mint()).await;
		self.expect("publish shifts", "error for no shift", answer.is_err())?;
		let is_hidden = (ids.told)(&hidden) == 0;
		self.expect("publish shifts", "silence, being refused", is_hidden)?;
		// 3. once, each shift made beforehand
		let first = checks.next_act() + 1;
		let mut drafts = Vec::with_capacity(ACTS);
		for act in first..first + ACTS {
			drafts.push(self.made_at(act, self.person(0)).await?.id);
		}
		let drafts = Arc::new(drafts);
		let draft = move |act: usize| {
			drafts
				.get(act - first)
				.cloned()
				.ok_or_else(|| bevyhow!("`publish_shifts` was tried too often"))
		};
		checks
			.act(
				"publish shifts",
				false,
				|act, token| {
					let (this, draft) = (self.clone(), draft(act));
					Box::pin(async move {
						this.handle.publish_shifts(vec![draft?], token).await
					})
				},
				|act| {
					let told = draft(act).map(|draft| (ids.told)(&draft));
					Box::pin(async move { told })
				},
			)
			.await
	}

	/// Whatever was worked within the hours asked for is listed, however long
	/// ago it began, and nothing else.
	async fn timesheets(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let is_told = ids.timesheets.iter().any(|sheet| {
			sheet.since < ids.worked.since && sheet.until.is_some()
		});
		if !is_told {
			bevybail!("give the mock a timesheet begun before `worked`");
		}
		let ask = |people: Vec<StaffId>| {
			move |page| {
				let filter = RosterFilter {
					range: ids.worked,
					people: people.clone(),
				};
				handle.timesheets(filter, page)
			}
		};
		let all = ask(Vec::new());
		let sheets = checks.pages("timesheets", &all).await?;
		let id = |sheet: &Timesheet| sheet.id.clone();
		self.same("timesheets", sheets, &ids.timesheets, id)?;
		let two = Self::two_of(
			ids.timesheets.iter().map(|sheet| sheet.person.clone()),
		)?;
		let theirs = ids
			.timesheets
			.iter()
			.filter(|sheet| two.contains(&sheet.person))
			.cloned()
			.collect::<Vec<_>>();
		let sheets = checks.listing("timesheets", ask(two)).await?;
		self.same("timesheets of two people", sheets, &theirs, id)?;
		checks.read("timesheets", || all(None)).await
	}

	/// Somebody's day begins once and ends once.
	async fn clocks(&self) -> Result {
		let Self { checks, .. } = self;
		let tells = self.handle.supports(StaffAbility::RunningTimesheets);
		if tells == self.ids.working.is_some() {
			bevybail!(
				"give the mock `working` where its product lacks \
				 `RunningTimesheets`, and none where it has it"
			);
		}
		// 1. on and off, neither twice
		let already = |answer: Result, on: bool| match answer {
			Err(err)
				if err.downcast_ref::<StaffError>()
					== Some(&StaffError::AlreadyClocked { on }) =>
			{
				OK
			}
			_ => bevybail!(
				"clocking somebody {} twice did not answer `AlreadyClocked`",
				if on { "on" } else { "off" }
			),
		};
		let is_off = !self.is_working().await?;
		self.expect("timesheets", "first person clocked off", is_off)?;
		already(self.clock_off().await, false)?;
		checks.ok("clock on", self.clock_on().await)?;
		self.expect("clock on", "running timesheet", self.is_working().await?)?;
		already(self.clock_on().await, true)?;
		checks.ok("clock off", self.clock_off().await)?;
		let is_off = !self.is_working().await?;
		self.expect("clock off", "finished timesheet", is_off)?;
		already(self.clock_off().await, false)?;
		// 2. any reply spoiled
		for on in [true, false] {
			checks
				.settles(
					if on { "clock on" } else { "clock off" },
					|_| {
						let this = self.clone();
						Box::pin(async move {
							match (on, this.is_working().await?) {
								(true, true) => this.clock_off().await,
								(false, false) => this.clock_on().await,
								_ => OK,
							}
						})
					},
					|_| match on {
						true => self.clock_on(),
						false => self.clock_off(),
					},
					|_| {
						let this = self.clone();
						Box::pin(async move {
							(this.is_working().await? == on).xok()
						})
					},
				)
				.await?;
		}
		OK
	}

	/// Hours are accepted, and those gone to payroll are left alone.
	async fn approves(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let is_supported = handle.supports(StaffAbility::ApproveTimesheets);
		if is_supported != (ids.finished.len() >= 16) {
			bevybail!(
				"give the mock sixteen `finished` timesheets where its product \
				 has `ApproveTimesheets`, and none where it lacks it"
			);
		}
		let first = match ids.finished.first() {
			Some(first) => first.clone(),
			None => TimesheetId::parse("conformance")?,
		};
		for _ in 0..2 {
			let answer = handle.approve_timesheet(first.clone());
			let approved = checks
				.ability("approve timesheet", is_supported, answer)
				.await?;
			let Some(approved) = approved else { return OK };
			let is_approved = approved.id == first
				&& approved.state == TimesheetState::Approved;
			self.expect("approve timesheet", "approved hours", is_approved)?;
		}
		let is_listed = self.is_approved(&first).await?;
		self.expect("approve timesheet", "hours listed so", is_listed)?;
		if let Some(processed) = &ids.processed {
			let answer = handle.approve_timesheet(processed.clone()).await;
			let is_refused = answer.is_err_and(|err| {
				err.downcast_ref::<StaffError>() == Some(&StaffError::Processed)
			});
			self.expect("approve timesheet", "`Processed`", is_refused)?;
		}
		checks
			.missing_parent("approve timesheet", || {
				handle.approve_timesheet(ids.finished[1].clone())
			})
			.await?;
		let start = checks.next_act() + 1;
		let sheet = |act: usize| {
			ids.finished.get(act - start + 2).cloned().ok_or_else(|| {
				bevyhow!("give the mock more `finished` timesheets")
			})
		};
		checks
			.settles(
				"approve timesheet",
				|_| Box::pin(async { OK }),
				|act| {
					let (handle, sheet) = (handle.clone(), sheet(act));
					Box::pin(
						async move { handle.approve_timesheet(sheet?).await },
					)
				},
				|act| {
					let (this, sheet) = (self.clone(), sheet(act));
					Box::pin(async move { this.is_approved(&sheet?).await })
				},
			)
			.await
	}

	/// Who is away is told, and never why.
	async fn absences(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let is_supported = handle.supports(StaffAbility::Absences);
		if is_supported == ids.absences.is_empty() {
			bevybail!(
				"give the mock `absences` where its product has them, and none \
				 where it lacks them"
			);
		}
		let ask = |people: Vec<StaffId>| {
			move |page| handle.absences(ids.away, people.clone(), page)
		};
		let all = ask(Vec::new());
		let first = checks.ability("absences", is_supported, all(None)).await?;
		if first.is_none() {
			return OK;
		}
		let id = |absence: &Absence| absence.id.clone();
		let absences = checks.listing("absences", &all).await?;
		self.same("absences", absences, &ids.absences, id)?;
		let person = ids.absences[0].person.clone();
		let theirs = ids
			.absences
			.iter()
			.filter(|absence| absence.person == person)
			.cloned()
			.collect::<Vec<_>>();
		let absences = checks.listing("absences", ask(vec![person])).await?;
		self.same("absences of one person", absences, &theirs, id)?;
		checks.read("absences", || all(None)).await
	}

	// ---- what the checks are made of ----

	fn person(&self, index: usize) -> Option<StaffId> {
		Some(self.ids.people[index].id.clone())
	}

	/// The first two people of `people`, of which there must be a third.
	fn two_of(people: impl Iterator<Item = StaffId>) -> Result<Vec<StaffId>> {
		let mut two = Vec::new();
		for person in people {
			match two.len() {
				_ if two.contains(&person) => {}
				2 => return two.xok(),
				_ => two.push(person),
			}
		}
		bevybail!("give the mock shifts and timesheets of three people")
	}

	/// The hour the act of this number has to itself, a minute from the next.
	fn new_shift(&self, act: usize) -> Result<NewShift> {
		const HOUR: Duration = Duration::from_secs(60 * 60);
		let since = self.ids.free.since + Duration::from_secs(60 * act as u64);
		let until = since + HOUR;
		if until > self.ids.free.until {
			bevybail!("give the mock more `free` hours");
		}
		NewShift {
			person: self.person(0),
			area: self.ids.areas[0].id.clone(),
			hours: TimeRange { since, until },
			note: None,
		}
		.xok()
	}

	/// The shift of the act of this number, written.
	async fn made(&self, act: usize) -> Result<Shift> {
		self.made_at(act, self.person(0)).await
	}

	async fn made_at(
		&self,
		act: usize,
		person: Option<StaffId>,
	) -> Result<Shift> {
		let new = NewShift {
			person,
			..self.new_shift(act)?
		};
		let made = self.handle.create_shift(new, CallToken::mint()).await;
		self.checks.ok("create shift", made)
	}

	/// The shifts of exactly the hours of the act of this number.
	async fn held(&self, act: usize) -> Result<Vec<Shift>> {
		let hours = self.new_shift(act)?.hours;
		let mut held = Vec::new();
		let mut page = None;
		loop {
			let filter = RosterFilter {
				range: hours,
				people: Vec::new(),
			};
			let listed = self.handle.shifts(filter, page).await?;
			held.extend(
				listed
					.items
					.into_iter()
					.filter(|shift| shift.hours == hours),
			);
			page = listed.next;
			if page.is_none() {
				return held.xok();
			}
		}
	}

	/// The one shift of the act of this number.
	async fn only(&self, act: usize) -> Result<Shift> {
		self.held(act)
			.await?
			.pop()
			.ok_or_else(|| bevyhow!("the shift of an act is not listed"))
	}

	async fn shift(&self, id: &ShiftId) -> Result<Option<Shift>> {
		let read = self.handle.shift(id.clone()).await;
		self.checks.ok("shift", read)
	}

	fn clock_on(&self) -> Reply {
		self.handle.clock_on(
			self.ids.people[0].id.clone(),
			self.ids.areas[0].id.clone(),
		)
	}

	fn clock_off(&self) -> Reply {
		self.handle.clock_off(self.ids.people[0].id.clone())
	}

	/// Whether a timesheet of the first person holds the present.
	async fn is_working(&self) -> Result<bool> {
		const MINUTE: Duration = Duration::from_secs(60);
		let person = self.ids.people[0].id.clone();
		if let Some(working) = &self.ids.working {
			return working(&person).xok();
		}
		let ask = |page| {
			let now = Timestamp::now();
			let filter = RosterFilter {
				range: TimeRange {
					since: now - MINUTE,
					until: now + MINUTE,
				},
				people: vec![person.clone()],
			};
			self.handle.timesheets(filter, page)
		};
		self.checks
			.listing("timesheets", ask)
			.await?
			.iter()
			.any(|sheet| {
				sheet.state == TimesheetState::Running && sheet.until.is_none()
			})
			.xok()
	}

	async fn is_approved(&self, id: &TimesheetId) -> Result<bool> {
		let ask = |page| {
			let filter = RosterFilter {
				range: self.ids.worked,
				people: Vec::new(),
			};
			self.handle.timesheets(filter, page)
		};
		self.checks
			.listing("timesheets", ask)
			.await?
			.iter()
			.any(|sheet| {
				sheet.id == *id && sheet.state == TimesheetState::Approved
			})
			.xok()
	}

	fn is_as_asked(&self, what: &str, shift: &Shift, new: &NewShift) -> Result {
		self.expect(what, "person", shift.person == new.person)?;
		self.expect(what, "area", shift.area == new.area)?;
		self.expect(what, "hours", shift.hours == new.hours)?;
		self.expect(what, "note, to the letter", shift.note == new.note)
	}

	/// Whether a listing is `expected`, in any order, each once.
	fn same<T: Clone + PartialEq + core::fmt::Debug, Id: Ord>(
		&self,
		what: &str,
		mut listed: Vec<T>,
		expected: &[T],
		id: impl Fn(&T) -> Id,
	) -> Result {
		let mut expected = expected.to_vec();
		listed.sort_by_key(&id);
		expected.sort_by_key(&id);
		if listed == expected {
			return OK;
		}
		let left = expected.iter().find(|item| !listed.contains(item));
		let more = listed.iter().find(|item| !expected.contains(item));
		bevybail!(
			"`{what}` answered {} where there are {}, leaving out {left:?} and \
			 answering {more:?}",
			listed.len(),
			expected.len()
		)
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::collections::HashMap as StdHashMap;
	use std::sync::MutexGuard;

	// ---- the adapter ----

	/// An adapter's mistake the suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum DinerFlaw {
		#[default]
		Absent,
		/// An act is sent again whenever its reply is lost, so happens twice.
		Resends,
		/// Only what begins within the hours asked for is listed.
		StartsWithin,
		/// Whose shifts are asked for is not told to the vendor.
		ForgetsPeople,
		/// Staff see a shift as it is written.
		ShowsDrafts,
		/// A shift staff see is hidden by a change.
		HidesChanges,
		/// Whether somebody is working already is not looked at.
		ClocksTwice,
		/// A shift nobody can be taken off is changed for the rest, and said to
		/// be as asked.
		LeavesAssigned,
	}

	/// The roster on the wall of a diner, which knows nothing of who is away.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<DinerRoster>)]
	struct DinerRoster {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: DinerFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	impl ProductTag for DinerRoster {
		const ID: &'static str = "diner_roster";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(StaffClient::new(DinerDesk {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct DinerDesk {
		api: OfficeApi,
		flaw: DinerFlaw,
	}

	impl DinerDesk {
		fn resend(&self) -> Resend {
			match self.flaw {
				DinerFlaw::Resends => OfficeFlaw::Resends.resend(),
				_ => OfficeFlaw::Absent.resend(),
			}
		}

		/// The filter as it is told to the vendor.
		fn told(&self, filter: RosterFilter) -> RosterFilter {
			match self.flaw {
				DinerFlaw::ForgetsPeople => RosterFilter {
					people: Vec::new(),
					..filter
				},
				_ => filter,
			}
		}

		fn clock(&self, on: bool, person: StaffId) -> Reply {
			let this = self.clone();
			Box::pin(async move {
				let is_on = this
					.api
					.call::<bool>("is_working", json!(person), Resend::Safe)
					.await?;
				if is_on == on && this.flaw != DinerFlaw::ClocksTwice {
					return Err(StaffError::AlreadyClocked { on }.into());
				}
				this.api
					.call("clock", json!([on, person]), this.resend())
					.await
			})
		}
	}

	impl ProductProvider for DinerDesk {
		fn id(&self) -> &'static str { "diner_roster" }
		fn describe(&self) -> String { "a diner's wall".into() }
	}

	impl StaffProvider for DinerDesk {
		fn lacks(&self, ability: StaffAbility) -> Option<&'static str> {
			match ability {
				StaffAbility::ApproveTimesheets => None,
				StaffAbility::Absences => Some("nobody writes it down"),
				StaffAbility::Unassign => (self.flaw
					== DinerFlaw::LeavesAssigned)
					.then_some("names are written in ink"),
				StaffAbility::RunningTimesheets => None,
				StaffAbility::Keyed => Some("nothing here keeps a token"),
			}
		}
		fn people(
			&self,
			page: Option<PageCursor>,
		) -> Reply<Paged<StaffMember>> {
			self.api.call("people", json!(page), Resend::Safe)
		}
		fn areas(&self) -> Reply<Vec<RosterArea>> {
			self.api.call("areas", json!(null), Resend::Safe)
		}
		fn shifts(
			&self,
			filter: RosterFilter,
			page: Option<PageCursor>,
		) -> Reply<Paged<Shift>> {
			let since = filter.range.since;
			let ask = self.api.call::<Paged<Shift>>(
				"shifts",
				json!([self.told(filter), page]),
				Resend::Safe,
			);
			let flaw = self.flaw;
			Box::pin(async move {
				let mut page = ask.await?;
				if flaw == DinerFlaw::StartsWithin {
					page.items.retain(|shift| shift.hours.since >= since);
				}
				page.xok()
			})
		}
		fn shift(&self, shift: ShiftId) -> Reply<Option<Shift>> {
			self.api.find("shift", json!(shift))
		}
		fn create_shift(&self, new: NewShift, _: CallToken) -> Reply<Shift> {
			let this = self.clone();
			Box::pin(async move {
				let made = this
					.api
					.call::<Shift>("create", json!(new), this.resend())
					.await?;
				if this.flaw != DinerFlaw::ShowsDrafts {
					return made.xok();
				}
				this.api
					.call::<Vec<Shift>>(
						"publish",
						json!([made.id]),
						this.resend(),
					)
					.await?
					.remove(0)
					.xok()
			})
		}
		fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift> {
			let hides = self.flaw == DinerFlaw::HidesChanges;
			self.api
				.call("update", json!([shift, new, hides]), self.resend())
		}
		fn remove_shift(&self, shift: ShiftId) -> Reply {
			self.api.call("remove", json!(shift), self.resend())
		}
		fn publish_shifts(
			&self,
			shifts: Vec<ShiftId>,
			_: CallToken,
		) -> Reply<Vec<Shift>> {
			self.api.call("publish", json!(shifts), self.resend())
		}
		fn timesheets(
			&self,
			filter: RosterFilter,
			page: Option<PageCursor>,
		) -> Reply<Paged<Timesheet>> {
			self.api
				.call("timesheets", json!([filter, page]), Resend::Safe)
		}
		fn clock_on(&self, person: StaffId, _: AreaId) -> Reply {
			self.clock(true, person)
		}
		fn clock_off(&self, person: StaffId) -> Reply {
			self.clock(false, person)
		}
		fn approve_timesheet(
			&self,
			timesheet: TimesheetId,
		) -> Reply<Timesheet> {
			self.api.call("approve", json!(timesheet), self.resend())
		}
	}

	// ---- its mock ----

	#[derive(Clone)]
	struct DinerMock(Arc<Mutex<DinerWall>>);

	struct DinerWall {
		people: Vec<StaffMember>,
		areas: Vec<RosterArea>,
		shifts: Vec<Shift>,
		sheets: Vec<Timesheet>,
		/// Each shift somebody was told of, as often as they were.
		told: StdHashMap<ShiftId, usize>,
		made: usize,
	}

	impl DinerMock {
		fn wall(&self) -> MutexGuard<'_, DinerWall> {
			self.0.lock().unwrap_or_else(PoisonError::into_inner)
		}

		fn scene(flaw: DinerFlaw) -> String {
			format!(
				r#"
<OfficeAccount bx:ref="office" name="office"/>
<DinerRoster account=$entity:office flaw={flaw:?} verbs=["staff"]/>
"#
			)
		}

		fn ids(&self) -> StaffMockIds {
			let this = self.clone();
			let wall = self.wall();
			StaffMockIds {
				people: wall.people.clone(),
				areas: wall.areas.clone(),
				rostered: DinerWall::hours(1, 24 * 3 - 2),
				shifts: wall.shifts.clone(),
				missing: ShiftId::parse("nowhere").unwrap(),
				free: DinerWall::hours(24 * 100, 24 * 7),
				told: Arc::new(move |id| {
					this.wall().told.get(id).copied().unwrap_or_default()
				}),
				worked: DinerWall::hours(1, 24 * 30),
				timesheets: wall.sheets.clone(),
				finished: wall
					.sheets
					.iter()
					.map(|sheet| sheet.id.clone())
					.collect(),
				working: None,
				processed: None,
				away: DateRange::days(
					Date::from_civil(2027, 3, 1).unwrap(),
					Date::from_civil(2027, 3, 7).unwrap(),
				)
				.unwrap(),
				absences: Vec::new(),
			}
		}
	}

	impl Default for DinerMock {
		/// Three days of a kitchen open all hours, two shifts of six each and
		/// one that nobody has.
		fn default() -> Self {
			let people = ["ada", "bo", "cy", "di", "ed", "flo", "gus"]
				.map(|name| StaffMember {
					id: StaffId::parse(name).unwrap(),
					name: name.into(),
				})
				.to_vec();
			let areas = ["grill", "floor"]
				.map(|name| RosterArea {
					id: AreaId::parse(name).unwrap(),
					name: name.into(),
					workplace: "Diner".into(),
				})
				.to_vec();
			let shifts = (0..12)
				.map(|index| Shift {
					id: ShiftId::parse(&format!("s{index}")).unwrap(),
					person: (index != 3)
						.then(|| people[index % people.len()].id.clone()),
					area: areas[index % 2].id.clone(),
					hours: DinerWall::hours(index as i64 * 6, 6),
					note: None,
					state: match index % 2 {
						0 => ShiftState::Draft,
						_ => ShiftState::Published,
					},
				})
				.collect();
			let sheets = (0..20)
				.map(|index| {
					let TimeRange { since, until } =
						DinerWall::hours(index * 6, 6);
					Timesheet {
						id: TimesheetId::parse(&format!("t{index}")).unwrap(),
						person: people[index as usize % people.len()]
							.id
							.clone(),
						since,
						until: Some(until),
						state: TimesheetState::Finished,
					}
				})
				.collect();
			Self(Arc::new(Mutex::new(DinerWall {
				people,
				areas,
				shifts,
				sheets,
				told: default(),
				made: 0,
			})))
		}
	}

	impl DinerWall {
		/// So many hours, from the hour `first` of the first of March 2027.
		fn hours(first: i64, count: i64) -> TimeRange {
			let hour = |hour: i64| {
				let start = Timestamp::parse_rfc3339("2027-03-01T00:00:00Z")
					.unwrap()
					.secs();
				Timestamp::from_secs(start + hour * 3600)
			};
			TimeRange::new(hour(first), hour(first + count)).unwrap()
		}

		fn overlaps(
			range: TimeRange,
			since: Timestamp,
			until: Timestamp,
		) -> bool {
			since < range.until && until > range.since
		}

		fn find<T, Id: DeserializeOwned + PartialEq>(
			items: &[T],
			body: &[u8],
			id: impl Fn(&T) -> &Id,
		) -> Result<Option<usize>> {
			let wanted = serde_json::from_slice::<Id>(body)?;
			items.iter().position(|item| *id(item) == wanted).xok()
		}

		fn answer(&mut self, action: &str, body: &[u8]) -> Result<Response> {
			let of = |filter: &RosterFilter, person: Option<&StaffId>| {
				filter.people.is_empty()
					|| person.is_some_and(|id| filter.people.contains(id))
			};
			match action {
				"people" => {
					let page = serde_json::from_slice(body)?;
					Response::with_json(&OfficeReplies::page(
						self.people.clone(),
						page,
					))
				}
				"areas" => Response::with_json(&self.areas),
				"shifts" => {
					let (filter, page) = serde_json::from_slice::<(
						RosterFilter,
						Option<PageCursor>,
					)>(body)?;
					let held = self
						.shifts
						.iter()
						.filter(|shift| {
							let TimeRange { since, until } = shift.hours;
							Self::overlaps(filter.range, since, until)
								&& of(&filter, shift.person.as_ref())
						})
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(held, page))
				}
				"shift" => {
					match Self::find(&self.shifts, body, |shift| &shift.id)? {
						Some(index) => Response::with_json(&self.shifts[index]),
						None => Response::not_found().xok(),
					}
				}
				"create" => {
					let new = serde_json::from_slice::<NewShift>(body)?;
					self.made += 1;
					let shift = Shift {
						id: ShiftId::parse(&format!("made{}", self.made))?,
						person: new.person,
						area: new.area,
						hours: new.hours,
						note: new.note,
						state: ShiftState::Draft,
					};
					self.shifts.push(shift.clone());
					Response::with_json(&shift)
				}
				"update" => {
					let (id, new, hides) =
						serde_json::from_slice::<(ShiftId, NewShift, bool)>(
							body,
						)?;
					let Some(shift) =
						self.shifts.iter_mut().find(|shift| shift.id == id)
					else {
						return Response::not_found().xok();
					};
					shift.person = new.person;
					shift.area = new.area;
					shift.hours = new.hours;
					shift.note = new.note;
					if hides {
						shift.state = ShiftState::Draft;
					}
					Response::with_json(shift)
				}
				"remove" => {
					let id = serde_json::from_slice::<ShiftId>(body)?;
					self.shifts.retain(|shift| shift.id != id);
					Response::with_json(&())
				}
				"publish" => {
					let ids = serde_json::from_slice::<Vec<ShiftId>>(body)?;
					let is_held = |id: &ShiftId| {
						self.shifts.iter().any(|shift| shift.id == *id)
					};
					if !ids.iter().all(is_held) {
						return Response::not_found().xok();
					}
					let mut shown = Vec::new();
					for id in ids {
						*self.told.entry(id.clone()).or_default() += 1;
						for shift in &mut self.shifts {
							if shift.id == id {
								shift.state = ShiftState::Published;
								shown.push(shift.clone());
							}
						}
					}
					Response::with_json(&shown)
				}
				"timesheets" => {
					let (filter, page) = serde_json::from_slice::<(
						RosterFilter,
						Option<PageCursor>,
					)>(body)?;
					let held = self
						.sheets
						.iter()
						.filter(|sheet| {
							let until =
								sheet.until.unwrap_or_else(Timestamp::now);
							Self::overlaps(filter.range, sheet.since, until)
								&& of(&filter, Some(&sheet.person))
						})
						.cloned()
						.collect();
					Response::with_json(&OfficeReplies::page(held, page))
				}
				"is_working" => {
					let person = serde_json::from_slice::<StaffId>(body)?;
					Response::with_json(&self.sheets.iter().any(|sheet| {
						sheet.person == person && sheet.until.is_none()
					}))
				}
				"clock" => {
					let (on, person) =
						serde_json::from_slice::<(bool, StaffId)>(body)?;
					if on {
						self.made += 1;
						self.sheets.push(Timesheet {
							id: TimesheetId::parse(&format!(
								"made{}",
								self.made
							))?,
							person,
							since: Timestamp::now(),
							until: None,
							state: TimesheetState::Running,
						});
					} else {
						for sheet in &mut self.sheets {
							if sheet.person == person && sheet.until.is_none() {
								sheet.until = Some(Timestamp::now());
								sheet.state = TimesheetState::Finished;
							}
						}
					}
					Response::with_json(&())
				}
				"approve" => {
					match Self::find(&self.sheets, body, |sheet| &sheet.id)? {
						Some(index) => {
							let sheet = &mut self.sheets[index];
							sheet.state = TimesheetState::Approved;
							Response::with_json(sheet)
						}
						None => Response::not_found().xok(),
					}
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for DinerMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<DinerRoster>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.wall().answer(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: DinerFlaw) -> Result {
		let mock = DinerMock::default();
		let ids = mock.ids();
		MockTransport::new(mock)
			.run(&DinerMock::scene(flaw), move |scene| async move {
				let staff = scene.handle::<StaffClient>().await?;
				StaffClient::run(staff, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: DinerFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	/// A diner that reads its own wall.
	#[beet::test(timeout_ms = 60_000)]
	async fn conforms() { run(DinerFlaw::Absent).await.unwrap(); }

	/// One that writes a shift again when its reply is lost.
	#[beet::test(timeout_ms = 60_000)]
	async fn finds_an_act_done_twice() {
		found(DinerFlaw::Resends)
			.await
			.xpect_contains("happened 2 times");
	}

	/// Whoever began last night is still working this morning.
	#[beet::test(timeout_ms = 60_000)]
	async fn finds_a_night_passed_over() {
		found(DinerFlaw::StartsWithin)
			.await
			.xpect_contains("`shifts` answered 11 where there are 12");
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn finds_everybody_listed() {
		found(DinerFlaw::ForgetsPeople)
			.await
			.xpect_contains("`shifts of two people`");
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn finds_a_draft_shown() {
		found(DinerFlaw::ShowsDrafts)
			.await
			.xpect_contains("draft, told to nobody");
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn finds_a_change_that_hides() {
		found(DinerFlaw::HidesChanges)
			.await
			.xpect_contains("state as it was");
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn finds_somebody_clocked_twice() {
		found(DinerFlaw::ClocksTwice)
			.await
			.xpect_contains("did not answer `AlreadyClocked`");
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn finds_somebody_still_on_a_shift() {
		found(DinerFlaw::LeavesAssigned)
			.await
			.xpect_contains("though its product lacks what it needs");
	}
}
