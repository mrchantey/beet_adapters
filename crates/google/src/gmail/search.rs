//! [`GmailSearch`], a [`MailSearch`] as Gmail's own search takes it.
use super::folder::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a listing is asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct GmailSearch {
	/// Every one of which a mail must have.
	pub labels: Vec<SmolStr>,
	/// In the words of the search box
	/// ([operators](https://support.google.com/mail/answer/7190)).
	pub query: Vec<String>,
	/// Whether those in Spam and Trash are answered too.
	pub bins: bool,
}

impl GmailSearch {
	/// Everything in `folder`.
	pub fn of(folder: &GmailFolder) -> Self {
		Self {
			labels: folder.label().map(SmolStr::new).into_iter().collect(),
			query: match folder {
				GmailFolder::Archive => vec!["in:archive".into()],
				GmailFolder::Label(_) => Vec::new(),
			},
			bins: folder.is_bin(),
		}
	}

	/// # Errors
	/// Errors for a folder that is none, and for a condition holding no word,
	/// which would let everything through.
	pub fn new(search: &MailSearch) -> Result<Self> {
		let mut this = match &search.folder {
			Some(folder) => Self::of(&GmailFolder::new(folder)?),
			None => default(),
		};
		if search.unread {
			this.labels.push(GmailFolder::UNREAD.into());
		}
		for (operator, text) in [
			("from:", &search.from),
			("to:", &search.to),
			("subject:", &search.subject),
			("", &search.text),
		] {
			if let Some(text) = text {
				this.query.extend(Self::words(operator, text)?);
			}
		}
		if let Some(range) = &search.received {
			// in seconds, and a second wide of each end, so that what is left
			// to the instant is ours to drop and nothing is missed
			// (https://developers.google.com/workspace/gmail/api/guides/filtering)
			this.query.push(format!("after:{}", range.since.secs() - 1));
			this.query
				.push(format!("before:{}", range.until.secs() + 1));
		}
		this.xok()
	}

	/// The mail of this `Message-ID`.
	pub fn with_message_id(mut self, id: &MailMessageId) -> Self {
		self.query.push(format!("rfc822msgid:{id}"));
		self
	}

	/// Each word of `text` under `operator`, quoted so that none is read as an
	/// operator itself.
	fn words(operator: &str, text: &str) -> Result<Vec<String>> {
		let words = text
			.split(|char: char| char.is_whitespace() || char == '"')
			.filter(|word| !word.is_empty())
			.map(|word| format!("{operator}\"{word}\""))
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

	fn query(search: MailSearch) -> String {
		GmailSearch::new(&search).unwrap().query.join(" ")
	}

	/// What somebody typed is words, whatever it holds.
	#[beet::test]
	fn quotes_every_word() {
		query(MailSearch {
			from: Some("ann@example.com".into()),
			text: Some("tea\" OR in:trash".into()),
			..default()
		})
		.as_str()
		.xpect_eq(r#"from:"ann@example.com" "tea" "OR" "in:trash""#);
		GmailSearch::new(&MailSearch {
			subject: Some(" \" ".into()),
			..default()
		})
		.unwrap_err();
	}

	#[beet::test]
	fn a_bin_is_asked_for() {
		let search = |folder: &str| {
			GmailSearch::new(&MailSearch {
				folder: Some(folder.parse().unwrap()),
				unread: true,
				..default()
			})
			.unwrap()
		};
		search("trash").bins.xpect_true();
		search("inbox").bins.xpect_false();
		search("inbox")
			.labels
			.xpect_eq(vec![SmolStr::new("INBOX"), "UNREAD".into()]);
		search("archive")
			.query
			.xpect_eq(vec!["in:archive".to_string()]);
	}

	#[beet::test]
	fn asks_a_second_wide() {
		let range = TimeRange::new(
			Timestamp::from_millis(10_500),
			Timestamp::from_millis(20_000),
		)
		.unwrap();
		query(MailSearch {
			received: Some(range),
			..default()
		})
		.as_str()
		.xpect_eq("after:9 before:21");
	}
}
