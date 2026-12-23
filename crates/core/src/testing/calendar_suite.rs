//! The suite of [`Calendars`].
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`Calendars`].
#[derive(Debug, Clone)]
pub struct CalendarMockIds {
	/// A calendar the person may write.
	pub calendar: CalendarId,
	/// A time holding at least three pages of events, among them an occurrence
	/// of a series, one of whole days, one that takes up no time and one that
	/// began before it. An event ends the instant it starts and another starts
	/// the instant it ends, neither being in it. Where the adapter itself drops
	/// those, one page before the last holds nothing else, so it answers an
	/// empty page.
	pub during: TimeRange,
	/// The events touching `during`.
	pub events: Vec<CalendarEventId>,
	/// A Monday from which on the calendar holds nothing.
	pub free: Date,
	/// The person's own address, as an attendee.
	pub address: SmolStr,
	/// An event the person is invited to by somebody else and has not answered,
	/// with another attendee who has. Any at all where the product lacks
	/// [`CalendarAbility::Respond`].
	pub invited: CalendarEventId,
	/// An event of the person's own whose first attendee has accepted.
	pub attended: CalendarEventId,
	/// Somebody whose busy time the person may see, who is busy within
	/// `during`.
	pub seen: SmolStr,
	/// Somebody whose busy time the person may not.
	pub unseen: SmolStr,
}

impl ContractSuite for Calendars {
	type MockIds = CalendarMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let checks = ContractChecks::new(&mock);
			let calendars = checks.ok("list", handle.list().await)?;
			let Some(calendar) = calendars
				.iter()
				.find(|calendar| calendar.id == ids.calendar)
			else {
				bevybail!("`list` did not give the calendar of its mock");
			};
			let suite = CalendarSuite {
				zone: calendar.zone.clone(),
				checks,
				handle,
				ids,
			};
			suite.calendars(&calendars).await?;
			suite.listings().await?;
			suite.busy().await?;
			suite.busy_of().await?;
			match suite.handle.supports(CalendarAbility::Write) {
				true => {
					suite.reads_one().await?;
					suite.creates().await?;
					suite.repeats().await?;
					suite.updates().await?;
					suite.attendees().await?;
					suite.conditions().await?;
					suite.removes().await?;
					suite.settles().await?;
				}
				false => suite.writes_nothing().await?,
			}
			suite.responds().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

/// The days a series is on, which a mock expands as its vendor would.
pub struct MockSeries;

impl MockSeries {
	/// The days of `rule` from `first`, one of them, until `before`.
	pub fn days(rule: &Recurrence, first: Date, before: Date) -> Vec<Date> {
		let most = match rule.ends {
			RecurrenceEnd::After { occurrences } => occurrences as usize,
			_ => usize::MAX,
		};
		let before = match rule.ends {
			RecurrenceEnd::On(last) => before.min(last.add_days(1)),
			_ => before,
		};
		(0..first.days_until(before).max(0))
			.map(|days| first.add_days(days))
			.filter(|day| Self::is_on(rule, first, *day))
			.take(most)
			.collect()
	}

	fn is_on(rule: &Recurrence, first: Date, day: Date) -> bool {
		let (first_year, first_month, _) = first.civil();
		let (year, month, day_of_month) = day.civil();
		let monday =
			|date: Date| date.days() - (Weekday::of(date) as usize as i64);
		let months =
			(year - first_year) * 12 + month as i64 - first_month as i64;
		let every = |count: i64| count % rule.interval as i64 == 0;
		let is_nth = |week: &WeekOfMonth, weekday: &Weekday| {
			let is_week = match week {
				WeekOfMonth::Last => day.add_days(7).civil().1 != month,
				week => (day_of_month as i32 - 1) / 7 + 1 == week.ordinal(),
			};
			is_week && Weekday::of(day) == *weekday
		};
		match &rule.frequency {
			Frequency::Daily => every(first.days_until(day)),
			Frequency::Weekly { days } => {
				every((monday(day) - monday(first)) / 7)
					&& days.contains(&Weekday::of(day))
			}
			Frequency::MonthlyOnDay { day: on } => {
				every(months) && day_of_month == *on as u32
			}
			Frequency::MonthlyOnWeekday { week, day: on } => {
				every(months) && is_nth(week, on)
			}
			Frequency::YearlyOnDay { month: of, day: on } => {
				every(year - first_year)
					&& month == *of as u32
					&& day_of_month == *on as u32
			}
			Frequency::YearlyOnWeekday {
				month: of,
				week,
				day: on,
			} => {
				every(year - first_year)
					&& month == *of as u32
					&& is_nth(week, on)
			}
		}
	}
}

struct CalendarSuite {
	checks: ContractChecks,
	handle: Calendars,
	ids: CalendarMockIds,
	/// The calendar's own.
	zone: TimeZoneId,
}

impl CalendarSuite {
	/// How long after `free` the suite writes in.
	const DAYS: i64 = 120;

