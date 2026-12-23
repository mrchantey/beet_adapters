//! [`OutlookSearch`], a [`MailSearch`] as Graph takes it.
use super::folder::*;
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a listing is asked for, by `$search` where it holds words and else by
/// `$filter`, Graph taking no request with both.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct OutlookSearch {
	/// `None` for the whole mailbox.
	folder: Option<OutlookFolder>,
	/// Conditions of the Keyword Query Language
	/// ([`$search`](https://learn.microsoft.com/en-us/graph/search-query-parameter#using-search-on-message-collections)).
	words: Vec<String>,
	unread: bool,
	received: Option<TimeRange>,
}

impl OutlookSearch {
	/// Mail on each page.
	const PAGE: usize = 25;
	/// The property a list is ordered by, the newest first.
	const RECEIVED: &'static str = "receivedDateTime";

	/// # Errors
	/// Errors for a folder that is none, and for a condition holding no word,
	/// which would let everything through.
	pub fn new(search: &MailSearch) -> Result<Self> {
		let mut words = Vec::new();
		for (property, text) in [
			("from:", &search.from),
			("to:", &search.to),
			("subject:", &search.subject),
			("", &search.text),
		] {
			if let Some(text) = text {
				words.extend(Self::words(property, text)?);
			}
		}
		Self {
			folder: search
				.folder
				.as_ref()
				.map(OutlookFolder::new)
				.transpose()?,
			words,
			unread: search.unread,
			received: search.received,
		}
		.xok()
	}

	/// The first page.
	pub fn request(&self) -> Request {
		let path = match &self.folder {
			Some(folder) => folder.path(["messages"]),
			None => GraphApi::me(["messages"]),
		};
		let request = Request::get(path)
			.with_param(
				"$select",
				&format!(
					"{},{}",
					OutlookMessage::STATE,
					OutlookMessage::HEADERS
				),
			)
			.with_param("$top", &Self::PAGE.to_string());
		if !self.words.is_empty() {
			// the whole in quotes, and so those within escaped
			let words = self.words.join(" AND ").replace('"', "\\\"");
			return request.with_param("$search", &format!("\"{words}\""));
		}
		let request =
			request.with_param("$orderby", &format!("{} desc", Self::RECEIVED));
		match self.filter() {
			Some(filter) => request.with_param("$filter", &filter),
			None => request,
		}
	}

	/// The conditions `$filter` can hold. The property ordered by comes first
	/// wherever there is any, else Graph refuses it as an `InefficientFilter`
	/// ([List messages](https://learn.microsoft.com/en-us/graph/api/user-list-messages#using-filter-and-orderby-in-the-same-query)).
	fn filter(&self) -> Option<String> {
		let received = match &self.received {
			// in whole seconds and never too narrow, what is left to the
			// instant being dropped by `holds`
			Some(range) => {
				let until = Timestamp::from_millis(range.until.millis() + 999);
				format!(
					"{received} ge {} and {received} lt {}",
					range.since.format_iso8601_secs(),
					until.format_iso8601_secs(),
					received = Self::RECEIVED,
				)
			}
			None if self.unread => {
				format!("{} ge 1900-01-01T00:00:00Z", Self::RECEIVED)
			}
			None => return None,
		};
		match self.unread {
			true => format!("{received} and isRead eq false"),
			false => received,
		}
		.xsome()
	}

	/// Whether a mail Graph answered is of those asked for, `$search` knowing
	/// neither unread nor the instant one arrived.
	pub fn holds(&self, mail: &MailState) -> bool {
		!(self.unread && mail.read)
			&& self
				.received
				.is_none_or(|range| range.contains(mail.received))
	}

	/// Each word of `text` under `property`, quoted so that none is read as an
	/// operator itself.
	fn words(property: &str, text: &str) -> Result<Vec<String>> {
		let words = text
			.split(|char: char| {
				char.is_whitespace() || matches!(char, '"' | '\\')
			})
			.filter(|word| !word.is_empty())
			.map(|word| format!("{property}\"{word}\""))
			.collect::<Vec<_>>();
		if words.is_empty() {
			bevybail!("a search for `{text}` holds no word to look for");
		}
		words.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn param(search: MailSearch, name: &str) -> Option<String> {
		OutlookSearch::new(&search)
			.unwrap()
			.request()
			.get_param(name)
			.map(ToString::to_string)
	}

	/// What somebody typed is words, whatever it holds.
	#[beet::test]
	fn quotes_every_word() {
		let search = MailSearch {
			from: Some("ann@example.com".into()),
			text: Some("tea\\\" OR kind:im".into()),
			unread: true,
			..default()
		};
		param(search.clone(), "$search").unwrap().as_str().xpect_eq(
			r#""from:\"ann@example.com\" AND \"tea\" AND \"OR\" AND \"kind:im\"""#,
		);
		// neither goes with a search
		param(search.clone(), "$filter").xpect_none();
		param(search, "$orderby").xpect_none();
		OutlookSearch::new(&MailSearch {
			subject: Some(" \" ".into()),
			..default()
		})
		.unwrap_err();
	}

	/// What is ordered by is filtered by, and first.
	#[beet::test]
	fn filters_as_it_orders() {
		param(default(), "$filter").xpect_none();
		param(
			MailSearch {
				unread: true,
				..default()
			},
			"$filter",
		)
		.unwrap()
		.as_str()
		.xpect_eq(
			"receivedDateTime ge 1900-01-01T00:00:00Z and isRead eq false",
		);
		let range = TimeRange::new(
			Timestamp::from_millis(10_500),
			Timestamp::from_millis(20_001),
		)
		.unwrap();
		let search = MailSearch {
			received: Some(range),
			..default()
		};
		param(search, "$filter").unwrap().as_str().xpect_eq(
			"receivedDateTime ge 1970-01-01T00:00:10Z and receivedDateTime lt \
			 1970-01-01T00:00:21Z",
		);
	}
}
