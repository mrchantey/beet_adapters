//! [`CalDavObject`], a file of a calendar: one event, or a series with
//! whichever of its occurrences differ
//! ([RFC 4791 §4.1](https://www.rfc-editor.org/rfc/rfc4791#section-4.1)).
use crate::ical::*;
use crate::ical_time::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Which file, and which occurrence of the series in it, `None` for the series
/// itself or an event that is none.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EventRef {
	pub file: SmolStr,
	/// As [`IcalZones::stamp`] has it.
	pub occurrence: Option<IcalTime>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CalDavObject {
	pub file: SmolStr,
	pub etag: Option<SmolStr>,
	pub calendar: IcalComponent,
}

impl EventRef {
	/// Between a file's name and the occurrence, which neither a day nor an
	/// instant holds.
	const MARK: char = '@';

	pub fn parse(id: &CalendarEventId) -> Self {
		let id = id.as_str();
		let occurrence = id.rsplit_once(Self::MARK).and_then(|(file, time)| {
			match IcalTime::parse(time, None)? {
				IcalTime::Local { .. } => None,
				time => Some((file, time)),
			}
		});
		match occurrence {
			Some((file, time)) => Self {
				file: file.into(),
				occurrence: Some(time),
			},
			None => Self {
				file: id.into(),
				occurrence: None,
			},
		}
	}

	pub fn id(&self) -> Result<CalendarEventId> {
		match &self.occurrence {
			Some(time) => CalendarEventId::parse(&format!(
				"{}{}{}",
				self.file,
				Self::MARK,
				time.value()
			)),
			None => CalendarEventId::parse(&self.file),
		}
	}
}

/// What of a series sets when it occurs.
const RULES: [&str; 3] = ["RRULE", "RDATE", "EXRULE"];

impl CalDavObject {
	/// What wrote it, as its `PRODID`.
	pub const PROGRAM: &'static str = "-//beet//beet_adapters//EN";

	/// The file `event` is written in, `organizer` being who invites.
	pub fn write(
		uid: &str,
		event: &NewEvent,
		organizer: Option<&str>,
	) -> Result<IcalComponent> {
		let now = IcalTime::Utc(Timestamp::now());
		let mut written = IcalComponent::new("VEVENT");
		written.push(IcalProperty::text_of("UID", uid));
		written.push(now.write("DTSTAMP"));
		written.push(now.write("CREATED"));
		Self::write_span(&mut written, &event.span)?;
		if let Some(rule) = &event.repeats {
			let rule = rule.to_rrule(&event.span)?;
			written.push(IcalProperty::new("RRULE", rule));
		}
		Self::write_fields(
			&mut written,
			&EventUpdate {
				title: Some(event.title.clone()),
				description: Some(event.description.clone()),
				location: Some(event.location.clone()),
				is_busy: Some(event.is_busy),
				invite: event.attendees.clone(),
				..default()
			},
			organizer,
		);
		let mut calendar = IcalComponent::new("VCALENDAR");
		calendar.push(IcalProperty::new("VERSION", "2.0"));
		calendar.push(IcalProperty::new("PRODID", Self::PROGRAM));
		calendar.components.push(written);
		ZoneWriter::add(&mut calendar, &event.span, event.repeats.is_some())?;
		calendar.xok()
	}

	// ---- reading ----

	pub fn events(&self) -> impl Iterator<Item = &IcalComponent> {
		self.calendar.children("VEVENT")
	}

	/// The event, or the series its occurrences are of. `None` where somebody
	/// was asked to an occurrence alone.
	pub fn master(&self) -> Option<&IcalComponent> {
		self.events().find(|event| !event.has("RECURRENCE-ID"))
	}

	pub fn is_series(&self) -> bool { self.master().is_none_or(Self::repeats) }

	fn repeats(component: &IcalComponent) -> bool {
		RULES.iter().any(|rule| component.has(rule))
	}

	/// Each time an event of it holds.
	fn times(&self) -> impl Iterator<Item = IcalTime> {
		self.events()
			.flat_map(|event| {
				["DTSTART", "DTEND", "RECURRENCE-ID"]
					.into_iter()
					.filter_map(|name| event.get(name))
			})
			.filter_map(|property| IcalTime::read(property).ok())
	}

	/// Whether its server is to be asked when it is: a series, or an event in a
	/// zone nothing here knows.
	pub fn needs_expanding(&self, floating: &TimeZoneId) -> bool {
		self.master().is_some_and(Self::repeats) || !self.says_when(floating)
	}

	/// Whether each time in it is one that can be told here.
	pub fn says_when(&self, floating: &TimeZoneId) -> bool {
		let zones = self.zones(floating);
		self.times().all(|time| zones.places(&time))
	}

	/// About when it first starts, whatever zone it is in.
	pub fn about(&self) -> Option<Timestamp> {
		let start = self
			.master()
			.or_else(|| self.events().next())?
			.get("DTSTART")?;
		match IcalTime::read(start).ok()? {
			IcalTime::Day(day) => day.timestamp(),
			IcalTime::Utc(at) => at,
			IcalTime::Local { clock, .. } => {
				Timestamp::parse_rfc3339(&format!("{clock}Z"))?
			}
		}
		.xsome()
	}

