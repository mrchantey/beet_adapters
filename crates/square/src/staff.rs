//! The [roster](https://developer.squareup.com/docs/labor-api/scheduling) of a
//! [`SquareClient`]'s location, an area of it being a job.
//!
//! What a job pays is beside what it is on a timecard, and is never parsed.
use crate::prelude::*;
use crate::reader::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Deserialize)]
struct WireMember {
	id: SmolStr,
	#[serde(flatten)]
	name: WireName,
}

#[derive(Deserialize)]
struct WireJob {
	id: SmolStr,
	#[serde(default)]
	title: SmolStr,
}

/// A shift as it is planned, and as staff were told of it.
#[derive(Debug, Clone, Deserialize)]
struct WireShift {
	id: SmolStr,
	version: i64,
	draft_shift_details: Option<WireShiftDetails>,
	published_shift_details: Option<WireShiftDetails>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct WireShiftDetails {
	team_member_id: Option<SmolStr>,
	location_id: Option<SmolStr>,
	job_id: Option<SmolStr>,
	start_at: Option<WireTime>,
	end_at: Option<WireTime>,
	notes: Option<String>,
	#[serde(default)]
	is_deleted: bool,
}

/// What became of each shift asked to be published.
#[derive(Deserialize)]
struct WirePublished {
	#[serde(default)]
	responses: HashMap<SmolStr, WirePublishedShift>,
}

#[derive(Deserialize)]
struct WirePublishedShift {
	scheduled_shift: Option<WireShift>,
	#[serde(default)]
	errors: Vec<WireError>,
}

/// The hours of a timecard, and nothing of its wage nor its tips.
#[derive(Deserialize)]
struct WireTimecard {
	id: SmolStr,
	team_member_id: SmolStr,
	start_at: WireTime,
	end_at: Option<WireTime>,
	location_id: Option<SmolStr>,
	status: SmolStr,
}

impl WireShift {
	/// What stands of it and how far staff know of it, `None` once it is gone.
	/// One taken off the roster and not yet published is still what staff were
	/// told.
	fn standing(&self) -> Option<(&WireShiftDetails, ShiftState)> {
		let draft = self
			.draft_shift_details
			.as_ref()
			.filter(|details| !details.is_deleted);
		let published = self
			.published_shift_details
			.as_ref()
			.filter(|details| !details.is_deleted);
		match (draft, published) {
			(Some(draft), Some(told)) if draft == told => {
				Some((draft, ShiftState::Published))
			}
			(Some(draft), Some(_)) => Some((draft, ShiftState::Edited)),
			(Some(draft), None) => Some((draft, ShiftState::Draft)),
			(None, Some(told)) => Some((told, ShiftState::Edited)),
			(None, None) => None,
		}
	}

	fn read(&self) -> Result<Option<Shift>> {
		let Some((details, state)) = self.standing() else {
			return None.xok();
		};
		let (Some(job), Some(since), Some(until)) =
			(&details.job_id, details.start_at, details.end_at)
		else {
			bevybail!(
				"Square does not say when the shift `{}` is and what of",
				self.id
			);
		};
		Shift {
			id: ShiftId::parse(&self.id)?,
			person: details
				.team_member_id
				.as_deref()
				.map(StaffId::parse)
				.transpose()?,
			area: AreaId::parse(job)?,
			hours: TimeRange::new(since.0, until.0)?,
			note: details.notes.clone().filter(|note| !note.is_empty()),
			state,
		}
		.xsome()
		.xok()
	}
}

impl WireTimecard {
	fn read(self) -> Result<Timesheet> {
		Timesheet {
			id: TimesheetId::parse(&self.id)?,
			person: StaffId::parse(&self.team_member_id)?,
			since: self.start_at.0,
			until: self.end_at.map(|time| time.0),
			state: match self.status.as_str() {
				"OPEN" => TimesheetState::Running,
				"CLOSED" => TimesheetState::Finished,
				_ => TimesheetState::Unknown(self.status),
			},
		}
		.xok()
	}
}

impl SquareClient {
	const SHIFTS: &'static str = "v2/labor/scheduled-shifts";
	const TIMECARDS: &'static str = "v2/labor/timecards";

