//! [`LettingPages`], everything a letting site's own pages decide.
use crate::prelude::*;
use beet::prelude::*;

/// Everything a letting site's own pages decide, kept whole in one file of its
/// adapter: a site that changes is read again there and nowhere else.
#[derive(Clone)]
pub struct LettingPages {
	/// Where the site is, ie `https://www.airbnb.com`, unless its tag says.
	pub home: &'static str,
	/// What stops the work, and what for.
	pub gates: Vec<(SiteName, &'static str)>,
	/// What it shows for a thread or a booking there is none of.
	pub absent: SiteName,
	pub inbox: InboxPage,
	pub thread: ThreadPage,
	pub reservations: ReservationsPage,
	pub reservation: ReservationPage,
}

/// Every thread, the one last written in first.
#[derive(Clone)]
pub struct InboxPage {
	pub path: SitePath,
	/// Its rows, whose fields are:
	///
	/// - `link`: to the thread, by its [`ThreadPage::path`]
	/// - `guest`: whose it is
	/// - `preview`: the last thing said
	/// - `time`, optional: when, of a form that does not change as time passes
	pub threads: SiteRows,
	/// What it shows where there is no thread.
	pub none: SiteName,
	pub more: SiteMore,
}

/// One thread.
#[derive(Clone)]
pub struct ThreadPage {
	/// Its address, `{id}` standing for the thread's.
	pub path: SitePath,
	/// What was said in it, the newest last, whose fields are:
	///
	/// - `id`, optional: the site's own for it, without which two alike said at
	///   one time are taken for one
	/// - `notice`, optional: a flag, on what nobody said, ie a booking confirmed
	/// - `sent`, optional: a flag, on what the host's side said
	/// - `received`, optional: a flag, on what a guest did. One that is neither
	///   or both is not read, so no name mistaken takes one side for the other
	/// - `unsent`, optional: a flag, on what is not yet sent or never was
	/// - `author`, optional: their name, which only a notice may lack
	/// - `author_id`, optional: the site's own for them
	/// - `text`, optional
	/// - `time`, the only one every row is to have: read by
	///   [`time`](Self::time)
	/// - `file`, optional: the address of each picture
	pub messages: SiteRows,
	/// How it is made to show the messages before those.
	pub more: SiteMore,
	pub time: fn(&str) -> Option<Timestamp>,
	/// Where a message is typed.
	pub composer: SiteName,
	/// What sends it.
	pub send: SiteName,
	/// What it shows where it will not send a message, ie one holding an email
	/// address.
	pub refusal: SiteName,
	/// The longest message.
	pub limit: TextLimit,
	/// The hosts its pictures are at beside its own.
	pub file_hosts: &'static [&'static str],
}

/// Every booking, whenever it is.
#[derive(Clone)]
pub struct ReservationsPage {
	pub path: SitePath,
	/// Its rows, whose fields are those of a [`ReservationPage`] and `link`, to
	/// the booking by its [`ReservationPage::path`].
	pub bookings: SiteRows,
	/// What it shows where there is no booking.
	pub none: SiteName,
	pub more: SiteMore,
}

/// One booking.
#[derive(Clone)]
pub struct ReservationPage {
	/// Its address, `{id}` standing for the booking's.
	pub path: SitePath,
	/// The one row of it, whose fields are:
	///
	/// - `status`: a word of [`statuses`](Self::statuses)
	/// - `guest`: whose it is
	/// - `party`: how many come, read by [`party`](Self::party)
	/// - `arrives`, `leaves`: read by [`day`](Self::day)
	/// - `unit`: the site's own id for what is let, or its name
	/// - `phone`, `email`, optional: the guest's
	/// - `total`, optional: what the guest pays, read by [`total`](Self::total)
	/// - `until`, optional: when a request lapses, read by
	///   [`time`](ThreadPage::time)
	/// - `thread`, optional: a link to its thread
	pub booking: SiteRows,
	/// The site's words for where a booking stands, whatever their case.
	pub statuses: &'static [(&'static str, LettingStatus)],
	pub day: fn(&str) -> Option<Date>,
	pub party: fn(&str) -> Option<LettingParty>,
	pub total: fn(&str) -> Option<Money>,
	/// What is pressed in turn to accept a request.
	pub accept: Vec<SiteName>,
	/// What is pressed in turn to decline one.
	pub decline: Vec<SiteName>,
}