	fn zones<'a>(&'a self, floating: &'a TimeZoneId) -> IcalZones<'a> {
		IcalZones {
			calendar: &self.calendar,
			floating,
		}
	}

	/// # Errors
	/// Errors where one of its occurrences was moved from a time nothing here
	/// can tell, so it might be the one asked for, or where one differs for all
	/// that follow it too
	/// ([RFC 5545 §3.8.4.4](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.4.4)).
	fn check_occurrences(&self, floating: &TimeZoneId) -> Result {
		let is_onward = self
			.events()
			.filter_map(|event| event.get("RECURRENCE-ID"))
			.any(|time| time.param("RANGE").is_some());
		if is_onward {
			bevybail!(
				"the series `{}` was changed from one occurrence onward, so \
				 none of its occurrences can be changed alone",
				self.file
			);
		}
		let zones = self.zones(floating);
		let is_known = self
			.events()
			.filter_map(|event| event.get("RECURRENCE-ID"))
			.all(|time| {
				IcalTime::read(time).is_ok_and(|time| zones.places(&time))
			});
		match is_known {
			true => OK,
			false => bevybail!(
				"the series `{}` is in a time zone that is unknown, so one of \
				 its occurrences cannot be changed alone",
				self.file
			),
		}
	}

	/// Which component is the occurrence `stamp`, where it differs from its
	/// series.
	fn differing(
		&self,
		stamp: &IcalTime,
		floating: &TimeZoneId,
	) -> Option<usize> {
		let zones = self.zones(floating);
		self.calendar.components.iter().position(|component| {
			component.name == "VEVENT"
				&& component
					.get("RECURRENCE-ID")
					.and_then(|time| IcalTime::read(time).ok())
					.and_then(|time| zones.stamp(&time).ok())
					.is_some_and(|time| time == *stamp)
		})
	}

	/// The series, or the event that is none, `None` where this holds an
	/// occurrence alone.
	pub fn read(&self, floating: &TimeZoneId) -> Result<Option<CalendarEvent>> {
		let Some(master) = self.master() else {
			return None.xok();
		};
		let span = self.zones(floating).span(master);
		let span = span.map_err(|err| self.unread(err))?;
		self.event(master, span, None)?.xsome().xok()
	}

	/// [`read`](Self::read), where its server says when it is first.
	pub fn read_at(&self, first: EventSpan) -> Result<Option<CalendarEvent>> {
		self.master()
			.map(|master| self.event(master, first, None))
			.transpose()
	}

	/// The occurrence `stamp`, where this says itself when it is.
	pub fn read_differing(
		&self,
		stamp: &IcalTime,
		floating: &TimeZoneId,
	) -> Result<Option<CalendarEvent>> {
		let Some(index) = self.differing(stamp, floating) else {
			return None.xok();
		};
		let component = &self.calendar.components[index];
		let span = self.zones(floating).span(component);
		let span = span.map_err(|err| self.unread(err))?;
		self.event(component, span, Some(stamp))?.xsome().xok()
	}

	/// Each event of a file that repeats nothing.
	pub fn read_all(
		&self,
		floating: &TimeZoneId,
	) -> Result<Vec<CalendarEvent>> {
		if let Some(event) = self.read(floating)? {
			return vec![event].xok();
		}
		let zones = self.zones(floating);
		let mut events = Vec::new();
		for component in self.events() {
			let stamp = component
				.get("RECURRENCE-ID")
				.ok_or_else(|| bevyhow!("it is of no series"))
				.and_then(IcalTime::read)
				.and_then(|time| zones.stamp(&time))
				.map_err(|err| self.unread(err))?;
			let span = zones.span(component).map_err(|err| self.unread(err))?;
			events.push(self.event(component, span, Some(&stamp))?);
		}
		events.xok()
	}

	/// The events `expanded` is this told apart as, by its server, which
	/// writes their times in UTC
	/// ([RFC 4791 §9.6.5](https://www.rfc-editor.org/rfc/rfc4791#section-9.6.5)),
	/// each put back in the zone it was written in.
	///
	/// # Errors
	/// Errors where the server told nothing apart, never read as an event that
	/// happens once.
	pub fn read_expanded(
		&self,
		expanded: &IcalComponent,
		floating: &TimeZoneId,
	) -> Result<Vec<CalendarEvent>> {
		let is_floating = self
			.master()
			.and_then(|master| master.get("DTSTART"))
			.and_then(|start| IcalTime::read(start).ok())
			.is_some_and(|start| {
				matches!(start, IcalTime::Local { zone: None, .. })
			});
		// a server that leaves the `Z` out means it all the same
		let utc = TimeZoneId::utc();
		let zones = IcalZones {
			calendar: expanded,
			floating: match is_floating {
				true => floating,
				false => &utc,
			},
		};
		let is_series = self.is_series();
		let mut events = Vec::new();
		for component in expanded.children("VEVENT") {
			if Self::repeats(component) {
				let uid = SmolStr::new(component.text("UID"));
				return Err(CalendarError::Unexpanded { uid }.into());
			}
			// the first of a series need not say which it is
			let stamp = component
				.get("RECURRENCE-ID")
				.or_else(|| component.get("DTSTART"))
				.ok_or_else(|| bevyhow!("it does not say when it starts"))
				.and_then(IcalTime::read)
				.and_then(|time| zones.stamp(&time))
				.map_err(|err| self.unread(err))?;
			let span = zones.span(component).map_err(|err| self.unread(err))?;
			let written = match self.differing(&stamp, floating) {
				Some(index) => Some(&self.calendar.components[index]),
				None => self.master(),
			};
			let span = match written {
				Some(written) => self.in_zones_of(span, written, floating),
				None => span,
			};
			events.push(self.event(
				component,
				span,
				is_series.then_some(&stamp),
			)?);
		}
		events.xok()
	}

