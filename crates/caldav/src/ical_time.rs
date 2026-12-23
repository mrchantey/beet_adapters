//! iCalendar's times, and the zones they are in.
use crate::ical::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A `DATE` or a `DATE-TIME`
/// ([RFC 5545 §3.3.5](https://www.rfc-editor.org/rfc/rfc5545#section-3.3.5)).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum IcalTime {
	Day(Date),
	Utc(Timestamp),
	Local {
		/// What the wall clock reads, ie `2027-03-01T09:00:00`.
		clock: String,
		/// Its `TZID`, none for one of whichever zone the calendar is in.
		zone: Option<SmolStr>,
	},
}

/// The zones of one calendar object.
pub(crate) struct IcalZones<'a> {
	pub calendar: &'a IcalComponent,
	/// The calendar's own, which a time naming none is in.
	pub floating: &'a TimeZoneId,
}

/// How long something lasts, its days being the clock's and not 24 hours
/// ([RFC 5545 §3.3.6](https://www.rfc-editor.org/rfc/rfc5545#section-3.3.6)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct IcalDuration {
	pub days: i64,
	pub secs: i64,
}

impl IcalTime {
	/// The one time `property` holds.
	pub fn read(property: &IcalProperty) -> Result<Self> {
		Self::parse(&property.value, property.param("TZID"))
			.ok_or_else(|| Self::unread(property))
	}

	/// Each of those `property` holds, ie an `EXDATE`'s.
	pub fn read_all(property: &IcalProperty) -> Result<Vec<Self>> {
		property
			.value
			.split(',')
			.map(|value| {
				Self::parse(value, property.param("TZID"))
					.ok_or_else(|| Self::unread(property))
			})
			.collect()
	}

	fn unread(property: &IcalProperty) -> BevyError {
		bevyhow!("its `{}` is no time", property.name)
	}

	/// `20270301`, `20270301T090000` or `20270301T090000Z`.
	pub fn parse(value: &str, zone: Option<String>) -> Option<Self> {
		let value = value.trim();
		let (day, time) = match value.split_once('T') {
			Some((day, time)) => (day, Some(time)),
			None => (value, None),
		};
		let pair = |text: &str, from: usize| {
			text.get(from..from + 2)
				.filter(|pair| pair.bytes().all(|byte| byte.is_ascii_digit()))
				.map(ToString::to_string)
		};
		if day.len() != 8 {
			return None;
		}
		let day = Date::parse(&format!(
			"{}{}-{}-{}",
			pair(day, 0)?,
			pair(day, 2)?,
			pair(day, 4)?,
			pair(day, 6)?
		))
		.ok()?;
		let Some(time) = time else {
			return Some(Self::Day(day));
		};
		let (time, is_utc) = match time.strip_suffix(['Z', 'z']) {
			Some(time) => (time, true),
			None => (time, false),
		};
		if time.len() != 6 {
			return None;
		}
		let clock = format!(
			"{day}T{}:{}:{}",
			pair(time, 0)?,
			pair(time, 2)?,
			pair(time, 4)?
		);
		match is_utc {
			true => Self::Utc(Timestamp::parse_rfc3339(&format!("{clock}Z"))?),
			false => Self::Local {
				clock,
				zone: zone.map(SmolStr::new),
			},
		}
		.xsome()
	}

	/// `time`, in a zone the calendar it goes in is to hold.
	pub fn zoned(time: &ZonedTime) -> Result<Self> {
		if time.zone == TimeZoneId::utc() {
			return Self::Utc(time.at).xok();
		}
		Self::Local {
			clock: time.format_local()?,
			zone: Some(time.zone.as_str().into()),
		}
		.xok()
	}

	/// Written as `name`.
	pub fn write(&self, name: &'static str) -> IcalProperty {
		let property = IcalProperty::new(name, self.value());
		match self {
			Self::Day(_) => property.with_param("VALUE", "DATE"),
			Self::Local {
				zone: Some(zone), ..
			} => property.with_param("TZID", zone),
			_ => property,
		}
	}

	pub fn value(&self) -> String {
		match self {
			Self::Day(day) => day.to_string(),
			Self::Utc(at) => at.format_iso8601_secs(),
			Self::Local { clock, .. } => clock.clone(),
		}
		.replace(['-', ':'], "")
	}
}

