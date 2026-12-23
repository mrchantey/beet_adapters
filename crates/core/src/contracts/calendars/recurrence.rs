//! [`Recurrence`] as an iCalendar rule, the text three calendars keep it in.
use crate::prelude::*;
use beet::prelude::*;

impl Recurrence {
	/// The value of an `RRULE`, ie `FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE`
	/// ([RFC 5545 §3.3.10](https://www.rfc-editor.org/rfc/rfc5545#section-3.3.10)),
	/// of a series whose first event is at `first`.
	///
	/// # Errors
	/// Errors on a rule that names no day there is, or never occurs.
	pub fn to_rrule(&self, first: &EventSpan) -> Result<String> {
		let day_of_month = |day: u8| match (1..=31).contains(&day) {
			true => format!("BYMONTHDAY={day}").xok(),
			false => bevybail!("no month has a day {day}"),
		};
		let month = |month: u8| match (1..=12).contains(&month) {
			true => format!("BYMONTH={month}").xok(),
			false => bevybail!("no year has a month {month}"),
		};
		let weekday = |week: &WeekOfMonth, day: &Weekday| {
			format!("BYDAY={}{}", week.ordinal(), day.code())
		};
		let mut parts = match &self.frequency {
			Frequency::Daily => vec!["FREQ=DAILY".to_string()],
			Frequency::Weekly { days } if days.is_empty() => {
				bevybail!("a weekly event names the days it is on")
			}
			Frequency::Weekly { days } => {
				let days = days.iter().map(Weekday::code).collect::<Vec<_>>();
				vec!["FREQ=WEEKLY".into(), format!("BYDAY={}", days.join(","))]
			}
			Frequency::MonthlyOnDay { day } => {
				vec!["FREQ=MONTHLY".into(), day_of_month(*day)?]
			}
			Frequency::MonthlyOnWeekday { week, day } => {
				vec!["FREQ=MONTHLY".into(), weekday(week, day)]
			}
			Frequency::YearlyOnDay { month: of, day } => {
				vec!["FREQ=YEARLY".into(), month(*of)?, day_of_month(*day)?]
			}
			Frequency::YearlyOnWeekday {
				month: of,
				week,
				day,
			} => vec!["FREQ=YEARLY".into(), month(*of)?, weekday(week, day)],
		};
		match self.interval {
			0 => bevybail!("an event repeats every 1 or more, not every 0"),
			1 => {}
			interval => parts.insert(1, format!("INTERVAL={interval}")),
		}
		match &self.ends {
			RecurrenceEnd::Never => {}
			RecurrenceEnd::After { occurrences: 0 } => {
				bevybail!("an event that ends after 0 occurrences is none")
			}
			RecurrenceEnd::After { occurrences } => {
				parts.push(format!("COUNT={occurrences}"));
			}
			RecurrenceEnd::On(last) => {
				// of the same kind as the start: a day, or an instant in UTC
				let until = match first {
					EventSpan::Days(_) => last.to_string(),
					EventSpan::Times(span) => {
						let next = ZonedTime::start_of_day(
							last.add_days(1),
							span.start.zone.clone(),
						)?;
						Timestamp::from_millis(next.at.millis() - 1_000)
							.format_iso8601_secs()
					}
				};
				parts.push(format!("UNTIL={}", until.replace(['-', ':'], "")));
			}
		}
		parts.join(";").xok()
	}