	/// Every shift here, or only those of `filter`.
	pub(crate) fn every_shift(&self, filter: Json) -> Listing {
		self.labor("list shifts", Self::SHIFTS, 50, filter)
	}

	/// Every timecard here, or only those of `filter`.
	pub(crate) fn every_timecard(&self, filter: Json) -> Listing {
		self.labor("list timesheets", Self::TIMECARDS, 200, filter)
	}

	fn labor(
		&self,
		action: &'static str,
		path: &str,
		limit: u32,
		mut filter: Json,
	) -> Listing {
		filter["location_ids"] = json!([self.location]);
		Listing::search(
			action,
			format!("{path}/search"),
			json!({ "query": { "filter": filter }, "limit": limit }),
		)
	}

	async fn find_shift(
		&self,
		action: &'static str,
		shift: &ShiftId,
	) -> Result<Option<WireShift>> {
		self.find::<WireOne<WireShift>>(action, Self::SHIFTS, shift.as_str())
			.await?
			.map(|found| found.item)
			.filter(|shift| {
				shift.standing().is_some_and(|(details, _)| {
					self.is_here(details.location_id.as_ref())
				})
			})
			.xok()
	}

	async fn need_shift(
		&self,
		action: &'static str,
		shift: &ShiftId,
	) -> Result<WireShift> {
		self.find_shift(action, shift).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no shift `{shift}` at this location"),
			)
		})
	}

	/// `new` as Square takes it, its times by the clock here.
	async fn draft(&self, action: &str, new: &NewShift) -> Result<Json> {
		let zone = self.place().await?.zone;
		let time = |time: Timestamp| match time.millis() % 60_000 {
			0 => ZonedTime::new(time, zone.clone()).format_rfc3339(),
			_ => Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				"a shift of Square's starts and ends on the minute",
			)),
		};
		json!({
			"location_id": self.location,
			"job_id": new.area,
			"team_member_id": new.person,
			"start_at": time(new.hours.since)?,
			"end_at": time(new.hours.until)?,
			"notes": new.note,
		})
		.xok()
	}

	fn drafted(answer: WireOne<WireShift>) -> Result<Shift> {
		answer
			.item
			.read()?
			.ok_or_else(|| bevyhow!("Square wrote a shift and has none"))
	}

	/// Publish `shifts` together, so each person is told once.
	async fn publish_together(
		&self,
		shifts: &[WireShift],
	) -> Result<HashMap<SmolStr, WirePublishedShift>> {
		let versions = shifts
			.iter()
			.map(|shift| {
				(shift.id.to_string(), json!({ "version": shift.version }))
			})
			.collect::<serde_json::Map<_, _>>();
		let request = Request::post(format!("{}/bulk-publish", Self::SHIFTS))
			.with_json_body(&json!({
			"scheduled_shifts": versions,
			"scheduled_shift_notification_audience": "AFFECTED",
		}))?;
		let look = Resend::Once {
			look: "read the shifts, since publishing again tells staff again",
		};
		self.api
			.send("publish shifts", request, look)
			.await?
			.json::<WirePublished>()?
			.responses
			.xok()
	}

	/// What `person` is working now, whole as Square has it, so that sending it
	/// back loses nothing that is not read here.
	async fn running(&self, person: &StaffId) -> Result<Option<Json>> {
		let listing = Listing::search(
			"read who is working",
			format!("{}/search", Self::TIMECARDS),
			json!({
				"query": { "filter": {
					"team_member_ids": [person],
					"status": "OPEN",
				}},
				"limit": 10,
			}),
		);
		self.all::<Json>(&listing).await?.into_iter().next().xok()
	}

	/// `card` ended at `now`, any break of it still going ended with it. What
	/// Square alone writes is left out.
	fn ended(mut card: Json, now: &str) -> Json {
		if let Some(card) = card.as_object_mut() {
			for field in ["id", "created_at", "updated_at", "timezone"] {
				card.remove(field);
			}
		}
		let breaks = card["breaks"].as_array_mut().into_iter().flatten();
		for pause in breaks.filter(|pause| pause["end_at"].is_null()) {
			pause["end_at"] = now.into();
		}
		card["end_at"] = now.into();
		card["status"] = "CLOSED".into();
		card
	}
}