	/// `span` by the clocks `written` is in, where they are known.
	fn in_zones_of(
		&self,
		span: EventSpan,
		written: &IcalComponent,
		floating: &TimeZoneId,
	) -> EventSpan {
		match (span, self.zones(floating).span(written)) {
			(EventSpan::Times(span), Ok(EventSpan::Times(written))) => {
				EventSpan::Times(TimeSpan {
					start: ZonedTime::new(span.start.at, written.start.zone),
					end: ZonedTime::new(span.end.at, written.end.zone),
				})
			}
			(span, _) => span,
		}
	}

	fn event(
		&self,
		component: &IcalComponent,
		span: EventSpan,
		occurrence: Option<&IcalTime>,
	) -> Result<CalendarEvent> {
		let status = component.text("STATUS").to_ascii_uppercase();
		let transparency = component.text("TRANSP");
		CalendarEvent {
			id: EventRef {
				file: self.file.clone(),
				occurrence: occurrence.cloned(),
			}
			.id()?,
			// one asked for alone is of a series that is not here to be read
			series: occurrence
				.filter(|_| self.master().is_some())
				.map(|_| CalendarEventId::parse(&self.file))
				.transpose()?,
			uid: Some(component.text("UID").into())
				.filter(|uid: &SmolStr| !uid.is_empty()),
			title: component.text("SUMMARY"),
			description: component.text("DESCRIPTION"),
			location: component.text("LOCATION"),
			status: match status.as_str() {
				"" | "CONFIRMED" => EventStatus::Confirmed,
				"TENTATIVE" => EventStatus::Tentative,
				"CANCELLED" => EventStatus::Canceled,
				status => EventStatus::Unknown(status.into()),
			},
			is_busy: !transparency.eq_ignore_ascii_case("TRANSPARENT"),
			attendees: component
				.all("ATTENDEE")
				.map(IcalAttendee::read)
				.collect(),
			// RFC 7986, and what came before it
			join_url: ["CONFERENCE", "X-GOOGLE-CONFERENCE"]
				.into_iter()
				.flat_map(|name| component.all(name))
				.filter_map(|property| Url::parse(&property.value).ok())
				.find(|url| url.scheme().is_http()),
			repeats: match occurrence {
				Some(_) => None,
				None => Self::rule(component, &span),
			},
			span,
			revision: self
				.etag
				.as_deref()
				.map(EventRevision::parse)
				.transpose()?,
		}
		.xok()
	}

	fn rule(component: &IcalComponent, first: &EventSpan) -> Option<Repeats> {
		let rules = component
			.properties
			.iter()
			.filter(|property| RULES.contains(&property.name.as_str()))
			.collect::<Vec<_>>();
		let known = match rules.as_slice() {
			[] => return None,
			[rule] if rule.name == "RRULE" => {
				Recurrence::parse_rrule(&rule.value, first)
			}
			// a date added is more than a rule says
			_ => None,
		};
		match known {
			Some(rule) => Repeats::Rule(rule),
			None => Repeats::Other(
				rules
					.iter()
					.map(|rule| format!("{}:{}", rule.name, rule.value))
					.collect::<Vec<_>>()
					.join("\n")
					.into(),
			),
		}
		.xsome()
	}

	/// Naming the file `err` is of, which holds nothing of what is in it.
	pub fn unread(&self, err: BevyError) -> BevyError {
		bevyhow!("the event `{}` cannot be read: {err}", self.file)
	}

	/// Whether anybody but `own` is in it.
	pub fn has_people(&self, own: &[SmolStr]) -> bool {
		self.events()
			.flat_map(|event| {
				event.all("ATTENDEE").chain(event.all("ORGANIZER"))
			})
			.any(|person| !IcalAttendee::is_one_of(person, own))
	}

	// ---- changing, each answering whether there was anything to ----

	/// Change the series, or one occurrence and no other.
	pub fn update(
		&mut self,
		occurrence: Option<&IcalTime>,
		update: &EventUpdate,
		own: &[SmolStr],
		floating: &TimeZoneId,
	) -> Result<bool> {
		let organizer = own.first().map(SmolStr::as_str);
		// a zone goes before what is in it, so before anything has a place
		if let Some(span) = &update.span {
			let is_series = occurrence.is_none() && self.is_series();
			ZoneWriter::add(&mut self.calendar, span, is_series)?;
		}
		let before = self.calendar.clone();
		match occurrence {
			Some(stamp) => {
				let index = self.differ(stamp, floating)?;
				self.write_update(index, update, organizer, floating)?;
			}
			None => self.update_series(update, organizer, floating)?,
		}
		self.stamp_changed(&before, Some(own)).xok()
	}