	/// Read the value of an `RRULE` of a series whose first event is at
	/// `first`, which says what the rule leaves out, ie which day of the week.
	/// `None` for one this cannot hold, ie the last working day of a month.
	pub fn parse_rrule(rule: &str, first: &EventSpan) -> Option<Self> {
		let start = first.first_day().ok()?;
		let (_, start_month, start_day) = start.civil();
		// 1. its parts, each at most once
		let mut parts = HashMap::<String, String>::default();
		for part in rule.trim().split(';').filter(|part| !part.is_empty()) {
			let (name, value) = part.split_once('=')?;
			let value = value.trim().to_ascii_uppercase();
			if parts
				.insert(name.trim().to_ascii_uppercase(), value)
				.is_some()
			{
				return None;
			}
		}
		let mut number = |name: &str| match parts.remove(name) {
			Some(value) => value.parse::<i32>().ok().map(Some),
			None => Some(None),
		};
		let interval = number("INTERVAL")?.unwrap_or(1);
		let interval = u32::try_from(interval).ok().filter(|by| *by > 0)?;
		let count = number("COUNT")?;
		let month = number("BYMONTH")?;
		let day_of_month = number("BYMONTHDAY")?;
		let position = number("BYSETPOS")?;
		let mut days = match parts.remove("BYDAY") {
			Some(days) => days
				.split(',')
				.map(Self::parse_day)
				.collect::<Option<Vec<_>>>()?,
			None => Vec::new(),
		};
		// 2. how often, a part that means more than it can hold being refused
		let frequency = parts.remove("FREQ")?;
		let week_start = parts.remove("WKST");
		let day =
			u8::try_from(day_of_month.unwrap_or(start_day as i32)).ok()?;
		let on_weekday = match (days.as_slice(), position) {
			([(Some(week), day)], None) => Some((*week, *day)),
			([(None, day)], Some(week)) => Some((week, *day)),
			([], None) => None,
			_ if frequency == "WEEKLY" => None,
			_ => return None,
		};
		let on_weekday = match on_weekday {
			Some(_) if day_of_month.is_some() => return None,
			Some((week, day)) => Some((WeekOfMonth::from_ordinal(week)?, day)),
			None => None,
		};
		let frequency = match (frequency.as_str(), on_weekday) {
			("DAILY", None) if month.is_none() && day_of_month.is_none() => {
				Frequency::Daily
			}
			("WEEKLY", None)
				if month.is_none()
					&& day_of_month.is_none()
					&& position.is_none() =>
			{
				if days.iter().any(|(week, _)| week.is_some()) {
					return None;
				}
				if days.is_empty() {
					days.push((None, Weekday::of(start)));
				}
				// which day begins the week decides which are skipped
				if interval > 1
					&& days.len() > 1
					&& week_start.is_some_and(|day| day != "MO")
				{
					return None;
				}
				Frequency::Weekly {
					days: days.into_iter().map(|(_, day)| day).collect(),
				}
			}
			("MONTHLY", None) if month.is_none() => {
				Frequency::MonthlyOnDay { day }
			}
			("MONTHLY", Some((week, day))) if month.is_none() => {
				Frequency::MonthlyOnWeekday { week, day }
			}
			("YEARLY", None) => Frequency::YearlyOnDay {
				month: Self::month(month, start_month)?,
				day,
			},
			// with no month, a weekday is counted through the whole year
			("YEARLY", Some((week, day))) => Frequency::YearlyOnWeekday {
				month: Self::month(Some(month?), start_month)?,
				week,
				day,
			},
			_ => return None,
		};
		// 3. until when
		let ends = match (count, parts.remove("UNTIL")) {
			(None, None) => RecurrenceEnd::Never,
			(Some(count), None) => RecurrenceEnd::After {
				occurrences: u32::try_from(count).ok()?,
			},
			(None, Some(until)) => {
				RecurrenceEnd::On(Self::parse_until(&until, first)?)
			}
			(Some(_), Some(_)) => return None,
		};
		parts.is_empty().then_some(Self {
			frequency,
			interval,
			ends,
		})
	}

	fn month(month: Option<i32>, start: u32) -> Option<u8> {
		u8::try_from(month.unwrap_or(start as i32))
			.ok()
			.filter(|month| (1..=12).contains(month))
	}

	/// `MO`, or `-1FR` for the last Friday.
	fn parse_day(text: &str) -> Option<(Option<i32>, Weekday)> {
		let text = text.trim();
		let (week, code) = text.split_at_checked(text.len().checked_sub(2)?)?;
		let week = match week {
			"" => None,
			week => Some(week.parse::<i32>().ok()?),
		};
		Weekday::ALL
			.into_iter()
			.find(|day| day.code() == code)
			.map(|day| (week, day))
	}