/// Together, shifts published at once must be within two weeks and no more
/// than a hundred.
fn published_together(mut shifts: Vec<WireShift>) -> Vec<Vec<WireShift>> {
	const MOST: usize = 100;
	const WITHIN: i64 = 14 * 24 * 60 * 60 * 1_000;
	let hours = |shift: &WireShift| {
		shift
			.draft_shift_details
			.as_ref()
			.and_then(|draft| Some((draft.start_at?, draft.end_at?)))
			.map(|(start, end)| (start.0.millis(), end.0.millis()))
			.unwrap_or_default()
	};
	shifts.sort_by_key(|shift| hours(shift).0);
	let mut groups = Vec::<Vec<WireShift>>::new();
	for shift in shifts {
		// less than a day long, so the last to start is not always to end
		let end = hours(&shift).1;
		match groups.last_mut() {
			Some(group)
				if group.len() < MOST
					&& group.iter().all(|held| {
						end.max(hours(held).1) - hours(&group[0]).0 <= WITHIN
					}) =>
			{
				group.push(shift)
			}
			_ => groups.push(vec![shift]),
		}
	}
	groups
}

impl StaffProvider for SquareClient {
	fn lacks(&self, ability: StaffAbility) -> Option<&'static str> {
		match ability {
			StaffAbility::ApproveTimesheets => Some(
				"a timecard is open or closed, and no call has a word for one \
				 approved",
			),
			StaffAbility::Absences => {
				Some("no call says who asked for time off, nor who has it")
			}
			StaffAbility::Unassign
			| StaffAbility::RunningTimesheets
			| StaffAbility::Keyed => None,
		}
	}

	fn people(&self, page: Option<PageCursor>) -> Reply<Paged<StaffMember>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = Listing::search(
				"list people",
				"v2/team-members/search",
				json!({
					"query": { "filter": {
						"location_ids": [this.location],
						"status": "ACTIVE",
					}},
					"limit": 200,
				}),
			);
			this.page::<WireMember>(&listing, page.as_ref())
				.await?
				.try_map(|member| {
					StaffMember {
						id: StaffId::parse(&member.id)?,
						name: member.name.full().unwrap_or(member.id),
					}
					.xok()
				})
		})
	}

	/// Each job, which Square has of the seller and of no location.
	fn areas(&self) -> Reply<Vec<RosterArea>> {
		let this = self.clone();
		Box::pin(async move {
			let workplace = this.place().await?.name;
			let listing = Listing::get("list jobs", "v2/team-members/jobs");
			this.all::<WireJob>(&listing)
				.await?
				.into_iter()
				.map(|job| {
					RosterArea {
						id: AreaId::parse(&job.id)?,
						name: job.title,
						workplace: workplace.clone(),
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
			let RosterFilter { range, people } = filter;
			let mut asked = json!({
				"start": { "end_at": range.until.format_iso8601_secs() },
				"end": { "start_at": range.since.format_iso8601_secs() },
			});
			if !people.is_empty() {
				asked["team_member_ids"] = json!(people);
				// else every shift nobody has is among theirs
				asked["assignment_status"] = "ASSIGNED".into();
			}
			let found = this
				.page::<WireShift>(&this.every_shift(asked), page.as_ref())
				.await?;
			let mut items = Vec::new();
			for shift in found.items {
				items.extend(shift.read()?);
			}
			// Square asks after what was planned or told, and one is shown
			items.retain(|shift| {
				shift.hours.since < range.until
					&& shift.hours.until > range.since
					&& (people.is_empty()
						|| shift
							.person
							.as_ref()
							.is_some_and(|person| people.contains(person)))
			});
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
			match this.find_shift("get shift", &shift).await? {
				Some(shift) => shift.read(),
				None => None.xok(),
			}
		})
	}

	fn create_shift(&self, new: NewShift, token: CallToken) -> Reply<Shift> {
		let this = self.clone();
		Box::pin(async move {
			let action = "create shift";
			let draft = this.draft(action, &new).await?;
			this.write::<WireOne<WireShift>>(
				action,
				Request::post(Self::SHIFTS),
				json!({ "scheduled_shift": {
					"draft_shift_details": Self::given(draft),
				}}),
				&token,
			)
			.await?
			.xmap(Self::drafted)
		})
	}

	/// Staff are not told of it until it is published again.
	fn update_shift(&self, shift: ShiftId, new: NewShift) -> Reply<Shift> {
		let this = self.clone();
		Box::pin(async move {
			let action = "update shift";
			let path = Self::path(action, Self::SHIFTS, shift.as_str())?;
			this.need_shift(action, &shift).await?;
			let mut draft = this.draft(action, &new).await?;
			draft["is_deleted"] = false.into();
			let request = Request::put(path).with_json_body(&json!({
				"scheduled_shift": { "draft_shift_details": draft },
			}))?;
			this.settle::<WireOne<WireShift>>(action, request)
				.await?
				.xmap(Self::drafted)
		})
	}

	/// One staff know of is off the roster once its removal is published,
	/// which tells whoever had it.
	fn remove_shift(&self, shift: ShiftId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "remove shift";
			let path = Self::path(action, Self::SHIFTS, shift.as_str())?;
			// 1. one already gone is off it
			let Some(held) = this.find_shift(action, &shift).await? else {
				return OK;
			};
			// 2. planned to be gone
			let request =
				Request::put(path.as_str()).with_json_body(&json!({
					"scheduled_shift": { "draft_shift_details": {
						"is_deleted": true,
					}},
				}))?;
			let removed = this
				.settle::<WireOne<WireShift>>(action, request)
				.await?
				.item;
			// 3. and gone for whoever was told of it
			if held.published_shift_details.is_some() {
				this.write::<IgnoredAny>(
					action,
					Request::post(format!("{path}/publish")),
					json!({ "version": removed.version }),
					&CallToken::mint(),
				)
				.await?;
			}
			OK
		})
	}

	/// By email, to whoever has one of them. One they already know of as it is
	/// is not published again.
	fn publish_shifts(
		&self,
		shifts: Vec<ShiftId>,
		_: CallToken,
	) -> Reply<Vec<Shift>> {
		let this = self.clone();
		Box::pin(async move {
			let action = "publish shifts";
			// 1. each must be there, so that none is told of the rest
			let held = async_ext::try_join_all_bounded(
				3,
				shifts.iter().map(|shift| this.need_shift(action, shift)),
			)
			.await?;
			let mut unknown = Vec::<WireShift>::new();
			for shift in &held {
				let is_told = matches!(
					shift.standing(),
					Some((_, ShiftState::Published))
				);
				if !is_told && unknown.iter().all(|held| held.id != shift.id) {
					unknown.push(shift.clone());
				}
			}
			// 2. together, for one email to each
			let mut published = HashMap::<SmolStr, WireShift>::default();
			for group in published_together(unknown) {
				let mut answers = this.publish_together(&group).await?;
				for shift in group {
					let answer = answers.remove(&shift.id);
					let refused = match answer {
						Some(WirePublishedShift {
							scheduled_shift: Some(shift),
							..
						}) => {
							published.insert(shift.id.clone(), shift);
							continue;
						}
						Some(answer) => answer.errors.into_iter().next(),
						None => None,
					};
					let failure = ApiFailure::new(
						ApiFailureKind::Unknown,
						"Square did not say why",
					);
					let mut failure = match refused {
						Some(refused) => refused.blame(failure),
						None => failure,
					};
					failure.message = format!(
						"the shift `{}` was not published, and others asked \
						 for with it may have been: {}",
						shift.id, failure.message
					);
					return Err(ApiError {
						product: Square::ID.into(),
						action: action.into(),
						failure,
					}
					.into());
				}
			}
			// 3. as each now stands, in the order asked
			held.into_iter()
				.map(|shift| {
					published
						.get(&shift.id)
						.unwrap_or(&shift)
						.read()?
						.ok_or_else(|| {
							bevyhow!(
								"the shift `{}` was removed as it was \
								 published",
								shift.id
							)
						})
				})
				.collect()
		})
	}

	/// Those still running first, no end being known of one.
	fn timesheets(
		&self,
		filter: RosterFilter,
		page: Option<PageCursor>,
	) -> Reply<Paged<Timesheet>> {
		const RUNNING: u32 = 0;
		const FINISHED: u32 = 1;
		let this = self.clone();
		Box::pin(async move {
			let RosterFilter { range, people } = filter;
			let now = Timestamp::now();
			// 1. which of the two this page is of
			let PartPage { mut part, cursor } = PartPage::read(page)?;
			if range.since >= now {
				part = FINISHED;
			}
			let mut asked = json!({
				"start": { "end_at": range.until.format_iso8601_secs() },
			});
			if !people.is_empty() {
				asked["team_member_ids"] = json!(people);
			}
			match part {
				RUNNING => asked["status"] = "OPEN".into(),
				_ => {
					asked["status"] = "CLOSED".into();
					asked["end"] = json!({
						"start_at": range.since.format_iso8601_secs(),
					});
				}
			}
			// 2. a page of it
			let found = this
				.page::<WireTimecard>(
					&this.every_timecard(asked),
					cursor.as_ref(),
				)
				.await?;
			let mut items = found
				.items
				.into_iter()
				.map(WireTimecard::read)
				.collect::<Result<Vec<_>>>()?;
			items.retain(|sheet| {
				sheet.since < range.until
					&& sheet.until.unwrap_or(now) > range.since
			});
			// 3. and where to go on
			let next = match &found.next {
				Some(next) => Some(PartPage::write(part, Some(next))),
				None if part == RUNNING => {
					Some(PartPage::write(FINISHED, None))
				}
				None => None,
			};
			Paged { items, next }.xok()
		})
	}

	/// At the job's title and no rate: what it pays is not read here, so it is
	/// for somebody in Square to say.
	fn clock_on(&self, person: StaffId, area: AreaId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "clock on";
			let already = || StaffError::AlreadyClocked { on: true };
			let place = this.place().await?;
			let listing = Listing::get("list jobs", "v2/team-members/jobs");
			let job = this
				.all::<WireJob>(&listing)
				.await?
				.into_iter()
				.find(|job| job.id == area.as_str())
				.ok_or_else(|| {
					Self::failure(
						action,
						ApiFailureKind::NotFound,
						format!("there is no job `{area}`"),
					)
				})?;
			if this.running(&person).await?.is_some() {
				return Err(already().into());
			}
			let now = ZonedTime::new(Timestamp::now(), place.zone);
			let started = this
				.write::<IgnoredAny>(
					action,
					Request::post(Self::TIMECARDS),
					json!({ "timecard": {
						"location_id": this.location,
						"team_member_id": person,
						"start_at": now.format_rfc3339()?,
						"wage": { "title": job.title },
					}}),
					&CallToken::mint(),
				)
				.await;
			match started {
				// somebody else clocked them on just now
				Err(err)
					if Self::refusal(&err) == Some(ApiFailureKind::Invalid)
						&& matches!(
							this.running(&person).await,
							Ok(Some(_))
						) =>
				{
					Err(already().into())
				}
				Err(err) => Err(err),
				Ok(_) => OK,
			}
		})
	}

	fn clock_off(&self, person: StaffId) -> Reply {
		const TRIES: usize = 3;
		let this = self.clone();
		Box::pin(async move {
			let action = "clock off";
			let place = this.place().await?;
			let mut tries = 0;
			loop {
				// 1. what they are working, and that it is here
				let Some(card) = this.running(&person).await? else {
					return match tries {
						0 => {
							Err(StaffError::AlreadyClocked { on: false }.into())
						}
						// it was this that did it, and only its answer was lost
						_ => OK,
					};
				};
				let WireTimecard {
					id, location_id, ..
				} = WireTimecard::deserialize(&card)?;
				if !this.is_here(location_id.as_ref()) {
					return Err(Self::failure(
						action,
						ApiFailureKind::Invalid,
						"they are working at another of the seller's locations",
					));
				}
				// 2. ended, unless it was changed since it was read
				let now = ZonedTime::new(Timestamp::now(), place.zone.clone())
					.format_rfc3339()?;
				let request =
					Request::put(Self::path(action, Self::TIMECARDS, &id)?)
						.with_json_body(&json!({
							"timecard": Self::ended(card, &now),
						}))?;
				tries += 1;
				match this.settle::<IgnoredAny>(action, request).await {
					Err(err)
						if tries < TRIES
							&& Self::refusal(&err)
								== Some(ApiFailureKind::Conflict) => {}
					Err(err) => return Err(err),
					Ok(_) => return OK,
				}
			}
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn shift(draft: Json, published: Json) -> WireShift {
		serde_json::from_value(json!({
			"id": "K0YH4CV5462JB",
			"version": 1,
			"draft_shift_details": draft,
			"published_shift_details": published,
		}))
		.unwrap()
	}

	fn details(notes: &str, is_deleted: bool) -> Json {
		json!({ "job_id": "JOB", "notes": notes, "is_deleted": is_deleted })
	}

	/// One staff know of stands until they are told that it does not.
	#[beet::test]
	fn says_how_far_a_shift_is_known() {
		let state = |draft: Json, published: Json| {
			shift(draft, published)
				.standing()
				.map(|(details, state)| (details.notes.clone().unwrap(), state))
		};
		let found =
			|notes: &str, state: ShiftState| Some((notes.to_string(), state));
		state(details("new", false), Json::Null)
			.xpect_eq(found("new", ShiftState::Draft));
		state(details("told", false), details("told", false))
			.xpect_eq(found("told", ShiftState::Published));
		state(details("new", false), details("told", false))
			.xpect_eq(found("new", ShiftState::Edited));
		state(details("told", true), details("told", false))
			.xpect_eq(found("told", ShiftState::Edited));
		state(details("told", true), details("told", true)).xpect_none();
		state(details("new", true), Json::Null).xpect_none();
	}

	#[beet::test]
	fn publishes_two_weeks_at_once() {
		let day = |day: u32| {
			let details = json!({
				"start_at": format!("2026-12-{day:02}T09:00:00-08:00"),
				"end_at": format!("2026-12-{day:02}T17:00:00-08:00"),
			});
			shift(details, Json::Null)
		};
		published_together(vec![day(20), day(1), day(14), day(15), day(2)])
			.into_iter()
			.map(|group| group.len())
			.collect::<Vec<_>>()
			.xpect_eq(vec![3, 2]);
		published_together(vec![day(1); 101]).len().xpect_eq(2);
	}

	/// What somebody earns goes back as it came, and is read by nothing.
	#[beet::test]
	fn keeps_a_wage_it_does_not_read() {
		let wage = json!({
			"title": "Barista",
			"hourly_rate": { "amount": 1_100, "currency": "USD" },
		});
		let ended = SquareClient::ended(
			json!({
				"id": "X714F3HA6D1PT",
				"team_member_id": "ormj0jJJZ5OZIzxrZYJI",
				"start_at": "2026-12-01T09:00:00-08:00",
				"wage": wage,
				"breaks": [{ "start_at": "2026-12-01T12:00:00-08:00" }],
				"status": "OPEN",
				"version": 3,
			}),
			"2026-12-01T17:00:00-08:00",
		);
		ended["wage"].xpect_eq(wage);
		ended["version"].xpect_eq(json!(3));
		ended["end_at"].xpect_eq(json!("2026-12-01T17:00:00-08:00"));
		ended["breaks"][0]["end_at"]
			.xpect_eq(json!("2026-12-01T17:00:00-08:00"));
		ended.get("id").xpect_none();
	}
}