	/// Each calendar once, by a name.
	async fn calendars(&self, calendars: &[Calendar]) -> Result {
		for (index, calendar) in calendars.iter().enumerate() {
			if calendars[..index].iter().any(|one| one.id == calendar.id) {
				bevybail!("`list` names `{}` twice", calendar.id);
			}
			self.expect("list", "name of each", !calendar.name.is_empty())?;
			if calendar.id == self.ids.calendar {
				let is_writable = calendar.access == CalendarAccess::Write;
				let writes = self.handle.supports(CalendarAbility::Write);
				self.expect("list", "access", is_writable == writes)?;
			}
		}
		self.checks.read("list", || self.handle.list()).await
	}

	/// Every event of a time and no other, over all its pages.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let calendar = || ids.calendar.clone();
		// 1. those there are
		let events = checks
			.pages("events", |page| handle.events(calendar(), ids.during, page))
			.await?;
		self.expect_events("events", &events, &ids.events)?;
		for event in &events {
			if !event.span.touches(&ids.during, &self.zone)? {
				bevybail!("`events` gave `{}`, outside its time", event.id);
			}
		}
		// 2. of each kind
		let has = |what, fits: &dyn Fn(&CalendarEvent) -> bool| match events
			.iter()
			.any(fits)
		{
			true => OK,
			false => bevybail!("`events` gave none {what}, which its mock has"),
		};
		has("of whole days", &|event| {
			matches!(event.span, EventSpan::Days(_))
		})?;
		has("that takes no time", &|event| !event.is_busy)?;
		has("of a series", &|event| event.series.is_some())?;
		let is_expanded = events.iter().all(|event| event.repeats.is_none());
		self.expect("events", "occurrences apart", is_expanded)?;
		// 3. those of half that time
		let half = TimeRange {
			since: ids.during.since,
			until: Timestamp::from_millis(
				(ids.during.since.millis() + ids.during.until.millis()) / 2,
			),
		};
		let mut within = Vec::new();
		for event in &events {
			if event.span.touches(&half, &self.zone)? {
				within.push(event.id.clone());
			}
		}
		let found = self.events(half).await?;
		self.expect_events("events` of half its time", &found, &within)?;
		// 4. each way it is refused
		let ask = || handle.events(calendar(), ids.during, None);
		checks.read("events", ask).await?;
		checks.missing_parent("events", ask).await
	}

	/// Busy where an event takes up its time and nowhere else.
	async fn busy(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let ask = || handle.busy(ids.calendar.clone(), ids.during);
		let asked = Timestamp::now();
		let busy = checks.ok("busy", ask().await)?;
		// 1. as the events are
		let mut taken = Vec::new();
		for event in self.events(ids.during).await? {
			if event.is_busy && event.status != EventStatus::Canceled {
				taken.push(event.span.range_in(&self.zone)?);
			}
		}
		let taken = BusyTimes::merged(taken, busy.as_of).times;
		let within = |times: &[TimeRange]| {
			times
				.iter()
				.map(|time| TimeRange {
					since: time.since.max(ids.during.since),
					until: time.until.min(ids.during.until),
				})
				.filter(|time| time.since < time.until)
				.collect::<Vec<_>>()
		};
		if within(&busy.times) != within(&taken) {
			bevybail!(
				"`busy` gave {:?}, where the events take up {taken:?}",
				busy.times
			);
		}
		let merged = BusyTimes::merged(busy.times.clone(), busy.as_of);
		self.expect("busy", "times merged and in order", merged == busy)?;
		// 2. as of when
		if handle.supports(CalendarAbility::Live) {
			let is_now = busy.as_of.millis() >= asked.millis() - 1_000;
			self.expect("busy", "answer as of now", is_now)?;
		}
		// 3. and so free, or not
		let (is_free, _) = checks.ok(
			"busy",
			handle.is_free(ids.calendar.clone(), ids.during).await,
		)?;
		self.expect("busy", "events", !is_free)?;
		let week = self.range(0, 7)?;
		let (is_free, _) = checks
			.ok("busy", handle.is_free(ids.calendar.clone(), week).await)?;
		self.expect("busy", "free week", is_free)?;
		// 4. each way it is refused
		checks.read("busy", ask).await?;
		checks.missing_parent("busy", ask).await
	}

