//! [`ImapJob`], commands run one after another on one connection.
use crate::reply::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// Commands run in order on one connection, the first refused ending them.
///
/// It is written as it is sent, without its tags, and is the body of a
/// [`Request`], so a client of IMAP is an [`ApiClient`] like any other.
#[derive(Debug, Default, Clone)]
pub(crate) struct ImapJob(Vec<u8>);

/// A command as it is written.
#[derive(Debug, Clone)]
pub(crate) struct ImapCommand(Vec<u8>);

impl ImapJob {
	/// `command` alone.
	pub fn new(command: ImapCommand) -> Self { Self::default().and(command) }

	/// Open `folder` to read it, which changes nothing in it.
	pub fn examine(folder: &[u8]) -> Self {
		Self::new(ImapCommand::new("EXAMINE").string(folder))
	}

	/// Open `folder` to change it.
	pub fn select(folder: &[u8]) -> Self {
		Self::new(ImapCommand::new("SELECT").string(folder))
	}

	pub fn and(mut self, command: ImapCommand) -> Self {
		self.0.extend(command.0);
		self.0.extend(b"\r\n");
		self
	}

	/// The parts of its first command, as [`Self::commands`] has them.
	pub fn parts(&self) -> Vec<&[u8]> {
		Self::commands(&self.0)
			.unwrap_or_default()
			.into_iter()
			.next()
			.unwrap_or_default()
	}

	pub fn into_request(self) -> Request {
		Request::post("").with_body(Bytes::from(self.0))
	}

	/// The commands of `body`, each in the parts it is sent in: every part but
	/// the last ends by naming how long the next is, and waits to be told to go
	/// on. `None` where the last is cut short.
	pub fn commands(mut body: &[u8]) -> Option<Vec<Vec<&[u8]>>> {
		let mut commands = Vec::new();
		while !body.is_empty() {
			let mut parts = Vec::new();
			// how much of a part is a literal's, which ends no line
			let mut literal = 0;
			loop {
				let rest = body.get(literal..)?;
				let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
				let (part, after) = body.split_at(literal + end + 2);
				parts.push(part);
				body = after;
				match literal_len(&rest[..end]) {
					Some(len) => literal = len,
					None => break,
				}
			}
			commands.push(parts);
		}
		commands.xsome()
	}

	/// The tag of the command at `index`, beginning with its own first word, so
	/// that a refusal says of what it is.
	pub fn tag(command: &[u8], index: usize) -> String {
		let word = command
			.iter()
			.take_while(|byte| byte.is_ascii_alphabetic())
			.map(|byte| byte.to_ascii_lowercase() as char)
			.collect::<String>();
		format!("{word}{index}")
	}
}

impl ImapCommand {
	/// The most a quoted string holds before it is sent as a literal.
	const QUOTED: usize = 512;

	/// `words` as they are, which are never what somebody typed.
	pub fn new(words: &str) -> Self { Self(words.as_bytes().to_vec()) }

	/// More of the command, never what somebody typed.
	pub fn word(mut self, word: impl core::fmt::Display) -> Self {
		self.0.extend(format!(" {word}").as_bytes());
		self
	}

	/// Any text at all, which ends no command: quoted where it can be, else as
	/// a literal.
	pub fn string(mut self, text: impl AsRef<[u8]>) -> Self {
		let text = text.as_ref();
		self.0.push(b' ');
		let is_quoted = text.len() <= Self::QUOTED
			&& text.iter().all(|byte| (b' '..=b'~').contains(byte));
		if !is_quoted {
			return self.literal(text);
		}
		self.0.push(b'"');
		for byte in text {
			if matches!(byte, b'"' | b'\\') {
				self.0.push(b'\\');
			}
			self.0.push(*byte);
		}
		self.0.push(b'"');
		self
	}

	/// A mail to keep.
	pub fn mail(mut self, mime: &[u8]) -> Self {
		self.0.push(b' ');
		self.literal(mime)
	}

	fn literal(mut self, text: &[u8]) -> Self {
		self.0.extend(format!("{{{}}}\r\n", text.len()).as_bytes());
		self.0.extend(text);
		self
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Whatever a name holds, it is one command and no more.
	#[beet::test]
	fn ends_no_command_early() {
		for name in ["Garden", "a \"b\" \\", "x\r\nDELETE INBOX", "caf\u{e9}"] {
			let job =
				ImapJob::examine(name.as_bytes()).and(ImapCommand::new("NOOP"));
			let commands = ImapJob::commands(&job.0).unwrap();
			commands.len().xpect_eq(2);
			commands[1].xpect_eq(vec![b"NOOP\r\n".as_slice()]);
			let line = commands[0].concat();
			ImapReply::line_end(&line).xpect_eq(Some(line.len()));
			ImapValue::parse_line(&line).unwrap()[1]
				.text()
				.unwrap()
				.xpect_eq(name);
		}
	}

	#[beet::test]
	fn waits_before_a_literal() {
		let job = ImapJob::new(
			ImapCommand::new("APPEND")
				.string("Drafts")
				.word("(\\Draft)")
				.mail(b"To: x {3}\r\n\r\nhi"),
		);
		let commands = ImapJob::commands(&job.0).unwrap();
		commands[0].xpect_eq(vec![
			b"APPEND \"Drafts\" (\\Draft) {15}\r\n".as_slice(),
			b"To: x {3}\r\n\r\nhi\r\n",
		]);
		ImapJob::tag(commands[0][0], 0).xpect_eq("append0");
		ImapJob::commands(b"NOOP").xpect_none();
		ImapJob::commands(b"APPEND x {9}\r\nhi\r\n").xpect_none();
	}
}