	/// The series, and in each occurrence that differs whatever was still as
	/// the series had it.
	fn update_series(
		&mut self,
		update: &EventUpdate,
		organizer: Option<&str>,
		floating: &TimeZoneId,
	) -> Result {
		let before = self.clone();
		let Some(master) =
			self.calendar.components.iter().position(|one| {
				one.name == "VEVENT" && !one.has("RECURRENCE-ID")
			})
		else {
			bevybail!(
				"`{}` holds an occurrence alone, and nothing of its series",
				self.file
			);
		};
		self.write_update(master, update, organizer, floating)?;
		let old = &before.calendar.components[master];
		// 1. its words, and who is asked
		for index in 0..self.calendar.components.len() {
			let held = &self.calendar.components[index];
			if index == master || held.name != "VEVENT" {
				continue;
			}
			let is_same = |name: &str| held.text(name) == old.text(name);
			let update = EventUpdate {
				title: update.title.clone().filter(|_| is_same("SUMMARY")),
				description: update
					.description
					.clone()
					.filter(|_| is_same("DESCRIPTION")),
				location: update
					.location
					.clone()
					.filter(|_| is_same("LOCATION")),
				is_busy: update.is_busy.filter(|_| is_same("TRANSP")),
				span: None,
				invite: update.invite.clone(),
				uninvite: update.uninvite.clone(),
			};
			self.write_update(index, &update, organizer, floating)?;
		}
		// 2. when it is
		match &update.span {
			Some(span) => {
				let zones = before.zones(floating);
				let old = zones.span(old).map_err(|err| before.unread(err))?;
				match old == *span {
					true => OK,
					false => {
						let series = &before.calendar.components[master];
						before.check_rule(series, &old, span)?;
						self.move_exceptions(
							&before,
							master,
							&SpanMove {
								from: old,
								to: span.clone(),
							},
							floating,
						)
					}
				}
			}
			None => OK,
		}
	}

	/// A series is not to start on a day its rule does not name, for what it
	/// then comes to is undefined
	/// ([RFC 5545 §3.8.5.3](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.5.3)).
	fn check_rule(
		&self,
		series: &IcalComponent,
		from: &EventSpan,
		to: &EventSpan,
	) -> Result {
		let day = to.first_day()?;
		if from.first_day()? == day {
			return OK;
		}
		let (_, month, day_of_month) = day.civil();
		let is_nth = |week: &WeekOfMonth, weekday: &Weekday| {
			let is_week = match week {
				WeekOfMonth::Last => day.add_days(7).civil().1 != month,
				week => (day_of_month as i32 - 1) / 7 + 1 == week.ordinal(),
			};
			is_week && Weekday::of(day) == *weekday
		};
		let is_on = series.all("RRULE").all(|rule| {
			// what the rule leaves out follows the start
			match Recurrence::parse_rrule(&rule.value, to) {
				None => !rule.value.to_ascii_uppercase().contains("BY"),
				Some(rule) => match &rule.frequency {
					Frequency::Daily => true,
					Frequency::Weekly { days } => {
						days.contains(&Weekday::of(day))
					}
					Frequency::MonthlyOnDay { day: on } => {
						day_of_month == *on as u32
					}
					Frequency::MonthlyOnWeekday { week, day: on } => {
						is_nth(week, on)
					}
					Frequency::YearlyOnDay { month: of, day: on } => {
						month == *of as u32 && day_of_month == *on as u32
					}
					Frequency::YearlyOnWeekday {
						month: of,
						week,
						day: on,
					} => month == *of as u32 && is_nth(week, on),
				},
			}
		});
		match is_on {
			true => OK,
			false => bevybail!(
				"the series `{}` repeats on days its new start is not one of: \
				 remove it and create another",
				self.file
			),
		}
	}

	/// Keep what was taken out of a series that moved, and what differs in it,
	/// at the same occurrences as before.
	fn move_exceptions(
		&mut self,
		before: &Self,
		master: usize,
		moved: &SpanMove,
		floating: &TimeZoneId,
	) -> Result {
		let zones = before.zones(floating);
		let is_plain = before.events().count() == 1
			&& before
				.master()
				.is_some_and(|old| !old.has("EXDATE") && !old.has("RDATE"));
		if is_plain {
			return OK;
		}
		// by the clock of a zone with no name the same hour may be another
		let zone = before
			.master()
			.and_then(|old| old.get("DTSTART")?.param("TZID"));
		if let Some(zone) = zone
			&& zones.zone(&zone).is_none()
		{
			bevybail!(
				"some occurrences of `{}` were changed or taken out, and it is \
				 in the time zone `{zone}`, which is unknown: remove it and \
				 create another",
				before.file
			);
		}
		for (index, old) in before.calendar.components.iter().enumerate() {
			let held = &mut self.calendar.components[index];
			if index == master {
				// what was taken out, and what was added beside the rule
				for name in ["EXDATE", "RDATE"] {
					let times = old
						.all(name)
						.map(IcalTime::read_all)
						.collect::<Result<Vec<_>>>()?;
					held.remove(name);
					for time in times.iter().flatten() {
						held.push(moved.start(&zones, time)?.write(name));
					}
				}
				continue;
			}
			let Some(which) = old
				.get("RECURRENCE-ID")
				.filter(|_| old.name == "VEVENT")
				.map(IcalTime::read)
				.transpose()?
			else {
				continue;
			};
			let start = moved.start(&zones, &which)?;
			let mut named = start.write("RECURRENCE-ID");
			if let Some(range) = old
				.get("RECURRENCE-ID")
				.and_then(|time| time.param("RANGE"))
			{
				named.set_param("RANGE", &range);
			}
			held.set(named);
			// one that was where the series had it goes with it
			let span = zones.span(old)?;
			if span == moved.old_at(&zones, &which)? {
				let span = moved.new_at(&zones, &which)?;
				Self::write_span(held, &span)?;
			}
		}
		OK
	}