/// Where a booking stands, as a letting site has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LettingStatus {
	Requested,
	Confirmed,
	Started,
	Finished,
	Declined,
	Canceled,
}

/// Who comes. An infant is a child, whatever the site counts it as.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LettingParty {
	pub adults: u32,
	pub children: u32,
}

/// The path of a page, `{id}` standing for whatever tells one from another, in a
/// segment or a param, ie `/hosting/threads/{id}` or `/booking.html?res_id={id}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePath(SmolStr);

impl SitePath {
	const ID: &'static str = "{id}";

	pub fn new(path: impl Into<SmolStr>) -> Self { Self(path.into()) }

	/// The address of the page `id` beneath `home`.
	pub fn url(&self, home: &Url, id: &str) -> Url {
		let path = self.0.replace(
			Self::ID,
			&percent_ext::encode(id, percent_ext::UNRESERVED),
		);
		let home = home.to_string();
		Url::coerce(format!("{}{path}", home.trim_end_matches('/')))
	}

	/// The id in a link to such a page, `None` for one to any other.
	pub fn id_in(&self, link: &str) -> Option<SmolStr> {
		let (path, link) = (Url::coerce(self.0.as_str()), Url::coerce(link));
		// 1. in a param
		if let Some((name, _)) = self
			.0
			.split_once('?')
			.and_then(|(_, params)| {
				params.split('&').find(|param| param.ends_with(Self::ID))
			})
			.and_then(|param| param.split_once('='))
		{
			return link
				.get_param(name)
				.filter(|_| link.path() == path.path())
				.filter(|id| !id.is_empty())
				.map(SmolStr::new);
		}
		// 2. in a segment, whatever follows it
		let mut id = None;
		for (index, segment) in path.path().iter().enumerate() {
			let held = link.path().get(index)?;
			match segment.as_str() == Self::ID {
				true => id = Some(held.clone()),
				false if segment == held => {}
				false => return None,
			}
		}
		id
	}
}

/// How letting sites write things in English, for the fields of
/// [`LettingPages`] that read them.
pub struct LettingText;

impl LettingText {
	/// A time of ISO 8601, as an attribute holds it.
	pub fn time(text: &str) -> Option<Timestamp> {
		Timestamp::parse_iso8601(text)
	}

	/// A day as `2026-12-24`, `24 Dec 2026` or `Dec 24, 2026`, a month whole or
	/// its first three letters. One without its year is none, since a guess
	/// would be a year out.
	pub fn day(text: &str) -> Option<Date> {
		if let Ok(day) = Date::parse(text) {
			return day.xsome();
		}
		let words = text
			.split([' ', ',', '\u{a0}'])
			.filter(|word| !word.is_empty())
			.collect::<Vec<_>>();
		// a weekday may lead
		let words = words.get(words.len().checked_sub(3)?..)?;
		let (day, month) = match words[0].parse::<u32>() {
			Ok(day) => (day, words[1]),
			Err(_) => (words[1].parse().ok()?, words[0]),
		};
		let month = month.trim_end_matches('.').to_lowercase();
		let month = (1..=12).find(|number| {
			Date::month_name(*number).is_some_and(|name| {
				let name = name.to_lowercase();
				name == month || name[..3] == month
			})
		})?;
		let year = words[2].parse().ok().filter(|year| *year > 999)?;
		Date::from_civil(year, month, day).ok()
	}

	/// How many come, ie `2 adults, 1 child, 1 infant`, pets left out. `3
	/// guests` are adults, there being nothing that says otherwise.
	pub fn party(text: &str) -> Option<LettingParty> {
		let words = text
			.split(|char: char| !char.is_alphanumeric())
			.filter(|word| !word.is_empty())
			.collect::<Vec<_>>();
		let mut party = LettingParty::default();
		for pair in words.windows(2) {
			let Ok(count) = pair[0].parse::<u32>() else {
				continue;
			};
			match pair[1].to_lowercase().as_str() {
				"adult" | "adults" | "guest" | "guests" => {
					party.adults += count
				}
				"child" | "children" | "infant" | "infants" => {
					party.children += count
				}
				_ => {}
			}
		}
		(party != default()).then_some(party)
	}