	/// The last day an event may start on, `until` being a day, an instant in
	/// UTC or a wall clock's reading.
	fn parse_until(until: &str, first: &EventSpan) -> Option<Date> {
		let (day, time) = match until.split_once('T') {
			Some((day, time)) => (day, Some(time)),
			None => (until, None),
		};
		let part = |text: &str, from: usize, to: usize| {
			text.get(from..to).map(ToString::to_string)
		};
		let day =
			[part(day, 0, 4)?, part(day, 4, 6)?, part(day, 6, 8)?].join("-");
		let day = Date::parse(&day).ok()?;
		let (Some(time), EventSpan::Times(span)) = (time, first) else {
			return Some(day);
		};
		let zone = span.start.zone.clone();
		let clock =
			[part(time, 0, 2)?, part(time, 2, 4)?, part(time, 4, 6)?].join(":");
		let until = match time.ends_with('Z') {
			true => ZonedTime::new(
				Timestamp::parse_rfc3339(&format!("{day}T{clock}Z"))?,
				zone.clone(),
			),
			false => {
				ZonedTime::from_local(&format!("{day}T{clock}"), zone.clone())
					.ok()?
			}
		};
		// the day it ends counts only where it ends after an event would start
		let day = until.date().ok()?;
		let local = span.start.format_local().ok()?;
		let (_, clock) = local.split_once('T')?;
		let start =
			ZonedTime::from_local(&format!("{day}T{clock}"), zone).ok()?;
		Some(match start.at <= until.at {
			true => day,
			false => day.add_days(-1),
		})
	}
}

impl EventSpan {
	/// The day it starts on, by its own zone's clock.
	pub fn first_day(&self) -> Result<Date> {
		match self {
			Self::Days(days) => days.to_days().map(|(first, _)| first),
			Self::Times(span) => span.start.date(),
		}
	}

	/// The instants it covers, whole days being those of `zone`.
	pub fn range_in(&self, zone: &TimeZoneId) -> Result<TimeRange> {
		match self {
			Self::Times(span) => span.range().xok(),
			Self::Days(days) => {
				let (first, last) = days.to_days()?;
				let start = |day| ZonedTime::start_of_day(day, zone.clone());
				TimeRange::new(start(first)?.at, start(last.add_days(1))?.at)
			}
		}
	}

	/// Whether it touches `during`, whole days being those of `zone`. One of no
	/// length does where it is within.
	pub fn touches(
		&self,
		during: &TimeRange,
		zone: &TimeZoneId,
	) -> Result<bool> {
		let range = self.range_in(zone)?;
		(range.since < during.until
			&& (range.until > during.since || range.since >= during.since))
			.xok()
	}
}

impl Weekday {
	/// From Monday.
	pub const ALL: [Self; 7] = [
		Self::Monday,
		Self::Tuesday,
		Self::Wednesday,
		Self::Thursday,
		Self::Friday,
		Self::Saturday,
		Self::Sunday,
	];

	/// The day of the week `date` is.
	pub fn of(date: Date) -> Self {
		// the first of 1970 was a Thursday
		Self::ALL[(date.days() + 3).rem_euclid(7) as usize]
	}

	/// As iCalendar writes it, ie `MO`.
	pub fn code(&self) -> &'static str {
		match self {
			Self::Monday => "MO",
			Self::Tuesday => "TU",
			Self::Wednesday => "WE",
			Self::Thursday => "TH",
			Self::Friday => "FR",
			Self::Saturday => "SA",
			Self::Sunday => "SU",
		}
	}
}

impl WeekOfMonth {
	/// As iCalendar counts it, the last being `-1`.
	pub fn ordinal(&self) -> i32 {
		match self {
			Self::First => 1,
			Self::Second => 2,
			Self::Third => 3,
			Self::Fourth => 4,
			Self::Last => -1,
		}
	}