impl IcalZones<'_> {
	/// The zone `tzid` names, by IANA or by Windows, `None` for one known only
	/// by its rules, ie Outlook's `Customized Time Zone`.
	pub fn zone(&self, tzid: &str) -> Option<TimeZoneId> {
		// some servers put a path before the name
		let tails = |name: &str| {
			WindowsZone::read(name).or_else(|| {
				name.match_indices('/').find_map(|(index, _)| {
					TimeZoneId::parse(&name[index + 1..]).ok()
				})
			})
		};
		tails(tzid).or_else(|| {
			self.calendar
				.children("VTIMEZONE")
				.find(|zone| zone.text("TZID") == tzid)
				.and_then(|zone| tails(&zone.text("X-LIC-LOCATION")))
		})
	}

	/// Whether the instant of `time` can be told.
	pub fn places(&self, time: &IcalTime) -> bool {
		match time {
			IcalTime::Local { zone: Some(_), .. } => self.time(time).is_ok(),
			_ => true,
		}
	}

	/// One in a zone with no name anybody knows is given by the calendar's own
	/// clock.
	///
	/// # Errors
	/// Errors for a day, and in a zone nothing here knows.
	pub fn time(&self, time: &IcalTime) -> Result<ZonedTime> {
		match time {
			IcalTime::Day(day) => bevybail!("`{day}` is a day and no time"),
			IcalTime::Utc(at) => ZonedTime::new(*at, TimeZoneId::utc()).xok(),
			IcalTime::Local { clock, zone: None } => {
				ZonedTime::from_local(clock, self.floating.clone())
			}
			IcalTime::Local {
				clock,
				zone: Some(tzid),
			} => {
				if let Some(zone) = self.zone(tzid) {
					return ZonedTime::from_local(clock, zone);
				}
				self.calendar
					.children("VTIMEZONE")
					.find(|zone| zone.text("TZID") == *tzid)
					.and_then(|zone| ZoneRules(zone).instant(clock))
					.map(|at| ZonedTime::new(at, self.floating.clone()))
					.ok_or_else(|| {
						bevyhow!(
							"it is in the time zone `{tzid}`, which is unknown"
						)
					})
			}
		}
	}

	/// When `component` is. The end iCalendar writes is excluded, so whole days
	/// end the day before.
	pub fn span(&self, component: &IcalComponent) -> Result<EventSpan> {
		let start = component
			.get("DTSTART")
			.ok_or_else(|| bevyhow!("it does not say when it starts"))?;
		let start = IcalTime::read(start)?;
		let end = component.get("DTEND").map(IcalTime::read).transpose()?;
		let lasts = component
			.get("DURATION")
			.map(|property| IcalDuration::parse(&property.value))
			.transpose()?;
		if let IcalTime::Day(first) = start {
			let last = match (end, lasts) {
				(Some(IcalTime::Day(end)), _) => end.add_days(-1),
				(_, Some(lasts)) => first.add_days(lasts.days - 1),
				_ => first,
			};
			// one that ends as it begins is of that day
			return EventSpan::Days(DateRange::days(first, last.max(first))?)
				.xok();
		}
		let start = self.time(&start)?;
		let end = match (end, lasts) {
			(Some(end), _) => self.time(&end)?,
			(None, Some(lasts)) => lasts.after(&start)?,
			(None, None) => start.clone(),
		};
		// a program that wrote it backwards meant an instant
		let end = match end.at < start.at {
			true => start.clone(),
			false => end,
		};
		EventSpan::Times(TimeSpan::new(start, end)?).xok()
	}

	/// What tells an occurrence from the others of its series: the day or the
	/// instant it would be on, whatever it was moved to.
	pub fn stamp(&self, time: &IcalTime) -> Result<IcalTime> {
		match time {
			IcalTime::Day(day) => IcalTime::Day(*day),
			time => IcalTime::Utc(self.time(time)?.at),
		}
		.xok()
	}
}

