//! [`DueDay`], a day at Trello, which keeps only instants.
use beet::prelude::*;

/// The time of day standing for a whole day, so a day written reads back as
/// one.
///
/// In a zone it is the day's last minute, so the card is overdue once the day
/// is over. With none it is noon in UTC, which is the same day nearly
/// everywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DueDay {
	zone: TimeZoneId,
	time: &'static str,
}

impl DueDay {
	/// The day in `zone`, by its IANA name.
	pub fn new(zone: Option<&str>) -> Result<Self> {
		match zone {
			Some(zone) => Self {
				zone: TimeZoneId::parse(zone)?,
				time: "T23:59:00",
			},
			None => Self {
				zone: TimeZoneId::utc(),
				time: "T12:00:00",
			},
		}
		.xok()
	}

	/// The instant to keep for `due`.
	///
	/// # Errors
	/// Errors for a month or a year, which no card is due in.
	pub fn write(&self, due: &PrecisionDate) -> Result<Timestamp> {
		match due {
			PrecisionDate::YearMonthDayTime(time) => time.clone(),
			PrecisionDate::YearMonthDay(day) => {
				let local = format!("{day}{}", self.time);
				ZonedTime::from_local(&local, self.zone.clone())?.at
			}
			_ => bevybail!("a card is due on a day or at a time, not in {due}"),
		}
		.xok()
	}

	/// What `due` was written as.
	pub fn read(&self, due: Timestamp) -> Result<PrecisionDate> {
		let zoned = ZonedTime::new(due, self.zone.clone());
		let is_day = due.millis().rem_euclid(1_000) == 0
			&& zoned.format_local()?.ends_with(self.time);
		match is_day {
			true => PrecisionDate::YearMonthDay(zoned.date()?),
			false => PrecisionDate::YearMonthDayTime(due),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_day_back() {
		for (zone, instant) in [
			(None, "2030-07-01T12:00:00Z"),
			(Some("Australia/Sydney"), "2030-07-01T13:59:00Z"),
			(Some("America/New_York"), "2030-07-02T03:59:00Z"),
		] {
			let days = DueDay::new(zone).unwrap();
			let day = PrecisionDate::parse("2030-07-01").unwrap();
			let written = days.write(&day).unwrap();
			written.format_iso8601_secs().xpect_eq(instant);
			days.read(written).unwrap().xpect_eq(day);
			let time = PrecisionDate::parse("2030-07-01T09:00:00Z").unwrap();
			days.read(days.write(&time).unwrap())
				.unwrap()
				.xpect_eq(time);
		}
	}

	#[beet::test]
	fn refuses_a_month() {
		DueDay::new(None)
			.unwrap()
			.write(&PrecisionDate::parse("2030-07").unwrap())
			.unwrap_err()
			.to_string()
			.xpect_contains("on a day or at a time");
	}
}