	/// Other people's, where the person may look.
	async fn busy_of(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = handle.supports(CalendarAbility::BusyOf);
		let addresses = vec![ids.unseen.clone(), ids.seen.clone()];
		let ask = || handle.busy_of(addresses.clone(), ids.during);
		let Some(busy) = checks.ability("busy of", has, ask()).await? else {
			return OK;
		};
		let is_each = busy.iter().map(|one| &one.address).eq(&addresses);
		self.expect("busy of", "address of each, in order", is_each)?;
		let is_hidden = busy[0].busy.is_none();
		self.expect("busy of", "`None` for one unseen", is_hidden)?;
		let is_busy = busy[1].busy.as_ref().is_some_and(|busy| {
			!busy.is_free(&ids.during)
				&& BusyTimes::merged(busy.times.clone(), busy.as_of) == *busy
		});
		self.expect("busy of", "times of one seen", is_busy)?;
		checks.read("busy of", ask).await
	}

	/// One event reads as it was listed.
	async fn reads_one(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		for listed in self.events(ids.during).await? {
			let event = self.read("event", &listed.id).await?;
			if event != listed {
				bevybail!(
					"`event` gave {event:?}, where `events` has {listed:?}"
				);
			}
			if let Some(series) = &listed.series {
				let series = self.read("event", series).await?;
				let is_whole =
					series.repeats.is_some() && series.series.is_none();
				self.expect("event", "series", is_whole)?;
			}
		}
		let ask = || handle.event(ids.calendar.clone(), ids.events[0].clone());
		checks.read("event", ask).await?;
		checks.missing("event", ask).await
	}

	/// An event is kept as it was written, once for each token.
	async fn creates(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. with everything one may have, for each notice that may be given
		let mut notices = Vec::new();
		for (notice, ability) in [
			(Notice::Send, CalendarAbility::Invites),
			(Notice::Silent, CalendarAbility::SilentWrites),
		] {
			let act = checks.next_act();
			let new = NewEvent {
				description: "Bring the\nseedlings.".into(),
				location: "The shed".into(),
				is_busy: false,
				attendees: vec![
					Self::attendee("wren@example.com", AttendeeRole::Required),
					Self::attendee("finch@example.com", AttendeeRole::Optional),
				],
				..self.new_event(act)?
			};
			let created = checks
				.ability(
					"create` with attendees",
					handle.supports(ability),
					handle.create(
						ids.calendar.clone(),
						new.clone(),
						notice,
						CallToken::mint(),
					),
				)
				.await?;
			match created {
				Some(created) => {
					notices.push(notice);
					self.expect_kept(&created, &new)?;
					let read = self.read("event", &created.id).await?;
					self.expect_kept(&read, &new)?;
				}
				None => {
					let count = self.count(Self::title(act)).await?;
					self.expect("create", "refusal", count == 0)?;
				}
			}
		}
		if notices.is_empty() {
			bevybail!(
				"declare `Invites` or `SilentWrites`: a product that writes \
				 tells people or does not"
			);
		}
		// 2. of whole days, and in another zone than the calendar's
		let day = ids.free.add_days(20);
		let abroad = TimeZoneId::parse("America/New_York")?;
		let abroad = |hour: u8| {
			ZonedTime::from_local(
				&format!("{day}T{hour:02}:30"),
				abroad.clone(),
			)
		};
		for span in [
			EventSpan::Days(DateRange::days(day, day)?),
			EventSpan::Days(DateRange::days(day, day.add_days(2))?),
			EventSpan::Times(TimeSpan::new(abroad(9)?, abroad(11)?)?),
		] {
			let new = NewEvent {
				span,
				..self.new_event(checks.next_act())?
			};
			let created = self.create(new.clone()).await?;
			let read = self.read("event", &created.id).await?;
			self.expect_kept(&read, &new)?;
		}
		// 3. once
		checks
			.act(
				"create",
				handle.supports(CalendarAbility::Keyed),
				|act, token| match self.new_event(act) {
					Ok(new) => handle.create(
						ids.calendar.clone(),
						new,
						self.notice(),
						token,
					),
					Err(err) => Box::pin(async move { Err(err) }),
				},
				|act| self.count(Self::title(act)),
			)
			.await
	}

