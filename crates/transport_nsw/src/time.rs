//! [`TransportTime`], a time as a timetable of Sydney's shows it.
use beet::prelude::*;

/// An instant, written as Sydney's clocks read it, ie
/// `2026-12-24T17:56:30+11:00`.
#[derive(
	Debug,
	Clone,
	Copy,
	PartialEq,
	Eq,
	PartialOrd,
	Ord,
	Hash,
	Reflect,
	Serialize,
	Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct TransportTime(pub Timestamp);

impl TransportTime {
	/// The clocks a timetable goes by, and those a request's day and time are
	/// assumed to be read on.
	const ZONE: &'static str = "Australia/Sydney";

	fn zone() -> TimeZoneId {
		TimeZoneId::parse(Self::ZONE).expect("the zones are compiled in")
	}

	/// An instant with its offset, or what Sydney's clocks read, ie
	/// `2026-12-24T17:56`.
	///
	/// # Errors
	/// Errors on any other shape.
	pub fn parse(text: &str) -> Result<Self> {
		if let Some(instant) = Timestamp::parse_rfc3339(text) {
			return Self(instant).xok();
		}
		match ZonedTime::from_local(text, Self::zone()) {
			Ok(time) => Self(time.at).xok(),
			Err(_) => bevybail!(
				"`{text}` is no time, ie `2026-12-24T17:56` as Sydney's clocks \
				 read it or `2026-12-24T06:56:00Z`"
			),
		}
	}

	pub fn now() -> Self { Self(Timestamp::now()) }

	/// The day it is in Sydney.
	pub fn day(&self) -> Result<Date> { self.zoned().date() }

	fn zoned(&self) -> ZonedTime { ZonedTime::new(self.0, Self::zone()) }

	/// The day and the minute as a request has them, `YYYYMMDD` and `HHMM`.
	pub(crate) fn to_params(self) -> Result<(String, String)> {
		let local = self.zoned().format_local()?;
		let digits = |text: &str| {
			text.chars()
				.filter(char::is_ascii_digit)
				.collect::<String>()
		};
		match local.split_once('T') {
			Some((day, time)) => (digits(day), digits(time)[..4].into()).xok(),
			None => bevybail!("`{local}` has no time"),
		}
	}
}

impl core::fmt::Display for TransportTime {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self.zoned().format_rfc3339() {
			Ok(text) => f.write_str(&text),
			Err(_) => f.write_str(&self.0.format_iso8601_secs()),
		}
	}
}

impl From<TransportTime> for String {
	fn from(time: TransportTime) -> Self { time.to_string() }
}

impl TryFrom<String> for TransportTime {
	type Error = String;
	fn try_from(text: String) -> Result<Self, Self::Error> {
		Self::parse(&text).map_err(|err| err.to_string())
	}
}

/// When something is to happen, and when it is now thought it will.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub struct TransportMoment {
	/// By the timetable.
	pub planned: TransportTime,
	/// In real time, `None` where a service tells none, which is not to say
	/// that it is on time.
	pub estimated: Option<TransportTime>,
}

impl TransportMoment {
	/// The best that is known, the estimate where there is one.
	pub fn expected(&self) -> TransportTime {
		self.estimated.unwrap_or(self.planned)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_sydneys_clocks() {
		// daylight saving, and not
		for (local, utc, written) in [
			(
				"2026-12-24T17:56",
				"2026-12-24T06:56:00Z",
				"2026-12-24T17:56:00+11:00",
			),
			(
				"2026-07-24T17:56",
				"2026-07-24T07:56:00Z",
				"2026-07-24T17:56:00+10:00",
			),
		] {
			let time = TransportTime::parse(local).unwrap();
			time.xpect_eq(TransportTime::parse(utc).unwrap());
			time.to_string().as_str().xpect_eq(written);
			TransportTime::parse(written).unwrap().xpect_eq(time);
		}
		let (day, minute) = TransportTime::parse("2026-12-24T13:05:00Z")
			.unwrap()
			.to_params()
			.unwrap();
		day.as_str().xpect_eq("20261225");
		minute.as_str().xpect_eq("0005");
		TransportTime::parse("tomorrow").xpect_err();
	}
}
