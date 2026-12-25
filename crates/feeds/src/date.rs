//! [`FeedDate`], the instants feeds write.
use beet::prelude::*;

/// Reads the dates of a feed, `None` for one that is no date.
pub(crate) struct FeedDate;

impl FeedDate {
	/// The zones by name of RFC 822, and the hours each is from UTC
	/// ([RFC 822, 5.1](https://www.rfc-editor.org/rfc/rfc822.txt)). Its
	/// letters but `Z` were specified wrongly, and are UTC by
	/// [RFC 2822, 4.3](https://www.rfc-editor.org/rfc/rfc2822.txt).
	const ZONES: [(&'static str, i64); 11] = [
		("UT", 0),
		("UTC", 0),
		("GMT", 0),
		("EST", -5),
		("EDT", -4),
		("CST", -6),
		("CDT", -5),
		("MST", -7),
		("MDT", -6),
		("PST", -8),
		("PDT", -7),
	];

	/// An RSS date, which is RFC 822's with a year of two digits or four, or
	/// the RFC 3339 one that some publishers write in its place.
	pub fn rss(text: &str) -> Option<Timestamp> {
		Self::rfc822(text).or_else(|| Self::rfc3339(text))
	}

	/// A date of Atom or JSON Feed, `date-time` of
	/// [RFC 3339, 5.6](https://www.rfc-editor.org/rfc/rfc3339.txt).
	pub fn rfc3339(text: &str) -> Option<Timestamp> {
		let text = text.trim().to_ascii_uppercase();
		Self::is_rfc3339(&text)
			.then(|| Timestamp::parse_rfc3339(&text))
			.flatten()
	}

	/// Whether `text` has the shape, asked first since a number of any length
	/// overflows the arithmetic of whoever reads it.
	fn is_rfc3339(text: &str) -> bool {
		let shape = |text: &[u8], shape: &str| {
			text.len() == shape.len()
				&& text.iter().zip(shape.bytes()).all(|(byte, expected)| {
					match expected {
						b'0' => byte.is_ascii_digit(),
						_ => *byte == expected,
					}
				})
		};
		let Some((start, rest)) = text.as_bytes().split_at_checked(19) else {
			return false;
		};
		let rest = match rest.split_first() {
			Some((b'.', fraction)) => {
				let digits = fraction
					.iter()
					.take_while(|byte| byte.is_ascii_digit())
					.count();
				match digits {
					0 => return false,
					_ => &fraction[digits..],
				}
			}
			_ => rest,
		};
		let is_offset = rest == b"Z"
			|| rest.split_first().is_some_and(|(sign, offset)| {
				matches!(sign, b'+' | b'-')
					&& shape(offset, "00:00")
					&& offset[..2].le(b"23".as_slice())
					&& offset[3..].le(b"59".as_slice())
			});
		shape(start, "0000-00-00T00:00:00") && is_offset
	}

	fn rfc822(text: &str) -> Option<Timestamp> {
		// 1. the day, a weekday before it saying nothing more
		let text = text.split_once(',').map_or(text, |(_, date)| date);
		let mut parts = text.split_whitespace();
		let day = parts.next()?.parse::<u32>().ok()?;
		let month = parts.next()?;
		let month = (1..=12).find(|number| {
			Date::month_name(*number).is_some_and(|name| {
				month
					.get(..3)
					.is_some_and(|month| name[..3].eq_ignore_ascii_case(month))
			})
		})?;
		let written = parts.next()?;
		let year = written.parse::<i64>().ok()?;
		let year = match written.len() {
			// RFC 2822, 4.3
			2 if year < 50 => year + 2_000,
			2 | 3 => year + 1_900,
			4 => year,
			_ => return None,
		};
		let date = Date::from_civil(year, month, day).ok()?;

		// 2. the time, its seconds often left out
		let mut time = parts
			.next()?
			.split(':')
			.map(|part| part.parse::<i64>().ok().filter(|part| *part >= 0));
		let (hour, minute) = (time.next()??, time.next()??);
		let second = match time.next() {
			Some(second) => second?,
			None => 0,
		};
		if hour > 23 || minute > 59 || second > 60 {
			return None;
		}

		// 3. taken back to UTC
		let offset = Self::offset(parts.next().unwrap_or("UT"))?;
		let day = Timestamp::parse_rfc3339(&format!("{date}T00:00:00Z"))?;
		Timestamp::from_millis(
			day.millis()
				+ (hour * 3_600 + (minute - offset) * 60 + second) * 1_000,
		)
		.xsome()
	}

	/// The minutes `zone` is ahead of UTC.
	fn offset(zone: &str) -> Option<i64> {
		let sign = match zone.as_bytes().first()? {
			b'+' => 1,
			b'-' => -1,
			_ => {
				let named = Self::ZONES
					.iter()
					.find(|(name, _)| name.eq_ignore_ascii_case(zone))
					.map(|(_, hours)| hours * 60);
				// one of letters nobody knows is `-0000` (RFC 2822, 4.3)
				let is_alphabetic = !zone.is_empty()
					&& zone.bytes().all(|byte| byte.is_ascii_alphabetic());
				return named.or(is_alphabetic.then_some(0));
			}
		};
		// a `:` within it is RFC 3339's, and written all the same
		let digits = zone[1..].replace(':', "");
		if digits.len() != 4 {
			return None;
		}
		let digits = digits.parse::<u16>().ok()?;
		(sign * i64::from(digits / 100 * 60 + digits % 100)).xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The dates of the specifications' own examples, and what is seen beside
	/// them.
	#[beet::test]
	fn reads_rss_dates() {
		for (text, instant) in [
			("Sat, 07 Sep 2002 00:00:01 GMT", "2002-09-07T00:00:01Z"),
			("Thu, 4 Oct 2007 23:59:45 EDT", "2007-10-05T03:59:45Z"),
			("19 May 2002 15:21:36 GMT", "2002-05-19T15:21:36Z"),
			("Fri, 21 Nov 1997 09:55:06 -0600", "1997-11-21T15:55:06Z"),
			("Mon, 01 Jan 07 05:00 +1030", "2006-12-31T18:30:00Z"),
			(
				"Tue, 02 January 1996 00:00:00 +00:00",
				"1996-01-02T00:00:00Z",
			),
			("Wed, 03 Jan 96 00:00:00 Z", "1996-01-03T00:00:00Z"),
			("2026-03-01T09:00:00+11:00", "2026-02-28T22:00:00Z"),
		] {
			FeedDate::rss(text)
				.map(|date| date.format_iso8601_secs())
				.xpect_eq(Some(instant.to_string()));
		}
	}

	/// RFC 3339's `T` and `Z` may be small (5.6), and a number out of all
	/// reason is no date rather than a panic.
	#[beet::test]
	fn reads_rfc3339_dates() {
		FeedDate::rfc3339("2026-03-01t09:00:00.5z")
			.map(|date| date.format_iso8601())
			.xpect_eq(Some("2026-03-01T09:00:00.500Z".to_string()));
		for text in [
			"2026-03-01T00:00:00+999999999999999999:00",
			"2026-03-01T-999999999999999999:00:00Z",
			"2026-03-01T00:-999999999999999999:00Z",
			"2026-03-01T00:00:00+25:00",
			"2026-03-01T00:00:00",
			"2026-03-01é00:00:00Z",
		] {
			FeedDate::rfc3339(text).xpect_none();
		}
	}

	#[beet::test]
	fn reads_an_unknown_zone_as_utc() {
		FeedDate::rss("Mon, 12 Jan 2026 10:00:00 AEST")
			.map(|date| date.format_iso8601())
			.xpect_eq(Some("2026-01-12T10:00:00.000Z".to_string()));
	}

	#[beet::test]
	fn refuses_what_is_no_date() {
		for text in [
			"",
			"yesterday",
			"Mon, 32 Jan 2026 00:00:00 GMT",
			"Mon, 12 Jan 2026 25:00:00 GMT",
			"Mon, 12 Jan 2026 10:00:00 10",
			"Mon, 12 Jan 2026 10:00:00 +é1",
			"Mon, 12 éé 2026 10:00:00 GMT",
			"Mon, 12 Jan 2026",
		] {
			FeedDate::rss(text).xpect_none();
		}
	}
}