	fn from_ordinal(ordinal: i32) -> Option<Self> {
		[
			Self::First,
			Self::Second,
			Self::Third,
			Self::Fourth,
			Self::Last,
		]
		.into_iter()
		.find(|week| week.ordinal() == ordinal)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Nine until ten in Sydney on Wednesday 6 January 2027.
	fn times() -> EventSpan {
		let time = |local| {
			ZonedTime::from_local(
				local,
				TimeZoneId::parse("Australia/Sydney").unwrap(),
			)
			.unwrap()
		};
		EventSpan::Times(
			TimeSpan::new(time("2027-01-06T09:00"), time("2027-01-06T10:00"))
				.unwrap(),
		)
	}

	fn days() -> EventSpan {
		let day = Date::parse("2027-01-06").unwrap();
		EventSpan::Days(DateRange::days(day, day).unwrap())
	}

	#[beet::test]
	fn writes_what_it_reads() {
		for (span, rule) in [
			(times(), "FREQ=DAILY"),
			(times(), "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=6"),
			(times(), "FREQ=MONTHLY;BYMONTHDAY=31"),
			(times(), "FREQ=MONTHLY;BYDAY=-1FR"),
			(times(), "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29"),
			(days(), "FREQ=YEARLY;BYMONTH=11;BYDAY=1TU;UNTIL=20301231"),
			// the last second of a summer's day in Sydney
			(times(), "FREQ=DAILY;UNTIL=20270110T125959Z"),
		] {
			Recurrence::parse_rrule(rule, &span)
				.unwrap()
				.to_rrule(&span)
				.unwrap()
				.as_str()
				.xpect_eq(rule);
		}
	}

	#[beet::test]
	fn takes_from_the_first_event_what_a_rule_leaves_out() {
		let read =
			|rule| Recurrence::parse_rrule(rule, &times()).unwrap().frequency;
		read("FREQ=WEEKLY;WKST=SU").xpect_eq(Frequency::Weekly {
			days: vec![Weekday::Wednesday],
		});
		read("FREQ=MONTHLY").xpect_eq(Frequency::MonthlyOnDay { day: 6 });
		read("FREQ=YEARLY")
			.xpect_eq(Frequency::YearlyOnDay { month: 1, day: 6 });
		read("FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2").xpect_eq(
			Frequency::MonthlyOnWeekday {
				week: WeekOfMonth::Second,
				day: Weekday::Tuesday,
			},
		);
	}

	/// The day an end falls on counts only where an event would have begun.
	#[beet::test]
	fn ends_on_the_last_day_one_may_start() {
		for (until, last) in [
			("20270110T000000Z", "2027-01-10"),
			("20270109T220000Z", "2027-01-10"),
			("20270109T215959Z", "2027-01-09"),
			("20270110T090000", "2027-01-10"),
			("20270110T085959", "2027-01-09"),
			("20270110", "2027-01-10"),
		] {
			Recurrence::parse_rrule(
				&format!("FREQ=DAILY;UNTIL={until}"),
				&times(),
			)
			.unwrap()
			.ends
			.xpect_eq(RecurrenceEnd::On(Date::parse(last).unwrap()));
		}
	}

	#[beet::test]
	fn refuses_what_it_cannot_hold() {
		for rule in [
			"FREQ=HOURLY",
			"FREQ=DAILY;BYDAY=MO",
			"FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
			"FREQ=MONTHLY;BYDAY=5MO",
			"FREQ=MONTHLY;BYMONTHDAY=-1",
			"FREQ=MONTHLY;BYMONTHDAY=1,15",
			"FREQ=YEARLY;BYDAY=20MO",
			"FREQ=YEARLY;BYDAY=1MO",
			"FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU;WKST=SU",
			"FREQ=WEEKLY;BYDAY=",
			"FREQ=DAILY;BYHOUR=9",
			"FREQ=DAILY;COUNT=2;UNTIL=20270110",
			"",
		] {
			Recurrence::parse_rrule(rule, &times()).xpect_none();
		}
		Recurrence {
			frequency: Frequency::Weekly { days: Vec::new() },
			interval: 1,
			ends: RecurrenceEnd::Never,
		}
		.to_rrule(&times())
		.unwrap_err();
	}

	/// Whole days are those of the calendar.
	#[beet::test]
	fn touches_what_it_overlaps() {
		let zone = TimeZoneId::parse("Australia/Sydney").unwrap();
		let during = |since, until| {
			let instant = |text| Timestamp::parse_rfc3339(text).unwrap();
			TimeRange::new(instant(since), instant(until)).unwrap()
		};
		let morning = during("2027-01-05T13:00:00Z", "2027-01-05T22:00:00Z");
		days().touches(&morning, &zone).unwrap().xpect_true();
		// up to nine, when it starts
		times().touches(&morning, &zone).unwrap().xpect_false();
		let before = during("2027-01-05T12:00:00Z", "2027-01-05T13:00:00Z");
		days().touches(&before, &zone).unwrap().xpect_false();
	}
}