	/// Take one occurrence out. Nothing may be left, where it was all there
	/// was.
	pub fn take_out(
		&mut self,
		stamp: &IcalTime,
		own: &[SmolStr],
		floating: &TimeZoneId,
	) -> Result<bool> {
		self.check_occurrences(floating)?;
		let before = self.calendar.clone();
		if let Some(index) = self.differing(stamp, floating) {
			self.calendar.components.remove(index);
		}
		let zones = self.zones(floating);
		let is_out = self
			.master()
			.map(|master| {
				master
					.all("EXDATE")
					.map(IcalTime::read_all)
					.collect::<Result<Vec<_>>>()?
					.iter()
					.flatten()
					.any(|time| {
						zones.stamp(time).is_ok_and(|time| time == *stamp)
					})
					.xok::<BevyError>()
			})
			.transpose()?;
		if is_out == Some(false) {
			let time = self.as_written(stamp, floating)?.write("EXDATE");
			if let Some(master) = self.master_mut() {
				master.push(time);
			}
		}
		self.stamp_changed(&before, Some(own)).xok()
	}

	/// Give the answer of whoever `own` is.
	pub fn respond(
		&mut self,
		occurrence: Option<&IcalTime>,
		own: &[SmolStr],
		response: &AttendeeResponse,
		floating: &TimeZoneId,
	) -> Result<bool> {
		let before = self.calendar.clone();
		let only = occurrence
			.map(|stamp| self.differ(stamp, floating))
			.transpose()?;
		let mut is_asked = false;
		for (index, event) in self.calendar.components.iter_mut().enumerate() {
			if event.name != "VEVENT" || only.is_some_and(|only| only != index)
			{
				continue;
			}
			for person in &mut event.properties {
				if person.name == "ATTENDEE"
					&& IcalAttendee::is_one_of(person, own)
				{
					is_asked = true;
					let status = IcalAttendee::status(response);
					if person.param("PARTSTAT").as_deref() != Some(status) {
						person.set_param("PARTSTAT", status);
						person.remove_param("RSVP");
					}
				}
			}
		}
		if !is_asked {
			bevybail!(
				"nobody invited this calendar's owner to the event `{}`, so \
				 there is nothing to answer",
				self.file
			);
		}
		// an answer is no new version of the event
		self.stamp_changed(&before, None).xok()
	}

	fn master_mut(&mut self) -> Option<&mut IcalComponent> {
		self.calendar.components.iter_mut().find(|component| {
			component.name == "VEVENT" && !component.has("RECURRENCE-ID")
		})
	}

	/// The component the occurrence `stamp` differs in, made of its series
	/// where it does not yet.
	fn differ(
		&mut self,
		stamp: &IcalTime,
		floating: &TimeZoneId,
	) -> Result<usize> {
		self.check_occurrences(floating)?;
		if let Some(index) = self.differing(stamp, floating) {
			return index.xok();
		}
		let Some(master) = self.master() else {
			bevybail!("`{}` holds nothing of its series", self.file);
		};
		let zones = self.zones(floating);
		let which = self.as_written(stamp, floating)?;
		let span = zones.span(master)?;
		let still = SpanMove {
			from: span.clone(),
			to: span,
		};
		let mut one = master.clone();
		for name in RULES.iter().chain(&["EXDATE"]) {
			one.remove(name);
		}
		Self::write_span(&mut one, &still.new_at(&zones, &which)?)?;
		one.push(which.write("RECURRENCE-ID"));
		self.calendar.components.push(one);
		(self.calendar.components.len() - 1).xok()
	}

	/// `stamp` as its series writes when it starts, which what names an
	/// occurrence of it is to be written as
	/// ([RFC 5545 §3.8.4.4](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.4.4)).
	fn as_written(
		&self,
		stamp: &IcalTime,
		floating: &TimeZoneId,
	) -> Result<IcalTime> {
		let start = self
			.master()
			.and_then(|master| master.get("DTSTART"))
			.map(IcalTime::read)
			.transpose()?;
		match (start, stamp) {
			(Some(IcalTime::Local { zone, .. }), IcalTime::Utc(at)) => {
				let known = match &zone {
					Some(zone) => self.zones(floating).zone(zone),
					None => Some(floating.clone()),
				};
				match known {
					Some(known) => IcalTime::Local {
						clock: ZonedTime::new(*at, known).format_local()?,
						zone,
					},
					// where the clock is unknown the instant says as much
					None => IcalTime::Utc(*at),
				}
			}
			(Some(IcalTime::Day(_)), IcalTime::Utc(_))
			| (Some(IcalTime::Utc(_)), IcalTime::Day(_))
			| (Some(IcalTime::Local { .. }), IcalTime::Day(_)) => {
				bevybail!("the series `{}` has no such occurrence", self.file)
			}
			(_, stamp) => stamp.clone(),
		}
		.xok()
	}

