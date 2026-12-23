//! How an event repeats, as Graph writes it.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// A
/// [patternedRecurrence](https://learn.microsoft.com/en-us/graph/api/resources/patternedrecurrence),
/// what repeats and for how long.
#[derive(Deserialize)]
pub(super) struct OutlookRecurrence {
	pattern: OutlookPattern,
	range: OutlookRange,
}

/// A
/// [recurrencePattern](https://learn.microsoft.com/en-us/graph/api/resources/recurrencepattern),
/// what its kind does not go by being `0` or empty.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutlookPattern {
	#[serde(rename = "type")]
	kind: SmolStr,
	interval: u32,
	month: Option<u8>,
	day_of_month: Option<u8>,
	#[serde(default)]
	days_of_week: Vec<SmolStr>,
	first_day_of_week: Option<SmolStr>,
	index: Option<SmolStr>,
}

/// A
/// [recurrenceRange](https://learn.microsoft.com/en-us/graph/api/resources/recurrencerange),
/// its last day included.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutlookRange {
	#[serde(rename = "type")]
	kind: SmolStr,
	end_date: Option<SmolStr>,
	number_of_occurrences: Option<u32>,
}

impl OutlookRecurrence {
	const WEEKS: [(&'static str, WeekOfMonth); 5] = [
		("first", WeekOfMonth::First),
		("second", WeekOfMonth::Second),
		("third", WeekOfMonth::Third),
		("fourth", WeekOfMonth::Fourth),
		("last", WeekOfMonth::Last),
	];

	/// `json` where it is a rule the contract can hold, else as it is written.
	pub fn read(json: &Json) -> Repeats {
		match serde_json::from_value::<Self>(json.clone())
			.ok()
			.and_then(|rule| rule.rule())
		{
			Some(rule) => Repeats::Rule(rule),
			None => Repeats::Other(json.to_string().into()),
		}
	}

	fn rule(&self) -> Option<Recurrence> {
		let OutlookPattern {
			kind,
			interval,
			month,
			day_of_month,
			days_of_week,
			first_day_of_week,
			index,
		} = &self.pattern;
		// 1. the days it names
		let days = days_of_week
			.iter()
			.map(|day| Self::weekday(day))
			.collect::<Option<Vec<_>>>()?;
		let weekday = || match days.as_slice() {
			[day] => Some(*day),
			// the first of several, which no other calendar has
			_ => None,
		};
		let week = || {
			let index = index.as_deref().unwrap_or("first");
			Self::WEEKS
				.iter()
				.find(|(name, _)| name.eq_ignore_ascii_case(index))
				.map(|(_, week)| *week)
		};
		let month = || month.filter(|month| (1..=12).contains(month));
		let day = || day_of_month.filter(|day| (1..=31).contains(day));
		// 2. how often
		let frequency = match kind.as_str() {
			"daily" => Frequency::Daily,
			"weekly" => {
				// which day begins the week decides which are skipped
				let begins = first_day_of_week.as_deref().unwrap_or("sunday");
				if *interval > 1
					&& days.len() > 1
					&& Self::weekday(begins) != Some(Weekday::Monday)
				{
					return None;
				}
				Frequency::Weekly {
					days: (!days.is_empty()).then_some(days)?,
				}
			}
			"absoluteMonthly" => Frequency::MonthlyOnDay { day: day()? },
			"relativeMonthly" => Frequency::MonthlyOnWeekday {
				week: week()?,
				day: weekday()?,
			},
			"absoluteYearly" => Frequency::YearlyOnDay {
				month: month()?,
				day: day()?,
			},
			"relativeYearly" => Frequency::YearlyOnWeekday {
				month: month()?,
				week: week()?,
				day: weekday()?,
			},
			_ => return None,
		};
		// 3. until when
		let ends = match self.range.kind.as_str() {
			"noEnd" => RecurrenceEnd::Never,
			"endDate" => RecurrenceEnd::On(
				Date::parse(self.range.end_date.as_deref()?).ok()?,
			),
			"numbered" => RecurrenceEnd::After {
				occurrences: self.range.number_of_occurrences?,
			},
			_ => return None,
		};
		Some(Recurrence {
			frequency,
			interval: (*interval > 0).then_some(*interval)?,
			ends,
		})
	}

	/// `rule` for a series whose first event is at `first`.
	///
	/// # Errors
	/// Errors on a rule that names no day there is, or never occurs.
	pub fn write(rule: &Recurrence, first: &EventSpan) -> Result<Json> {
		// refuses what no calendar can keep
		rule.to_rrule(first)?;
		let week = |week: &WeekOfMonth| {
			Self::WEEKS
				.iter()
				.find(|(_, known)| known == week)
				.map(|(name, _)| *name)
		};
		let mut pattern = match &rule.frequency {
			Frequency::Daily => json!({"type": "daily"}),
			Frequency::Weekly { days } => json!({
				"type": "weekly",
				"daysOfWeek": days.iter().map(Self::name).collect::<Vec<_>>(),
				"firstDayOfWeek": "monday",
			}),
			Frequency::MonthlyOnDay { day } => {
				json!({"type": "absoluteMonthly", "dayOfMonth": day})
			}
			Frequency::MonthlyOnWeekday { week: of, day } => json!({
				"type": "relativeMonthly",
				"index": week(of),
				"daysOfWeek": [Self::name(day)],
			}),
			Frequency::YearlyOnDay { month, day } => json!({
				"type": "absoluteYearly", "month": month, "dayOfMonth": day,
			}),
			Frequency::YearlyOnWeekday {
				month,
				week: of,
				day,
			} => json!({
				"type": "relativeYearly",
				"month": month,
				"index": week(of),
				"daysOfWeek": [Self::name(day)],
			}),
		};
		pattern["interval"] = rule.interval.into();
		let mut range = match &rule.ends {
			RecurrenceEnd::Never => json!({"type": "noEnd"}),
			RecurrenceEnd::On(last) => {
				json!({"type": "endDate", "endDate": last.to_string()})
			}
			RecurrenceEnd::After { occurrences } => json!({
				"type": "numbered", "numberOfOccurrences": occurrences,
			}),
		};
		range["startDate"] = first.first_day()?.to_string().into();
		json!({"pattern": pattern, "range": range}).xok()
	}

	/// `recurrence` for its series begun at `first` instead, the day it begins
	/// on being "the same value as the `start` property of the recurring
	/// event". The days its pattern names stay.
	///
	/// Graph answers every property, `0` for one its kind does not go by, and
	/// errors on one written with no supported value, so only those its kinds
	/// go by are kept
	/// ([recurrencePattern](https://learn.microsoft.com/en-us/graph/api/resources/recurrencepattern)).
	pub fn moved(
		mut recurrence: Json,
		first: &EventSpan,
		zone: &str,
	) -> Result<Json> {
		recurrence["range"]["startDate"] =
			first.first_day()?.to_string().into();
		recurrence["range"]["recurrenceTimeZone"] = zone.into();
		let pattern: Option<&[&str]> =
			match recurrence["pattern"]["type"].as_str() {
				Some("daily") => Some(&[]),
				Some("weekly") => Some(&["daysOfWeek", "firstDayOfWeek"]),
				Some("absoluteMonthly") => Some(&["dayOfMonth"]),
				Some("relativeMonthly") => Some(&["daysOfWeek", "index"]),
				Some("absoluteYearly") => Some(&["dayOfMonth", "month"]),
				Some("relativeYearly") => {
					Some(&["daysOfWeek", "index", "month"])
				}
				_ => None,
			};
		if let Some(needed) = pattern {
			Self::keep(&mut recurrence["pattern"], &[
				&["type", "interval"],
				needed,
			]);
		}
		let range: Option<&[&str]> =
			match recurrence["range"]["type"].as_str() {
				Some("noEnd") => Some(&[]),
				Some("endDate") => Some(&["endDate"]),
				Some("numbered") => Some(&["numberOfOccurrences"]),
				_ => None,
			};
		if let Some(needed) = range {
			Self::keep(&mut recurrence["range"], &[
				&["type", "startDate", "recurrenceTimeZone"],
				needed,
			]);
		}
		recurrence.xok()
	}

	/// Drop each property of `part` that none of `names` has.
	fn keep(part: &mut Json, names: &[&[&str]]) {
		if let Some(fields) = part.as_object_mut() {
			fields.retain(|field, _| {
				names.iter().any(|names| names.contains(&field.as_str()))
			});
		}
	}

	fn name(day: &Weekday) -> &'static str {
		match day {
			Weekday::Monday => "monday",
			Weekday::Tuesday => "tuesday",
			Weekday::Wednesday => "wednesday",
			Weekday::Thursday => "thursday",
			Weekday::Friday => "friday",
			Weekday::Saturday => "saturday",
			Weekday::Sunday => "sunday",
		}
	}