impl IcalDuration {
	/// `P15DT5H0M20S` or `P7W`.
	pub fn parse(text: &str) -> Result<Self> {
		let unread = || bevyhow!("its length is no duration");
		let text = text.trim();
		let (sign, text) = match text.strip_prefix('-') {
			Some(text) => (-1, text),
			None => (1, text.strip_prefix('+').unwrap_or(text)),
		};
		let mut duration = Self { days: 0, secs: 0 };
		let mut number = String::new();
		let mut is_time = false;
		for char in text.strip_prefix('P').ok_or_else(unread)?.chars() {
			if char.is_ascii_digit() {
				number.push(char);
				continue;
			}
			if char == 'T' && number.is_empty() {
				is_time = true;
				continue;
			}
			let count = number.parse::<i64>().map_err(|_| unread())?;
			number.clear();
			let count = count.saturating_mul(sign);
			match (char, is_time) {
				('W', false) => duration.days += count.saturating_mul(7),
				('D', false) => duration.days += count,
				('H', true) => duration.secs += count.saturating_mul(3_600),
				('M', true) => duration.secs += count.saturating_mul(60),
				('S', true) => duration.secs += count,
				_ => return Err(unread()),
			}
		}
		match number.is_empty() {
			true => duration.xok(),
			false => Err(unread()),
		}
	}

	/// The time it ends, begun at `start`.
	pub fn after(&self, start: &ZonedTime) -> Result<ZonedTime> {
		let local = start.format_local()?;
		let (_, clock) = local.split_once('T').unwrap_or_default();
		let day = start.date()?.add_days(self.days);
		let end = match self.days {
			0 => start.clone(),
			_ => ZonedTime::from_local(
				&format!("{day}T{clock}"),
				start.zone.clone(),
			)?,
		};
		ZonedTime::new(
			Timestamp::from_millis(end.at.millis() + self.secs * 1_000),
			end.zone,
		)
		.xok()
	}
}

/// A `VTIMEZONE`, by what it says itself, ie the
/// `(UTC+10:00) Canberra, Melbourne, Sydney` of an invitation.
struct ZoneRules<'a>(&'a IcalComponent);

impl ZoneRules<'_> {
	/// When a clock there reads `clock`. `None` where a rule of it is more than
	/// a day of each year.
	fn instant(&self, clock: &str) -> Option<Timestamp> {
		let clock = Timestamp::parse_rfc3339(&format!("{clock}Z"))?.secs();
		// the change last before then, or else what the first of all was from
		let mut last = None::<(i64, i64)>;
		let mut first = None::<(i64, i64)>;
		for observance in &self.0.components {
			let start = Self::clock(&observance.get("DTSTART")?.value)?;
			let from = Self::offset(&observance.get("TZOFFSETFROM")?.value)?;
			let to = Self::offset(&observance.get("TZOFFSETTO")?.value)?;
			if first.is_none_or(|(known, _)| start < known) {
				first = Some((start, from));
			}
			let mut changes = vec![start];
			for dates in observance.all("RDATE") {
				for date in dates.value.split(',') {
					changes.push(Self::clock(date)?);
				}
			}
			for rule in observance.all("RRULE") {
				changes.extend(Self::yearly(&rule.value, start, clock)?);
			}
			for change in changes.into_iter().filter(|at| *at <= clock) {
				if last.is_none_or(|(known, _)| change >= known) {
					last = Some((change, to));
				}
			}
		}
		let (_, offset) = last.or(first)?;
		Timestamp::from_secs(clock - offset).xsome()
	}

	/// The changes a rule makes in the year of `clock` and the one before it.
	fn yearly(rule: &str, start: i64, clock: i64) -> Option<Vec<i64>> {
		let day_of = |secs: i64| Date::from(Timestamp::from_secs(secs));
		let first = day_of(start);
		let span = EventSpan::Days(DateRange::days(first, first).ok()?);
		let rule = Recurrence::parse_rrule(rule, &span)?;
		if rule.interval != 1 {
			return None;
		}
		let (year, ..) = day_of(clock).civil();
		let mut changes = Vec::new();
		for year in [year - 1, year] {
			let day = match &rule.frequency {
				Frequency::YearlyOnDay { month, day } => {
					Date::from_civil(year, *month as u32, *day as u32).ok()?
				}
				Frequency::YearlyOnWeekday { month, week, day } => {
					Self::weekday_of(year, *month as u32, *week, *day)?
				}
				_ => return None,
			};
			let is_on = match rule.ends {
				RecurrenceEnd::Never => true,
				RecurrenceEnd::On(last) => day <= last,
				RecurrenceEnd::After { .. } => return None,
			};
			if is_on && day >= first {
				let time = start.rem_euclid(ZoneWriter::DAY);
				changes.push(day.days() * ZoneWriter::DAY + time);
			}
		}
		changes.xsome()
	}

	fn weekday_of(
		year: i64,
		month: u32,
		week: WeekOfMonth,
		day: Weekday,
	) -> Option<Date> {
		// the first day it may be, seven of which hold one of each
		let from = match week {
			WeekOfMonth::Last => {
				let next = match month {
					12 => Date::from_civil(year + 1, 1, 1).ok()?,
					month => Date::from_civil(year, month + 1, 1).ok()?,
				};
				next.add_days(-7)
			}
			week => Date::from_civil(year, month, 1)
				.ok()?
				.add_days((week.ordinal() as i64 - 1) * 7),
		};
		(0..7)
			.map(|days| from.add_days(days))
			.find(|date| Weekday::of(*date) == day)
	}

	/// What a clock reads, in seconds as if it were UTC's.
	fn clock(value: &str) -> Option<i64> {
		match IcalTime::parse(value, None)? {
			IcalTime::Local { clock, .. } => {
				Timestamp::parse_rfc3339(&format!("{clock}Z"))
			}
			IcalTime::Utc(_) | IcalTime::Day(_) => None,
		}
		.map(|clock| clock.secs())
	}

	/// `+1000`, or with seconds.
	fn offset(value: &str) -> Option<i64> {
		let value = value.trim();
		let (sign, digits) = match value.strip_prefix('-') {
			Some(digits) => (-1, digits),
			None => (1, value.strip_prefix('+')?),
		};
		let pair =
			|from: usize| digits.get(from..from + 2)?.parse::<i64>().ok();
		let secs = match digits.len() {
			4 => 0,
			6 => pair(4)?,
			_ => return None,
		};
		Some(sign * (pair(0)? * 3_600 + pair(2)? * 60 + secs))
	}
}