	fn write_update(
		&mut self,
		index: usize,
		update: &EventUpdate,
		organizer: Option<&str>,
		floating: &TimeZoneId,
	) -> Result {
		if let Some(span) = &update.span {
			let held = self
				.zones(floating)
				.span(&self.calendar.components[index])
				.ok();
			if held.as_ref() != Some(span) {
				Self::write_span(&mut self.calendar.components[index], span)?;
			}
		}
		let component = &mut self.calendar.components[index];
		Self::write_fields(component, update, organizer);
		OK
	}

	/// Everything of `update` but when it is.
	fn write_fields(
		component: &mut IcalComponent,
		update: &EventUpdate,
		organizer: Option<&str>,
	) {
		for (name, text) in [
			("SUMMARY", &update.title),
			("DESCRIPTION", &update.description),
			("LOCATION", &update.location),
		] {
			if let Some(text) = text
				&& component.text(name) != *text
			{
				component.set_text(name, text);
				if name == "DESCRIPTION" {
					// the same words as html, now others
					component.remove("X-ALT-DESC");
				}
			}
		}
		if let Some(is_busy) = update.is_busy {
			let held = component.text("TRANSP");
			if held.eq_ignore_ascii_case("TRANSPARENT") == is_busy {
				component.set(IcalProperty::new("TRANSP", match is_busy {
					true => "OPAQUE",
					false => "TRANSPARENT",
				}));
			}
		}
		component.properties.retain(|person| {
			person.name != "ATTENDEE"
				|| !IcalAttendee::is_one_of(person, &update.uninvite)
		});
		for person in &update.invite {
			let address = core::slice::from_ref(&person.address);
			let is_asked = component
				.all("ATTENDEE")
				.any(|held| IcalAttendee::is_one_of(held, address));
			if !is_asked {
				component.push(IcalAttendee::write(person));
			}
		}
		if let Some(organizer) = organizer
			&& component.has("ATTENDEE")
			&& !component.has("ORGANIZER")
		{
			component.push(IcalProperty::new(
				"ORGANIZER",
				format!("mailto:{organizer}"),
			));
		}
	}

	fn write_span(component: &mut IcalComponent, span: &EventSpan) -> Result {
		let (start, end) = match span {
			EventSpan::Days(days) => {
				let (first, last) = days.to_days()?;
				(IcalTime::Day(first), IcalTime::Day(last.add_days(1)))
			}
			EventSpan::Times(span) => {
				(IcalTime::zoned(&span.start)?, IcalTime::zoned(&span.end)?)
			}
		};
		component.remove("DURATION");
		component.set(start.write("DTSTART"));
		component.set(end.write("DTEND"));
		OK
	}

	/// Say when each component that is not as `before` was changed, answering
	/// whether any was. `revised_by` is whose addresses make a new version of
	/// it, which only the organizer of an event does
	/// ([RFC 5545 §3.8.7.4](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.7.4)),
	/// `None` where the change is no new version.
	fn stamp_changed(
		&mut self,
		before: &IcalComponent,
		revised_by: Option<&[SmolStr]>,
	) -> bool {
		if self.events().eq(before.children("VEVENT")) {
			return false;
		}
		let now = IcalTime::Utc(Timestamp::now());
		for component in &mut self.calendar.components {
			if component.name != "VEVENT"
				|| before.components.contains(component)
			{
				continue;
			}
			component.set(now.write("DTSTAMP"));
			component.set(now.write("LAST-MODIFIED"));
			let is_new = revised_by.is_some_and(|own| {
				own.is_empty()
					|| component.get("ORGANIZER").is_none_or(|organizer| {
						IcalAttendee::is_one_of(organizer, own)
					})
			});
			if is_new {
				let count = component.text("SEQUENCE").parse::<u32>();
				let count = count.unwrap_or_default().saturating_add(1);
				component.set(IcalProperty::new("SEQUENCE", count.to_string()));
			}
		}
		true
	}
}

/// A series moved from when its first was to when it is now.
struct SpanMove {
	from: EventSpan,
	to: EventSpan,
}

impl SpanMove {
	/// The start of the occurrence that was at `which`.
	fn start(
		&self,
		zones: &IcalZones<'_>,
		which: &IcalTime,
	) -> Result<IcalTime> {
		match self.new_at(zones, which)? {
			EventSpan::Days(days) => IcalTime::Day(days.to_days()?.0).xok(),
			EventSpan::Times(span) => IcalTime::zoned(&span.start),
		}
	}

	/// When the occurrence at `which` was.
	fn old_at(
		&self,
		zones: &IcalZones<'_>,
		which: &IcalTime,
	) -> Result<EventSpan> {
		Self::at(&self.from, &self.from, zones, which)
	}

	/// When it is now.
	fn new_at(
		&self,
		zones: &IcalZones<'_>,
		which: &IcalTime,
	) -> Result<EventSpan> {
		Self::at(&self.from, &self.to, zones, which)
	}