	/// An amount beside its currency's own three letters, ie
	/// `Total (AUD) $1,234.50`. A `$` alone is of several currencies, so it is
	/// none.
	pub fn total(text: &str) -> Option<Money> {
		let currency = text
			.split(|char: char| !char.is_ascii_alphabetic())
			.filter(|word| word.len() == 3)
			.find(|word| word.chars().all(|char| char.is_ascii_uppercase()))
			.and_then(|word| Currency::parse(word).ok())?;
		let mut amounts = text
			.split(|char: char| {
				!char.is_ascii_digit() && char != ',' && char != '.'
			})
			.filter(|word| word.contains(|char: char| char.is_ascii_digit()));
		let amount = amounts.next()?.trim_matches(['.', ',']).replace(',', "");
		match amounts.next() {
			// of two numbers, either may be the nights
			Some(_) => None,
			None => Money::parse_decimal(&amount, currency).ok(),
		}
	}
}

impl ReservationPage {
	/// Where a booking stands by the site's `word`, one it is not known to use
	/// kept.
	pub(super) fn status(
		&self,
		word: &str,
		until: Option<Timestamp>,
	) -> BookingStatus {
		self.statuses
			.iter()
			.find(|(known, _)| known.eq_ignore_ascii_case(word))
			.map(|(_, status)| match status {
				LettingStatus::Requested => BookingStatus::Requested { until },
				LettingStatus::Confirmed => BookingStatus::Confirmed,
				LettingStatus::Started => BookingStatus::Started,
				LettingStatus::Finished => BookingStatus::Finished,
				LettingStatus::Declined => BookingStatus::Declined,
				LettingStatus::Canceled => BookingStatus::Canceled,
			})
			.unwrap_or_else(|| BookingStatus::Unknown(word.into()))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn a_path_names_its_page() {
		let home = Url::coerce("https://lets.example/");
		let path = SitePath::new("/hosting/threads/{id}");
		path.url(&home, "a b/1")
			.to_string()
			.xpect_eq("https://lets.example/hosting/threads/a%20b%2F1");
		for (link, id) in [
			("/hosting/threads/12", Some("12")),
			(
				"https://lets.example/hosting/threads/12?from=mail",
				Some("12"),
			),
			("/hosting/threads/12/details", Some("12")),
			("/hosting/threads", None),
			("/hosting/listings/12", None),
		] {
			path.id_in(link).as_deref().xpect_eq(id);
		}
		let path = SitePath::new("/manage/booking.html?house=7&booking={id}");
		path.url(&home, "12").to_string().xpect_eq(
			"https://lets.example/manage/booking.html?house=7&booking=12",
		);
		path.id_in("/manage/booking.html?lang=en&booking=12")
			.as_deref()
			.xpect_eq(Some("12"));
		path.id_in("/manage/other.html?booking=12").xpect_none();
		path.id_in("/manage/booking.html").xpect_none();
	}

	#[beet::test]
	fn reads_a_day() {
		let day = Date::parse("2026-12-04").unwrap();
		for text in [
			"2026-12-04",
			"4 Dec 2026",
			"Dec 4, 2026",
			"December 4, 2026",
			"Fri, 4 December 2026",
		] {
			LettingText::day(text).xpect_eq(Some(day));
		}
		// nothing says which year, nor which of the two is the month
		for text in ["4 Dec", "Dec 4", "04/12/2026", "4 Dec 26", "", "soon"] {
			LettingText::day(text).xpect_none();
		}
	}

	#[beet::test]
	fn counts_who_comes() {
		let party = |adults, children| LettingParty { adults, children };
		for (text, expected) in [
			("2 adults", Some(party(2, 0))),
			("2 adults, 1 child, 1 infant, 1 pet", Some(party(2, 2))),
			("3 guests", Some(party(3, 0))),
			("Mira and others", None),
		] {
			LettingText::party(text).xpect_eq(expected);
		}
	}

	#[beet::test]
	fn reads_an_amount_of_a_known_currency() {
		LettingText::total("Total (AUD) $1,234.50")
			.unwrap()
			.to_string()
			.xpect_eq("1234.50 AUD");
		LettingText::total("Total $1,234.50").xpect_none();
		LettingText::total("2 nights (AUD) $640").xpect_none();
	}
}