/// Writes the `VTIMEZONE` iCalendar asks for beside a time in a zone.
pub(crate) struct ZoneWriter;

impl ZoneWriter {
	/// How long after its start a series with no end is told of its zone's
	/// changes.
	const YEARS: i64 = 20;
	const DAY: i64 = 24 * 60 * 60;

	/// Add to `calendar` each zone `span` is in that it lacks.
	pub fn add(
		calendar: &mut IcalComponent,
		span: &EventSpan,
		is_series: bool,
	) -> Result {
		let EventSpan::Times(span) = span else {
			return OK;
		};
		let years = match is_series {
			true => Self::YEARS,
			false => 1,
		};
		for time in [&span.start, &span.end] {
			let zone = &time.zone;
			let has = calendar
				.children("VTIMEZONE")
				.any(|held| held.text("TZID") == zone.as_str());
			if *zone == TimeZoneId::utc() || has {
				continue;
			}
			let year = 366 * Self::DAY;
			let since = time.at.secs() - year;
			let until = time.at.secs() + years * year;
			let zone = Self::write(zone, since, until)?;
			// a zone comes before what is in it
			calendar.components.insert(0, zone);
		}
		OK
	}

	/// Each change of the zone's offset between two instants, as the dates it
	/// happens on rather than as a rule, which holds for any zone there is
	/// ([RFC 5545 §3.6.5](https://www.rfc-editor.org/rfc/rfc5545#section-3.6.5)).
	fn write(
		zone: &TimeZoneId,
		since: i64,
		until: i64,
	) -> Result<IcalComponent> {
		const STEP: i64 = 7 * ZoneWriter::DAY;
		// 1. the offset it starts with, then each it changes to
		let mut offset = Self::offset(zone, since)?;
		let mut changes = vec![(since, offset, offset)];
		let mut checked = since;
		while checked < until {
			let next = checked + STEP;
			if Self::offset(zone, next)? != offset {
				let (mut before, mut after) = (checked, next);
				while after - before > 1 {
					let middle = before + (after - before) / 2;
					match Self::offset(zone, middle)? == offset {
						true => before = middle,
						false => after = middle,
					}
				}
				let changed = Self::offset(zone, after)?;
				changes.push((after, offset, changed));
				offset = changed;
				checked = after;
				continue;
			}
			checked = next;
		}
		// 2. those alike together
		let mut component = IcalComponent::new("VTIMEZONE");
		component.push(IcalProperty::text_of("TZID", zone.as_str()));
		for (index, (at, from, to)) in changes.iter().enumerate() {
			let is_like = |change: &&(i64, i64, i64)| {
				(change.1, change.2) == (*from, *to)
			};
			if changes[..index].iter().any(|change| is_like(&change)) {
				continue;
			}
			let local = |at: i64| {
				IcalTime::Utc(Timestamp::from_secs(at + from))
					.value()
					.replace('Z', "")
			};
			let mut observance = IcalComponent::new(match to > from {
				true => "DAYLIGHT",
				false => "STANDARD",
			});
			observance.push(IcalProperty::new("DTSTART", local(*at)));
			observance.push(IcalProperty::new(
				"TZOFFSETFROM",
				Self::format_offset(*from),
			));
			observance.push(IcalProperty::new(
				"TZOFFSETTO",
				Self::format_offset(*to),
			));
			let again = changes[index + 1..]
				.iter()
				.filter(is_like)
				.map(|(at, ..)| local(*at))
				.collect::<Vec<_>>();
			if !again.is_empty() {
				observance.push(IcalProperty::new("RDATE", again.join(",")));
			}
			component.components.push(observance);
		}
		component.xok()
	}