	/// As far from `to` as `which` is from `from`, by the clock.
	fn at(
		from: &EventSpan,
		to: &EventSpan,
		zones: &IcalZones<'_>,
		which: &IcalTime,
	) -> Result<EventSpan> {
		match (from, to, which) {
			(
				EventSpan::Days(from),
				EventSpan::Days(to),
				IcalTime::Day(which),
			) => {
				let days = from.to_days()?.0.days_until(*which);
				let (first, last) = to.to_days()?;
				EventSpan::Days(DateRange::days(
					first.add_days(days),
					last.add_days(days),
				)?)
			}
			(EventSpan::Times(from), EventSpan::Times(to), which) => {
				let which = ZonedTime::new(
					zones.time(which)?.at,
					from.start.zone.clone(),
				);
				let clock = |time: &ZonedTime| -> Result<i64> {
					let local = time.format_local()?;
					Timestamp::parse_rfc3339(&format!("{local}Z"))
						.map(|time| time.millis())
						.ok_or_else(|| bevyhow!("it is past every calendar"))
				};
				let by = clock(&which)? - clock(&from.start)?;
				let later = |time: &ZonedTime| {
					let local = Timestamp::from_millis(clock(time)? + by)
						.format_iso8601_secs();
					ZonedTime::from_local(
						local.trim_end_matches('Z'),
						time.zone.clone(),
					)
				};
				EventSpan::Times(TimeSpan::new(
					later(&to.start)?,
					later(&to.end)?,
				)?)
			}
			_ => bevybail!(
				"some of its occurrences were changed or taken out, which \
				 cannot be kept where whole days become a time or a time whole \
				 days: remove it and create another"
			),
		}
		.xok()
	}
}

/// An `ATTENDEE`
/// ([RFC 5545 §3.8.4.1](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.4.1)).
pub(crate) struct IcalAttendee;

impl IcalAttendee {
	/// The email of a person, or where one is known by something else, that.
	pub fn address(person: &IcalProperty) -> SmolStr {
		let value = person.value.trim();
		match value.split_at_checked(7) {
			Some((scheme, address))
				if scheme.eq_ignore_ascii_case("mailto:") =>
			{
				address.into()
			}
			_ => person
				.param("EMAIL")
				.filter(|email| !email.is_empty())
				.map(SmolStr::new)
				.unwrap_or_else(|| value.into()),
		}
	}

	pub fn is_one_of(person: &IcalProperty, addresses: &[SmolStr]) -> bool {
		let address = Self::address(person);
		addresses.iter().any(|one| {
			one.eq_ignore_ascii_case(&address)
				|| one.eq_ignore_ascii_case(person.value.trim())
		})
	}

	fn read(person: &IcalProperty) -> EventAttendee {
		let param = |name: &str| {
			person.param(name).unwrap_or_default().to_ascii_uppercase()
		};
		EventAttendee {
			address: Self::address(person),
			name: person
				.param("CN")
				.filter(|name| !name.is_empty())
				.map(SmolStr::new),
			role: match (param("CUTYPE").as_str(), param("ROLE").as_str()) {
				("RESOURCE" | "ROOM", _) => AttendeeRole::Resource,
				(_, "" | "REQ-PARTICIPANT" | "CHAIR") => AttendeeRole::Required,
				(_, "OPT-PARTICIPANT") => AttendeeRole::Optional,
				(_, role) => AttendeeRole::Unknown(role.into()),
			},
			response: match param("PARTSTAT").as_str() {
				"" | "NEEDS-ACTION" => AttendeeResponse::Waiting,
				"ACCEPTED" => AttendeeResponse::Accepted,
				"TENTATIVE" => AttendeeResponse::Tentative,
				"DECLINED" => AttendeeResponse::Declined,
				status => AttendeeResponse::Unknown(status.into()),
			},
		}
	}

	fn write(person: &EventAttendee) -> IcalProperty {
		let mut written = IcalProperty::new(
			"ATTENDEE",
			format!("mailto:{}", person.address.trim()),
		);
		if let Some(name) = &person.name {
			written.set_param("CN", name);
		}
		match &person.role {
			AttendeeRole::Required => {
				written.set_param("ROLE", "REQ-PARTICIPANT");
			}
			AttendeeRole::Optional => {
				written.set_param("ROLE", "OPT-PARTICIPANT");
			}
			AttendeeRole::Resource => written.set_param("CUTYPE", "RESOURCE"),
			AttendeeRole::Unknown(role) => written.set_param("ROLE", role),
		}
		written.set_param("PARTSTAT", Self::status(&person.response));
		if person.response == AttendeeResponse::Waiting {
			written.set_param("RSVP", "TRUE");
		}
		written
	}

