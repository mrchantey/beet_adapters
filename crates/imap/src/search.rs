//! A [`MailSearch`] as IMAP asks it.
use crate::command::*;
use crate::reply::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The `UID SEARCH` that finds at least what `search` does, to the day where
/// it says to the instant
/// ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.4)).
///
/// A mail marked `\Deleted` is gone, whether or not it has been cleared away.
pub(crate) fn search_command(search: &MailSearch) -> ImapCommand {
	const DAY: Duration = Duration::from_secs(24 * 60 * 60);
	let words = [
		("FROM", &search.from),
		("TO", &search.to),
		("SUBJECT", &search.subject),
		("TEXT", &search.text),
	];
	let mut command = ImapCommand::new("UID SEARCH");
	if words
		.iter()
		.any(|(_, word)| word.as_ref().is_some_and(|word| !word.is_ascii()))
	{
		command = command.word("CHARSET UTF-8");
	}
	command = command.word("UNDELETED");
	if search.unread {
		command = command.word("UNSEEN");
	}
	if let Some(received) = &search.received {
		// a server takes a mail's day in whatever zone it was written in
		command = command
			.word("SINCE")
			.word(day(received.since - DAY))
			.word("BEFORE")
			.word(day(received.until + DAY + DAY));
	}
	for (key, word) in words {
		if let Some(word) = word {
			command = command.word(key).string(word.as_bytes());
		}
	}
	command
}

/// The `UID SEARCH` for the mail of this `Message-ID`.
pub(crate) fn message_command(message_id: &MailMessageId) -> ImapCommand {
	ImapCommand::new("UID SEARCH UNDELETED HEADER MESSAGE-ID")
		.string(format!("<{message_id}>"))
}

/// The `UID SEARCH` for every mail that names `first`, the one that began its
/// thread, and for that one.
pub(crate) fn thread_command(first: &str) -> ImapCommand {
	let first = format!("<{first}>");
	ImapCommand::new("UID SEARCH UNDELETED OR HEADER MESSAGE-ID")
		.string(&first)
		.word("OR HEADER REFERENCES")
		.string(&first)
		.word("HEADER IN-REPLY-TO")
		.string(&first)
}

/// A day as a search names it, ie `1-Feb-1994`.
fn day(time: Timestamp) -> String {
	let (year, month, day) = Date::from(time).civil();
	let month = MONTHS[month.clamp(1, 12) as usize - 1];
	format!("{day}-{month}-{year:04}")
}