	fn weekday(name: &str) -> Option<Weekday> {
		Weekday::ALL
			.into_iter()
			.find(|day| Self::name(day).eq_ignore_ascii_case(name))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// As the examples of
	/// <https://learn.microsoft.com/en-us/graph/outlook-schedule-recurring-events>
	/// have them.
	#[beet::test]
	fn reads_what_a_rule_can_hold() {
		let read = |pattern: Json| {
			OutlookRecurrence::read(&json!({
				"pattern": pattern,
				"range": {"type": "noEnd", "startDate": "2027-03-01"},
			}))
		};
		let frequency = |pattern: Json| match read(pattern) {
			Repeats::Rule(rule) => Some(rule.frequency),
			Repeats::Other(_) => None,
		};
		frequency(json!({
			"type": "relativeYearly", "interval": 1, "index": "last",
			"daysOfWeek": ["Wednesday"], "month": 11,
		}))
		.unwrap()
		.xpect_eq(Frequency::YearlyOnWeekday {
			month: 11,
			week: WeekOfMonth::Last,
			day: Weekday::Wednesday,
		});
		// a week begins on a Sunday unless said otherwise
		let weekly = |interval: u32| {
			json!({
				"type": "weekly", "interval": interval,
				"daysOfWeek": ["Monday", "Tuesday"],
			})
		};
		frequency(weekly(1)).is_some().xpect_true();
		frequency(weekly(2)).xpect_none();
		// the first Thursday or Friday, whichever is first
		let either = json!({
			"type": "relativeMonthly", "interval": 1, "index": "first",
			"daysOfWeek": ["Thursday", "Friday"],
		});
		let Repeats::Other(kept) = read(either) else {
			panic!("no rule holds it");
		};
		kept.as_str().xpect_contains("relativeMonthly");
	}

	/// As the response of
	/// <https://learn.microsoft.com/en-us/graph/api/user-post-events> answers
	/// a series, every property filled.
	#[beet::test]
	fn moves_with_only_what_its_kinds_go_by() {
		let day = Date::parse("2027-05-03").unwrap();
		let first = EventSpan::Days(DateRange::days(day, day).unwrap());
		let answered = json!({
			"pattern": {
				"type": "weekly", "interval": 1, "month": 0, "dayOfMonth": 0,
				"daysOfWeek": ["monday"], "firstDayOfWeek": "sunday",
				"index": "first",
			},
			"range": {
				"type": "noEnd", "startDate": "2027-03-01",
				"endDate": "0001-01-01", "numberOfOccurrences": 0,
				"recurrenceTimeZone": "UTC",
			},
		});
		OutlookRecurrence::moved(answered, &first, "UTC")
			.unwrap()
			.xpect_eq(json!({
				"pattern": {
					"type": "weekly", "interval": 1,
					"daysOfWeek": ["monday"], "firstDayOfWeek": "sunday",
				},
				"range": {
					"type": "noEnd", "startDate": "2027-05-03",
					"recurrenceTimeZone": "UTC",
				},
			}));
	}
}