	/// A series is expanded by the product, and its rule reads as it was
	/// written.
	async fn repeats(&self) -> Result {
		let first = self.ids.free;
		// 1. on the days it says
		let rule = Recurrence {
			frequency: Frequency::Weekly {
				days: vec![Weekday::Monday, Weekday::Wednesday],
			},
			interval: 2,
			ends: RecurrenceEnd::After { occurrences: 5 },
		};
		let (series, found) = self.series(rule).await?;
		self.expect_days("events` of a series", &found, &[0, 2, 14, 16, 28])?;
		let is_its = found.iter().all(|one| {
			one.series.as_ref() == Some(&series) && one.repeats.is_none()
		});
		self.expect("events", "series of each occurrence", is_its)?;
		// 2. until the last day it may start, that day included
		let rule = Recurrence {
			frequency: Frequency::Daily,
			interval: 3,
			ends: RecurrenceEnd::On(first.add_days(6)),
		};
		let (_, found) = self.series(rule).await?;
		self.expect_days("events` until a day", &found, &[0, 3, 6])?;
		// 3. every other kind
		let (_, month, day) = first.civil();
		let (month, day) = (month as u8, day as u8);
		let week = match (day - 1) / 7 {
			0 => WeekOfMonth::First,
			1 => WeekOfMonth::Second,
			2 => WeekOfMonth::Third,
			_ => WeekOfMonth::Fourth,
		};
		let weekday = Weekday::Monday;
		for frequency in [
			Frequency::MonthlyOnDay { day },
			Frequency::MonthlyOnWeekday { week, day: weekday },
			Frequency::YearlyOnDay { month, day },
			Frequency::YearlyOnWeekday {
				month,
				week,
				day: weekday,
			},
		] {
			self.series(Recurrence {
				frequency,
				interval: 1,
				ends: RecurrenceEnd::After { occurrences: 2 },
			})
			.await?;
		}
		OK
	}

	/// What an update names is changed, and nothing else.
	async fn updates(&self) -> Result {
		let created =
			self.create(self.new_event(self.checks.next_act())?).await?;
		let span = self.span(9, 14)?;
		// 1. each field alone
		let mut expected = self.read("event", &created.id).await?;
		type SetField = fn(&mut EventUpdate, &mut CalendarEvent, &EventSpan);
		let changes: [(&str, SetField); 6] = [
			("title", |update, event, _| {
				event.title = "Renamed".into();
				update.title = Some(event.title.clone());
			}),
			("description", |update, event, _| {
				event.description = "Rewritten".into();
				update.description = Some(event.description.clone());
			}),
			("location", |update, event, _| {
				event.location = "The barn".into();
				update.location = Some(event.location.clone());
			}),
			("location cleared", |update, event, _| {
				event.location = String::new();
				update.location = Some(String::new());
			}),
			("busy", |update, event, _| {
				event.is_busy = false;
				update.is_busy = Some(false);
			}),
			("span", |update, event, span| {
				event.span = span.clone();
				update.span = Some(span.clone());
			}),
		];
		for (field, set) in changes {
			let mut update = EventUpdate::default();
			set(&mut update, &mut expected, &span);
			let updated = self.update(&created.id, update).await?;
			let read = self.read("event", &created.id).await?;
			for event in [updated, read] {
				expected.revision = event.revision.clone();
				if event != expected {
					bevybail!(
						"`update` of the {field} left {event:?}, not \
						 {expected:?}"
					);
				}
			}
		}
		// 2. from a time to whole days and back
		let day = self.ids.free.add_days(10);
		let days = EventSpan::Days(DateRange::days(day, day)?);
		for span in [days, span] {
			let update = EventUpdate {
				span: Some(span.clone()),
				..default()
			};
			self.update(&created.id, update).await?;
			let read = self.read("event", &created.id).await?;
			self.expect("update", "span", read.span == span)?;
		}
		// 3. one occurrence and no other
		let (series, found) = self
			.series(Recurrence {
				frequency: Frequency::Daily,
				interval: 1,
				ends: RecurrenceEnd::After { occurrences: 3 },
			})
			.await?;
		let title = "Only this one".to_string();
		let update = EventUpdate {
			title: Some(title.clone()),
			..default()
		};
		self.update(&found[1].id, update).await?;
		let after = self.of_series(&series).await?;
		let titles = after.iter().map(|event| &event.title);
		let is_alone = titles.eq([&found[0].title, &title, &found[2].title]);
		self.expect("update` of an occurrence", "others as they were", {
			is_alone && self.read("event", &series).await?.title != title
		})?;
		// 4. the whole series
		let title = "All of them".to_string();
		let update = EventUpdate {
			title: Some(title.clone()),
			..default()
		};
		self.update(&series, update).await?;
		let after = self.of_series(&series).await?;
		self.expect("update` of a series", "its occurrences", {
			after.len() == 3
				&& after.iter().filter(|event| event.title == title).count()
					>= 2
		})?;
		// 5. one that is not there
		self.checks
			.missing_parent("update", || {
				self.handle.update(
					self.ids.calendar.clone(),
					created.id.clone(),
					EventUpdate {
						title: Some("Gone".into()),
						..default()
					},
					None,
					self.notice(),
				)
			})
			.await
	}