	fn status(response: &AttendeeResponse) -> &str {
		match response {
			AttendeeResponse::Waiting => "NEEDS-ACTION",
			AttendeeResponse::Accepted => "ACCEPTED",
			AttendeeResponse::Tentative => "TENTATIVE",
			AttendeeResponse::Declined => "DECLINED",
			AttendeeResponse::Unknown(status) => status,
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn sydney() -> TimeZoneId { TimeZoneId::parse("Australia/Sydney").unwrap() }

	fn calendar(events: &[&str]) -> IcalComponent {
		let events = events
			.iter()
			.map(|lines| format!("BEGIN:VEVENT\nUID:1\n{lines}\nEND:VEVENT\n"))
			.collect::<String>();
		let text = format!("BEGIN:VCALENDAR\n{events}END:VCALENDAR");
		IcalComponent::parse(&text).unwrap()
	}

	fn object(events: &[&str]) -> CalDavObject {
		CalDavObject {
			file: "class.ics".into(),
			etag: None,
			calendar: calendar(events),
		}
	}

	/// A server may leave out which the first is, and the `Z` of every time.
	#[beet::test]
	fn reads_what_was_told_apart() {
		let rule = "RRULE:FREQ=DAILY;COUNT=2";
		let ids = |start: &str, expanded: &[&str]| {
			object(&[&format!("{start}\n{rule}")])
				.read_expanded(&calendar(expanded), &sydney())
				.unwrap()
				.into_iter()
				.map(|event| {
					let EventSpan::Times(span) = event.span else {
						panic!("{:?}", event.span);
					};
					let start = span.start.format_rfc3339().unwrap();
					format!("{} {start}", event.id)
				})
				.collect::<Vec<_>>()
				.join(", ")
		};
		ids("DTSTART;TZID=Australia/Sydney:20270301T090000", &[
			"DTSTART:20270228T220000Z",
			"DTSTART:20270301T220000\nRECURRENCE-ID:20270301T220000",
		])
		.as_str()
		.xpect_eq(
			"class.ics@20270228T220000Z 2027-03-01T09:00:00+11:00, \
			 class.ics@20270301T220000Z 2027-03-02T09:00:00+11:00",
		);
		// but one written without a zone is by whichever clock reads it
		ids("DTSTART:20270301T090000", &["DTSTART:20270301T090000"])
			.as_str()
			.xpect_eq("class.ics@20270228T220000Z 2027-03-01T09:00:00+11:00");
	}

	/// What no server told apart is never an event that happens once.
	#[beet::test]
	fn refuses_a_series_left_whole() {
		let lines = "DTSTART:20270301T090000Z\nRRULE:FREQ=DAILY";
		object(&[lines])
			.read_expanded(&calendar(&[lines]), &sydney())
			.unwrap_err()
			.downcast_ref::<CalendarError>()
			.unwrap()
			.xpect_eq(CalendarError::Unexpanded { uid: "1".into() });
	}

	/// A rule beside a date added to it is told as it is written.
	#[beet::test]
	fn reads_a_rule_only_whole() {
		let repeats = |lines: &str| {
			let lines = format!("DTSTART:20270301T090000Z\n{lines}");
			let event = object(&[&lines]).read(&sydney()).unwrap();
			event.unwrap().repeats
		};
		matches!(repeats("RRULE:FREQ=DAILY;COUNT=3"), Some(Repeats::Rule(_)))
			.xpect_true();
		repeats("RRULE:FREQ=DAILY;COUNT=3\nRDATE:20270401T090000Z").xpect_eq(
			Some(Repeats::Other(
				"RRULE:FREQ=DAILY;COUNT=3\nRDATE:20270401T090000Z".into(),
			)),
		);
		repeats("SUMMARY:Once").xpect_eq(None);
	}

	/// RFC 5545 §3.8.4.4: one that differs from an occurrence onward is not
	/// one occurrence, and taking it away would undo all that follow.
	#[beet::test]
	fn leaves_a_change_of_all_that_follow() {
		let mut series = object(&[
			"DTSTART:20270301T090000Z\nRRULE:FREQ=DAILY;COUNT=5",
			"RECURRENCE-ID;RANGE=THISANDFUTURE:20270303T090000Z\n\
			 DTSTART:20270303T100000Z",
		]);
		let stamp = IcalTime::parse("20270303T090000Z", None).unwrap();
		series
			.take_out(&stamp, &[], &sydney())
			.unwrap_err()
			.to_string()
			.xpect_contains("onward");
	}

	/// RFC 5545 §3.8.5: a date added beside the rule is of the series, so it
	/// moves with it, and the start stays one the rule names.
	#[beet::test]
	fn moves_a_series_by_its_rule() {
		// Monday the 1st of March
		let lines = "DTSTART:20270301T090000Z\nDTEND:20270301T100000Z\n\
			RRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=2\nRDATE:20270310T090000Z";
		let moved = |day: &str| {
			let time = |hour: &str| {
				ZonedTime::from_local(
					&format!("{day}T{hour}"),
					TimeZoneId::utc(),
				)
				.unwrap()
			};
			let span = TimeSpan::new(time("11:00"), time("12:00")).unwrap();
			let update = EventUpdate {
				span: Some(EventSpan::Times(span)),
				..default()
			};
			let mut series = object(&[lines]);
			series
				.update(None, &update, &[], &sydney())
				.map(|_| series.calendar.write())
		};
		moved("2027-03-01")
			.unwrap()
			.xpect_contains("RDATE:20270310T110000Z");
		moved("2027-03-02")
			.unwrap_err()
			.to_string()
			.xpect_contains("remove it and create another");
	}

	#[beet::test]
	fn names_an_occurrence() {
		for id in ["class.ics", "ann@example.com", "a@20270301T0900"] {
			let id = CalendarEventId::parse(id).unwrap();
			let event = EventRef::parse(&id);
			event.occurrence.is_none().xpect_true();
			event.id().unwrap().xpect_eq(id);
		}
		for id in ["ann@example.com@20270301", "class.ics@20270301T090000Z"] {
			let id = CalendarEventId::parse(id).unwrap();
			let event = EventRef::parse(&id);
			event.occurrence.is_some().xpect_true();
			event.id().unwrap().xpect_eq(id);
		}
	}
}