	/// How many seconds a clock in `zone` is ahead of UTC.
	fn offset(zone: &TimeZoneId, secs: i64) -> Result<i64> {
		let at = Timestamp::from_secs(secs);
		let local = ZonedTime::new(at, zone.clone()).format_local()?;
		Timestamp::parse_rfc3339(&format!("{local}Z"))
			.map(|local| local.secs() - secs)
			.ok_or_else(|| bevyhow!("`{zone}` has no clock then"))
	}

	/// `+1100`, or with seconds where it has any.
	fn format_offset(offset: i64) -> String {
		let sign = if offset < 0 { '-' } else { '+' };
		let offset = offset.abs();
		let (hours, minutes, secs) =
			(offset / 3_600, offset / 60 % 60, offset % 60);
		match secs {
			0 => format!("{sign}{hours:02}{minutes:02}"),
			secs => format!("{sign}{hours:02}{minutes:02}{secs:02}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn sydney() -> TimeZoneId { TimeZoneId::parse("Australia/Sydney").unwrap() }

	fn span(lines: &str) -> Result<EventSpan> {
		let text = format!(
			"BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Custom\n\
			 X-LIC-LOCATION:America/New_York\nEND:VTIMEZONE\nBEGIN:VEVENT\n\
			 {lines}\nEND:VEVENT\nEND:VCALENDAR"
		);
		let calendar = IcalComponent::parse(&text)?;
		IcalZones {
			calendar: &calendar,
			floating: &sydney(),
		}
		.span(&calendar.components[1])
	}

	/// How an event may say when it is, all of RFC 5545 §3.6.1.
	#[beet::test]
	fn reads_when_an_event_is() {
		for (lines, said) in [
			(
				"DTSTART;VALUE=DATE:20270301\nDTEND;VALUE=DATE:20270303",
				"2027-03-01 2027-03-02",
			),
			("DTSTART;VALUE=DATE:20270301", "2027-03-01 2027-03-01"),
			(
				"DTSTART;VALUE=DATE:20270301\nDURATION:P1W",
				"2027-03-01 2027-03-07",
			),
			(
				"DTSTART:20270301T090000Z\nDTEND:20270301T100000Z",
				"2027-03-01T09:00:00+00:00 2027-03-01T10:00:00+00:00",
			),
			// a day the clocks go back within is not 24 hours
			(
				"DTSTART;TZID=Australia/Sydney:20270403T120000\nDURATION:P1D",
				"2027-04-03T12:00:00+11:00 2027-04-04T12:00:00+10:00",
			),
			(
				"DTSTART:20270301T090000\nDURATION:PT1H30M",
				"2027-03-01T09:00:00+11:00 2027-03-01T10:30:00+11:00",
			),
			(
				"DTSTART;TZID=/citadel.org/20210210_1/Europe/Paris:20270301T090000",
				"2027-03-01T09:00:00+01:00 2027-03-01T09:00:00+01:00",
			),
			(
				"DTSTART;TZID=\"W. Europe Standard Time\":20270301T090000",
				"2027-03-01T09:00:00+01:00 2027-03-01T09:00:00+01:00",
			),
			(
				"DTSTART;TZID=Custom:20270301T090000",
				"2027-03-01T09:00:00-05:00 2027-03-01T09:00:00-05:00",
			),
		] {
			match span(lines).unwrap() {
				EventSpan::Days(days) => {
					let (first, last) = days.to_days().unwrap();
					format!("{first} {last}")
				}
				EventSpan::Times(span) => format!(
					"{} {}",
					span.start.format_rfc3339().unwrap(),
					span.end.format_rfc3339().unwrap()
				),
			}
			.as_str()
			.xpect_eq(said);
		}
		for lines in [
			"SUMMARY:Harvest",
			"DTSTART:tomorrow",
			"DTSTART:20270301T0900",
			"DTSTART:20271301T090000Z",
			"DTSTART;TZID=Customized Time Zone:20270301T090000",
			"DTSTART:20270301T090000Z\nDURATION:1H",
		] {
			span(lines).unwrap_err();
		}
	}

	/// By New York's rules, as Outlook writes them, and their changes by date.
	#[beet::test]
	fn reads_a_zone_by_its_rules() {
		let time = |rules: [&str; 2], clock: &str| {
			let text = format!(
				"BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:By hand\n\
				 BEGIN:STANDARD\nDTSTART:16011104T020000\n{}\n\
				 TZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nEND:STANDARD\n\
				 BEGIN:DAYLIGHT\nDTSTART:16010311T020000\n{}\n\
				 TZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nEND:DAYLIGHT\n\
				 END:VTIMEZONE\nEND:VCALENDAR",
				rules[0], rules[1]
			);
			let calendar = IcalComponent::parse(&text).unwrap();
			let zones = IcalZones {
				calendar: &calendar,
				floating: &TimeZoneId::utc(),
			};
			let time = IcalTime::parse(clock, Some("By hand".into())).unwrap();
			zones.time(&time).map(|time| time.format_rfc3339().unwrap())
		};
		let by_rule = [
			"RRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11",
			"RRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3",
		];
		let by_date = [
			"RDATE:20261101T020000,20271107T020000",
			"RDATE:20260308T020000,20270314T020000",
		];
		for rules in [by_rule, by_date] {
			for (clock, at) in [
				("20270101T090000", "2027-01-01T14:00:00+00:00"),
				("20270314T015900", "2027-03-14T06:59:00+00:00"),
				("20270314T030000", "2027-03-14T07:00:00+00:00"),
				("20271107T005900", "2027-11-07T04:59:00+00:00"),
				("20271107T030000", "2027-11-07T08:00:00+00:00"),
			] {
				time(rules, clock).unwrap().as_str().xpect_eq(at);
			}
		}
		// one of a kind nothing here reads is unknown, and never guessed at
		let odd =
			"RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=SU;BYMONTHDAY=8,9,10,11,12";
		time([by_rule[0], odd], "20270101T090000").unwrap_err();
	}

	/// Sydney goes back an hour on the first Sunday of April and on on the
	/// first of October, and Brisbane never does.
	#[beet::test]
	fn writes_a_zone() {
		let start = |zone: &str| {
			let zone = TimeZoneId::parse(zone).unwrap();
			ZonedTime::from_local("2027-03-01T09:00", zone).unwrap()
		};
		let write = |zone: &str| {
			let mut calendar = IcalComponent::new("VCALENDAR");
			let span = EventSpan::Times(
				TimeSpan::new(start(zone), start(zone)).unwrap(),
			);
			ZoneWriter::add(&mut calendar, &span, false).unwrap();
			calendar.write().replace("\r\n ", "").replace("\r\n", "\n")
		};
		write("Australia/Sydney").as_str().xpect_eq(
			"BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Australia/Sydney\n\
			 BEGIN:STANDARD\nDTSTART:20260228T090000\nTZOFFSETFROM:+1100\n\
			 TZOFFSETTO:+1100\nEND:STANDARD\n\
			 BEGIN:STANDARD\nDTSTART:20260405T030000\nTZOFFSETFROM:+1100\n\
			 TZOFFSETTO:+1000\nRDATE:20270404T030000\nEND:STANDARD\n\
			 BEGIN:DAYLIGHT\nDTSTART:20261004T020000\nTZOFFSETFROM:+1000\n\
			 TZOFFSETTO:+1100\nRDATE:20271003T020000\nEND:DAYLIGHT\n\
			 END:VTIMEZONE\nEND:VCALENDAR\n",
		);
		write("Australia/Brisbane")
			.matches("TZOFFSETTO:+1000")
			.count()
			.xpect_eq(1);
		write("UTC").contains("VTIMEZONE").xpect_false();
	}
}