	/// People are invited and uninvited, the others keeping their answers.
	async fn attendees(&self) -> Result {
		let id = &self.ids.attended;
		let before = self.read("event", id).await?;
		let Some(first) = before
			.attendees
			.first()
			.filter(|attendee| attendee.response == AttendeeResponse::Accepted)
		else {
			bevybail!("have the first attendee of `attended` accept");
		};
		let robin = Self::attendee("lark@example.com", AttendeeRole::Required);
		// 1. one more, another there already being no news
		let update = EventUpdate {
			invite: vec![robin.clone(), EventAttendee {
				response: AttendeeResponse::Waiting,
				..first.clone()
			}],
			..default()
		};
		self.update(id, update).await?;
		let mut expected = before.attendees.clone();
		expected.push(robin.clone());
		let read = self.read("event", id).await?;
		self.expect("update` that invites", "attendees", {
			read.attendees == expected
		})?;
		// 2. and gone again, twice over
		for _ in 0..2 {
			let update = EventUpdate {
				uninvite: vec![robin.address.to_uppercase().into()],
				..default()
			};
			self.update(id, update).await?;
			let read = self.read("event", id).await?;
			self.expect("update` that uninvites", "attendees", {
				read.attendees == before.attendees
			})?;
		}
		OK
	}

	/// A write is refused where the event moved on.
	async fn conditions(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = handle.supports(CalendarAbility::ConditionalWrites);
		let created = self.create(self.new_event(checks.next_act())?).await?;
		let revision = match &created.revision {
			Some(revision) => revision.clone(),
			None if !has => EventRevision::parse("none")?,
			None => bevybail!("`create` did not give its event's revision"),
		};
		let update = |title: &str, revision: &EventRevision| {
			let update = EventUpdate {
				title: Some(title.into()),
				..default()
			};
			handle.update(
				ids.calendar.clone(),
				created.id.clone(),
				update,
				Some(revision.clone()),
				self.notice(),
			)
		};
		let remove = || {
			handle.remove(
				ids.calendar.clone(),
				created.id.clone(),
				Some(revision.clone()),
				self.notice(),
			)
		};
		// 1. at the revision it is at
		let what = "update` with `unless_changed";
		let Some(updated) = checks
			.ability(what, has, update("First", &revision))
			.await?
		else {
			let what = "remove` with `unless_changed";
			checks.ability(what, has, remove()).await?;
			let left = self.read("event", &created.id).await?;
			return self.expect(what, "refusal", left == created);
		};
		let is_new = updated.revision.is_some()
			&& updated.revision.as_ref() != Some(&revision);
		self.expect(what, "new revision", is_new)?;
		// 2. at the one before
		let changed = CalendarError::Changed {
			event: created.id.clone(),
		};
		let is_changed = |err: Option<BevyError>| {
			err.is_some_and(|err| {
				err.downcast_ref::<CalendarError>() == Some(&changed)
			})
		};
		let refused = update("Second", &revision).await.err();
		self.expect(what, "`Changed`", is_changed(refused))?;
		let what = "remove` with `unless_changed";
		let refused = remove().await.err();
		self.expect(what, "`Changed`", is_changed(refused))?;
		let left = self.read("event", &created.id).await?;
		self.expect(what, "refusal", left.title == "First")
	}

	/// What is removed is gone, and removing it again is no failure.
	async fn removes(&self) -> Result {
		let created =
			self.create(self.new_event(self.checks.next_act())?).await?;
		// 1. an event
		for _ in 0..2 {
			self.remove(&created.id).await?;
			let left = self.find(&created.id).await?;
			self.expect("remove", "absence", left.is_none())?;
			let count = self.count(created.title.clone()).await?;
			self.expect("remove", "absence from `events`", count == 0)?;
		}
		// 2. one occurrence and no other
		let (series, found) = self
			.series(Recurrence {
				frequency: Frequency::Daily,
				interval: 1,
				ends: RecurrenceEnd::After { occurrences: 3 },
			})
			.await?;
		self.remove(&found[1].id).await?;
		let left = self.of_series(&series).await?;
		self.expect_days("remove` of an occurrence", &left, &[0, 2])?;
		let gone = self.find(&found[1].id).await?;
		self.expect("remove` of an occurrence", "absence", gone.is_none())?;
		// 3. the series
		self.remove(&series).await?;
		let left = self.of_series(&series).await?;
		self.expect("remove` of a series", "absence", left.is_empty())
	}

	/// A change whose reply is lost or malformed is done, or says that it may
	/// be, and is never refused for having been done itself.
	async fn settles(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. an event for each act, changed only while it is at the revision it
		// was created at where that is asked for
		let calendar = || ids.calendar.clone();
		let notice = self.notice();
		let made =
			Arc::new(Mutex::new(HashMap::<usize, CalendarEvent>::default()));
		let ready = |act| -> Reply {
			let (made, handle, calendar) =
				(made.clone(), handle.clone(), calendar());
			let new = self.new_event(act);
			Box::pin(async move {
				let token = CallToken::mint();
				let event =
					handle.create(calendar, new?, notice, token).await?;
				made.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.insert(act, event);
				OK
			})
		};
		let event = |act| {
			made.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.get(&act)
				.cloned()
				.ok_or_else(|| bevyhow!("no event was created for act {act}"))
		};
		let find = |act| -> Reply<Option<CalendarEvent>> {
			let (event, handle, calendar) =
				(event(act), handle.clone(), calendar());
			Box::pin(async move { handle.event(calendar, event?.id).await })
		};
		let has = handle.supports(CalendarAbility::ConditionalWrites);
		for is_guarded in [false].into_iter().chain(has.then_some(true)) {
			let revision = move |event: &CalendarEvent| match is_guarded {
				true => event.revision.clone(),
				false => None,
			};
			// 2. another title
			let title = |act| format!("Found again {act}");
			checks
				.settles(
					"update",
					ready,
					|act| {
						let (event, handle, calendar) =
							(event(act), handle.clone(), calendar());
						Box::pin(async move {
							let event = event?;
							let revision = revision(&event);
							let update = EventUpdate {
								title: Some(title(act)),
								..default()
							};
							handle
								.update(
									calendar, event.id, update, revision,
									notice,
								)
								.await
						})
					},
					|act| {
						let found = find(act);
						Box::pin(async move {
							found
								.await?
								.is_some_and(|event| event.title == title(act))
								.xok()
						})
					},
				)
				.await?;
			// 3. a removal
			checks
				.settles(
					"remove",
					ready,
					|act| {
						let (event, handle, calendar) =
							(event(act), handle.clone(), calendar());
						Box::pin(async move {
							let event = event?;
							let revision = revision(&event);
							handle
								.remove(calendar, event.id, revision, notice)
								.await
						})
					},
					|act| {
						let found = find(act);
						Box::pin(async move { found.await?.is_none().xok() })
					},
				)
				.await?;
		}
		OK
	}

	/// Each write says it is lacking.
	async fn writes_nothing(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let id = ids.events[0].clone();
		let calendar = || ids.calendar.clone();
		checks
			.ability("event", false, handle.event(calendar(), id.clone()))
			.await?;
		let new = self.new_event(checks.next_act())?;
		let notice = Notice::Silent;
		let created = handle.create(calendar(), new, notice, CallToken::mint());
		checks.ability("create", false, created).await?;
		let updated =
			handle.update(calendar(), id.clone(), default(), None, notice);
		checks.ability("update", false, updated).await?;
		let removed = handle.remove(calendar(), id, None, notice);
		checks.ability("remove", false, removed).await?;
		OK
	}

	/// The person's own answer, and nobody else's.
	async fn responds(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = handle.supports(CalendarAbility::Respond);
		let ask = |response| {
			handle.respond(
				ids.calendar.clone(),
				ids.invited.clone(),
				response,
				self.notice(),
			)
		};
		let answer = ask(AttendeeResponse::Accepted);
		if checks.ability("respond", has, answer).await?.is_none() {
			return OK;
		}
		let others = |event: &CalendarEvent| {
			event
				.attendees
				.iter()
				.filter(|one| !one.address.eq_ignore_ascii_case(&ids.address))
				.cloned()
				.collect::<Vec<_>>()
		};
		let before = others(&self.read("event", &ids.invited).await?);
		let is_answered = before
			.iter()
			.any(|other| other.response != AttendeeResponse::Waiting);
		if !is_answered {
			bevybail!("give `invited` of the mock another who has answered");
		}
		for response in [
			AttendeeResponse::Tentative,
			AttendeeResponse::Declined,
			AttendeeResponse::Accepted,
		] {
			checks.ok("respond", ask(response.clone()).await)?;
			let event = self.read("event", &ids.invited).await?;
			let own = event
				.attendees
				.iter()
				.find(|one| one.address.eq_ignore_ascii_case(&ids.address));
			let is_kept = own.is_some_and(|own| own.response == response);
			self.expect("respond", "answer", is_kept)?;
			self.expect("respond", "others' answers", {
				others(&event) == before
			})?;
		}
		checks
			.missing_parent("respond", || ask(AttendeeResponse::Accepted))
			.await
	}

	// ---- what the checks are made of ----

	/// The title of the act of this number, unlike any the mock holds.
	fn title(act: usize) -> String { format!("Conformance event {act}") }

	/// From one hour until the next, `days` after `free`, by the calendar's
	/// clock.
	fn span(&self, days: i64, hour: u8) -> Result<EventSpan> {
		let day = self.ids.free.add_days(days);
		let time = |hour: u8| {
			ZonedTime::from_local(
				&format!("{day}T{hour:02}:00"),
				self.zone.clone(),
			)
		};
		EventSpan::Times(TimeSpan::new(time(hour)?, time(hour + 1)?)?).xok()
	}

	/// Whole days from `free`.
	fn range(&self, from: i64, to: i64) -> Result<TimeRange> {
		let start = |days| {
			let day = self.ids.free.add_days(days);
			ZonedTime::start_of_day(day, self.zone.clone())
		};
		TimeRange::new(start(from)?.at, start(to)?.at)
	}

	/// A plain event of an hour.
	fn new_event(&self, act: usize) -> Result<NewEvent> {
		NewEvent {
			title: Self::title(act),
			description: String::new(),
			location: String::new(),
			span: self.span(0, 9)?,
			is_busy: true,
			attendees: Vec::new(),
			repeats: None,
		}
		.xok()
	}

	fn attendee(address: &str, role: AttendeeRole) -> EventAttendee {
		EventAttendee {
			address: address.into(),
			name: Some("Wren Ash".into()),
			role,
			response: AttendeeResponse::Waiting,
		}
	}

	/// One the product takes with attendees too.
	fn notice(&self) -> Notice {
		match self.handle.supports(CalendarAbility::SilentWrites) {
			true => Notice::Silent,
			false => Notice::Send,
		}
	}

	async fn create(&self, new: NewEvent) -> Result<CalendarEvent> {
		let created = self
			.handle
			.create(
				self.ids.calendar.clone(),
				new,
				self.notice(),
				CallToken::mint(),
			)
			.await;
		self.checks.ok("create", created)
	}

	async fn update(
		&self,
		event: &CalendarEventId,
		update: EventUpdate,
	) -> Result<CalendarEvent> {
		self.handle
			.update(
				self.ids.calendar.clone(),
				event.clone(),
				update,
				None,
				self.notice(),
			)
			.await
	}

	async fn remove(&self, event: &CalendarEventId) -> Result {
		self.handle
			.remove(
				self.ids.calendar.clone(),
				event.clone(),
				None,
				self.notice(),
			)
			.await
	}

	async fn find(
		&self,
		event: &CalendarEventId,
	) -> Result<Option<CalendarEvent>> {
		let calendar = self.ids.calendar.clone();
		let found = self.handle.event(calendar, event.clone()).await;
		self.checks.ok("event", found)
	}

	async fn read(
		&self,
		what: &str,
		event: &CalendarEventId,
	) -> Result<CalendarEvent> {
		match self.find(event).await? {
			Some(found) => found.xok(),
			None => bevybail!("`{what}` finds no event `{event}`"),
		}
	}

	/// Every event of `during`, over all its pages, the first to start first.
	async fn events(&self, during: TimeRange) -> Result<Vec<CalendarEvent>> {
		let mut events = self
			.checks
			.listing("events", |page| {
				self.handle.events(self.ids.calendar.clone(), during, page)
			})
			.await?;
		let mut starts = Vec::new();
		for event in events.drain(..) {
			starts.push((event.span.range_in(&self.zone)?.since, event));
		}
		starts.sort_by_key(|(start, _)| *start);
		starts
			.into_iter()
			.map(|(_, event)| event)
			.collect::<Vec<_>>()
			.xok()
	}

	/// A series of an hour from `free`, whose rule reads as written, and its
	/// occurrences.
	async fn series(
		&self,
		rule: Recurrence,
	) -> Result<(CalendarEventId, Vec<CalendarEvent>)> {
		let created = self
			.create(NewEvent {
				repeats: Some(rule.clone()),
				..self.new_event(self.checks.next_act())?
			})
			.await?;
		let read = self.read("event", &created.id).await?;
		if read.repeats != Some(Repeats::Rule(rule.clone())) {
			bevybail!(
				"`create` of {rule:?} was kept as one that repeats {:?}",
				read.repeats
			);
		}
		let found = self.of_series(&created.id).await?;
		(created.id, found).xok()
	}

	async fn of_series(
		&self,
		series: &CalendarEventId,
	) -> Result<Vec<CalendarEvent>> {
		let mut events = self.events(self.range(0, Self::DAYS)?).await?;
		events.retain(|event| event.series.as_ref() == Some(series));
		events.xok()
	}

	/// How many events the suite wrote have this title.
	fn count(&self, title: String) -> Reply<usize> {
		let handle = self.handle.clone();
		let calendar = self.ids.calendar.clone();
		let during = self.range(0, Self::DAYS);
		Box::pin(async move {
			let during = during?;
			let mut events = Box::pin(Paged::stream(move |page| {
				handle.events(calendar.clone(), during, page)
			}));
			let mut count = 0;
			while let Some(event) = events.next().await {
				if event?.title == title {
					count += 1;
				}
			}
			count.xok()
		})
	}

	/// `event` is as it was asked for.
	fn expect_kept(&self, event: &CalendarEvent, new: &NewEvent) -> Result {
		for (field, holds) in [
			("title", event.title == new.title),
			("description", event.description.trim() == new.description),
			("location", event.location == new.location),
			("span", event.span == new.span),
			("busy", event.is_busy == new.is_busy),
			("attendees", event.attendees == new.attendees),
			("status", event.status == EventStatus::Confirmed),
			("series, there being none", event.series.is_none()),
		] {
			if !holds {
				bevybail!(
					"`create` did not keep its {field}: {event:?} was asked \
					 for as {new:?}"
				);
			}
		}
		OK
	}

	/// `events` start these many days after `free`.
	fn expect_days(
		&self,
		what: &str,
		events: &[CalendarEvent],
		days: &[i64],
	) -> Result {
		let mut found = Vec::new();
		for event in events {
			found.push(self.ids.free.days_until(event.span.first_day()?));
		}
		match found == days {
			true => OK,
			false => bevybail!(
				"`{what}` fall {found:?} days after the first, not {days:?}"
			),
		}
	}

	/// `events` are those of `ids`, each once and in any order.
	fn expect_events(
		&self,
		what: &str,
		events: &[CalendarEvent],
		ids: &[CalendarEventId],
	) -> Result {
		let sorted = |mut ids: Vec<CalendarEventId>| {
			ids.sort_by(|one, other| one.as_str().cmp(other.as_str()));
			ids
		};
		let found =
			sorted(events.iter().map(|event| event.id.clone()).collect());
		let ids = sorted(ids.to_vec());
		match found == ids {
			true => OK,
			false => bevybail!(
				"`{what}` gave {found:?}, where its mock holds {ids:?}"
			),
		}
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
	use super::*;

	#[beet::test]
	fn expands_a_series() {
		let first = Date::parse("2027-02-22").unwrap();
		let days = |frequency, interval| {
			let rule = Recurrence {
				frequency,
				interval,
				ends: RecurrenceEnd::After { occurrences: 3 },
			};
			MockSeries::days(&rule, first, first.add_days(1_500))
				.into_iter()
				.map(|day| day.to_string())
				.collect::<Vec<_>>()
				.join(" ")
		};
		let monday = Weekday::Monday;
		days(Frequency::Weekly { days: vec![monday] }, 2)
			.as_str()
			.xpect_eq("2027-02-22 2027-03-08 2027-03-22");
		days(
			Frequency::MonthlyOnWeekday {
				week: WeekOfMonth::Last,
				day: monday,
			},
			1,
		)
		.as_str()
		.xpect_eq("2027-02-22 2027-03-29 2027-04-26");
		days(Frequency::YearlyOnDay { month: 2, day: 22 }, 1)
			.as_str()
			.xpect_eq("2027-02-22 2028-02-22 2029-02-22");
	}
}
