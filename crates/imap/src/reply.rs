//! [`ImapReply`], what a server answers, by the grammar of
//! [RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-9), which
//! reads what an older server says too.
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// One value of a line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ImapValue {
	Nil,
	/// A bare word, ie `FETCH`, `12` or `\Seen`.
	Atom(SmolStr),
	/// A quoted string or a literal.
	Text(Bytes),
	List(Vec<Self>),
}

/// The last word on a command, or what a server says unasked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ImapStatus {
	/// The command's, `None` for one unasked.
	pub tag: Option<SmolStr>,
	pub word: StatusWord,
	/// What is in its brackets, ie `UIDVALIDITY 3857529045`.
	pub code: Option<SmolStr>,
	/// For a person to read.
	pub text: SmolStr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusWord {
	Ok,
	No,
	Bad,
	Bye,
	PreAuth,
}

#[derive(Debug, Clone, PartialEq)]
enum ImapLine {
	Data(Vec<ImapValue>),
	Status(ImapStatus),
	/// The server waits for more of a command.
	Continue,
}

/// Every line of an answer, whole.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ImapReply {
	lines: Vec<ImapLine>,
}

/// What a server tells of one mail.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct ImapFetch {
	pub uid: u32,
	pub flags: Vec<SmolStr>,
	pub received: Option<Timestamp>,
	/// Its headers or the whole of it, whichever was asked for.
	pub body: Option<Bytes>,
	pub preview: Option<String>,
}

impl ImapReply {
	/// More mails than a folder holds, where a range could name four billion.
	const MOST: usize = 10_000_000;

	/// Reads the lines of `bytes`, `None` where they are not IMAP or do not end
	/// in a status of a command.
	pub fn parse(bytes: &[u8]) -> Option<Self> {
		let mut lines = Vec::new();
		let mut rest = bytes;
		while !rest.is_empty() {
			let (line, after) = rest.split_at(Self::line_end(rest)?);
			lines.push(ImapLine::parse(line)?);
			rest = after;
		}
		match lines.last()? {
			ImapLine::Status(status)
				if status.tag.is_some() || status.word == StatusWord::Bye =>
			{
				Self { lines }.xsome()
			}
			_ => None,
		}
	}

	/// Where the first line of `bytes` ends, its literals within it, `None`
	/// where more is to come.
	pub fn line_end(bytes: &[u8]) -> Option<usize> {
		let mut start = 0;
		loop {
			let rest = bytes.get(start..)?;
			let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
			let line = &rest[..end];
			start += end + 2;
			match literal_len(line) {
				Some(len) => start = start.checked_add(len)?,
				None => return start.xsome(),
			}
		}
	}

	/// The status a command of the job was refused by, or the farewell of a
	/// server that hung up, reading none of the lines before it.
	pub fn refusal_in(bytes: &[u8]) -> Option<ImapStatus> {
		let mut rest = bytes;
		let mut last = None;
		while !rest.is_empty() {
			let (line, after) = rest.split_at(Self::line_end(rest)?);
			last = line.xsome();
			rest = after;
		}
		match ImapLine::parse(last?)? {
			ImapLine::Status(status) => status.is_refusal().then_some(status),
			_ => None,
		}
	}

	/// What follows the last code of this name, ie `UIDNEXT`.
	pub fn code(&self, name: &str) -> Option<&str> {
		self.statuses()
			.filter_map(|status| status.code.as_deref())
			.filter_map(|code| {
				let (word, rest) = code.split_once(' ').unwrap_or((code, ""));
				word.eq_ignore_ascii_case(name).then_some(rest)
			})
			.last()
	}

	/// The number that follows the last code of this name.
	pub fn number(&self, name: &str) -> Option<u32> {
		self.code(name)?.trim().parse().ok()
	}

	/// What the server says it can do, in capitals.
	pub fn capabilities(&self) -> Vec<SmolStr> {
		let said = self.named("capability").flat_map(|line| {
			line.iter().filter_map(ImapValue::text).collect::<Vec<_>>()
		});
		let coded = self
			.code("capability")
			.unwrap_or_default()
			.split_ascii_whitespace()
			.map(String::from);
		said.chain(coded)
			.map(|word| word.to_ascii_uppercase().into())
			.collect()
	}

	/// The uids a search found, in ascending order.
	pub fn found(&self) -> Vec<u32> {
		let plain = self.named("search").flat_map(|line| {
			line.iter()
				.filter_map(ImapValue::number)
				.collect::<Vec<_>>()
		});
		// the shorter way, ie `* ESEARCH (TAG "a") UID ALL 1:17,21`
		let short = self.named("esearch").flat_map(|line| {
			line.iter()
				.position(|value| value.is_word("all"))
				.and_then(|place| line.get(place + 1)?.text())
				.and_then(|set| UidSet::parse(&set))
				.map(|set| set.uids().take(Self::MOST).collect::<Vec<_>>())
				.unwrap_or_default()
		});
		let mut uids = plain.chain(short).collect::<Vec<_>>();
		uids.sort_unstable();
		uids.dedup();
		uids
	}

	/// What was told of each mail, several lines about one together. A line
	/// naming no uid was unasked for, ie another program's marks.
	pub fn fetched(&self) -> Vec<ImapFetch> {
		let mut mails = Vec::<ImapFetch>::new();
		for line in self.data() {
			let [ImapValue::Atom(_), word, ImapValue::List(items)] = line
			else {
				continue;
			};
			if !word.is_word("fetch") {
				continue;
			}
			let items = items
				.chunks_exact(2)
				.map(|pair| (&pair[0], &pair[1]))
				.collect::<Vec<_>>();
			let Some(uid) = items
				.iter()
				.find(|(name, _)| name.is_word("uid"))
				.and_then(|(_, uid)| uid.number())
			else {
				continue;
			};
			let index = mails
				.iter()
				.position(|mail| mail.uid == uid)
				.unwrap_or_else(|| {
					mails.push(ImapFetch { uid, ..default() });
					mails.len() - 1
				});
			for (name, value) in items {
				mails[index].read(name, value);
			}
		}
		mails
	}

	/// The attributes, separator and name of each folder listed.
	pub fn listed(&self) -> Vec<(Vec<SmolStr>, Option<char>, Bytes)> {
		self.named("list")
			.filter_map(|line| {
				let [ImapValue::List(attributes), separator, name, ..] = line
				else {
					return None;
				};
				(
					attributes
						.iter()
						.filter_map(ImapValue::text)
						.map(|attribute| attribute.to_ascii_lowercase().into())
						.collect(),
					separator.text().and_then(|text| text.chars().next()),
					match name {
						ImapValue::Atom(name) => {
							Bytes::copy_from_slice(name.as_bytes())
						}
						ImapValue::Text(name) => name.clone(),
						_ => return None,
					},
				)
					.xsome()
			})
			.collect()
	}

	fn statuses(&self) -> impl Iterator<Item = &ImapStatus> {
		self.lines.iter().filter_map(|line| match line {
			ImapLine::Status(status) => Some(status),
			_ => None,
		})
	}

	fn data(&self) -> impl Iterator<Item = &[ImapValue]> {
		self.lines.iter().filter_map(|line| match line {
			ImapLine::Data(values) => Some(values.as_slice()),
			_ => None,
		})
	}

	/// What follows `word` on each line that starts with it.
	fn named(&self, word: &str) -> impl Iterator<Item = &[ImapValue]> {
		self.data().filter_map(move |line| {
			line.split_first()
				.filter(|(first, _)| first.is_word(word))
				.map(|(_, rest)| rest)
		})
	}
}

impl ImapFetch {
	pub fn has_flag(&self, flag: &str) -> bool {
		self.flags
			.iter()
			.any(|held| held.eq_ignore_ascii_case(flag))
	}

	fn read(&mut self, name: &ImapValue, value: &ImapValue) {
		let ImapValue::Atom(name) = name else {
			return;
		};
		match (name.to_ascii_lowercase().as_str(), value) {
			("flags", ImapValue::List(flags)) => {
				self.flags = flags
					.iter()
					.filter_map(ImapValue::text)
					.map(SmolStr::new)
					.collect();
			}
			("internaldate", date) => {
				self.received =
					date.text().and_then(|date| Self::internal_date(&date));
			}
			("preview", preview) => self.preview = preview.text(),
			(name, ImapValue::Text(body)) if name.starts_with("body[") => {
				self.body = Some(body.clone());
			}
			_ => {}
		}
	}

	/// Reads ` 7-Jul-1996 02:44:25 -0700`.
	fn internal_date(text: &str) -> Option<Timestamp> {
		let mut words = text.split_ascii_whitespace();
		let mut date = words.next()?.split('-');
		let (day, month, year) = (date.next()?, date.next()?, date.next()?);
		let month = MONTHS
			.iter()
			.position(|known| known.eq_ignore_ascii_case(month))?
			+ 1;
		let day = day.parse::<u8>().ok()?;
		let (time, zone) = (words.next()?, words.next()?);
		let (hours, minutes) = zone.split_at_checked(3)?;
		Timestamp::parse_rfc3339(&format!(
			"{year}-{month:02}-{day:02}T{time}{hours}:{minutes}"
		))
	}
}

/// The months as a mail's dates name them.
pub(crate) const MONTHS: [&str; 12] = [
	"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct",
	"Nov", "Dec",
];

impl ImapValue {
	/// Lists within lists deeper than any answer has.
	const DEEPEST: usize = 16;

	/// Its text, read as utf-8.
	pub fn text(&self) -> Option<String> {
		match self {
			Self::Atom(word) => word.to_string().xsome(),
			Self::Text(text) => {
				String::from_utf8_lossy(text).into_owned().xsome()
			}
			Self::Nil | Self::List(_) => None,
		}
	}

	pub fn number(&self) -> Option<u32> {
		match self {
			Self::Atom(word) => word.parse().ok(),
			_ => None,
		}
	}

	pub fn is_word(&self, word: &str) -> bool {
		matches!(self, Self::Atom(held) if held.eq_ignore_ascii_case(word))
	}

	/// The values of a whole line, its end among them.
	pub fn parse_line(line: &[u8]) -> Option<Vec<Self>> {
		let mut rest = line.strip_suffix(b"\r\n")?;
		let values = Self::parse_list(&mut rest, 0)?;
		rest.is_empty().then_some(values)
	}

	/// The values up to a closing bracket, which is left, or the end.
	fn parse_list(rest: &mut &[u8], depth: usize) -> Option<Vec<Self>> {
		if depth > Self::DEEPEST {
			return None;
		}
		let mut values = Vec::new();
		loop {
			let Some(first) = rest.first() else {
				return values.xsome();
			};
			let value = match first {
				b' ' => {
					*rest = &rest[1..];
					continue;
				}
				b')' if depth > 0 => return values.xsome(),
				b')' => return None,
				b'(' => {
					*rest = &rest[1..];
					let list = Self::parse_list(rest, depth + 1)?;
					*rest = rest.strip_prefix(b")")?;
					Self::List(list)
				}
				b'"' => Self::Text(Self::parse_quoted(rest)?),
				b'{' => Self::Text(Self::parse_literal(rest)?),
				b'~' if rest.get(1) == Some(&b'{') => {
					*rest = &rest[1..];
					Self::Text(Self::parse_literal(rest)?)
				}
				_ => Self::parse_atom(rest),
			};
			values.push(value);
		}
	}

	fn parse_quoted(rest: &mut &[u8]) -> Option<Bytes> {
		let mut text = Vec::new();
		let mut bytes = rest.iter().enumerate().skip(1);
		while let Some((index, byte)) = bytes.next() {
			match byte {
				b'"' => {
					*rest = &rest[index + 1..];
					return Some(text.into());
				}
				b'\\' => text.push(*bytes.next()?.1),
				byte => text.push(*byte),
			}
		}
		None
	}

	fn parse_literal(rest: &mut &[u8]) -> Option<Bytes> {
		let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
		let len = literal_len(&rest[..end])?;
		let start = end + 2;
		let text = rest.get(start..start.checked_add(len)?)?;
		*rest = &rest[start + len..];
		Bytes::copy_from_slice(text).xsome()
	}

	/// A word, what is in square brackets a part of it, ie
	/// `BODY[HEADER.FIELDS (FROM TO)]`.
	fn parse_atom(rest: &mut &[u8]) -> Self {
		let mut is_bracketed = false;
		let end = rest
			.iter()
			.position(|byte| match byte {
				b'[' => {
					is_bracketed = true;
					false
				}
				b']' => {
					is_bracketed = false;
					false
				}
				b' ' | b'(' | b')' => !is_bracketed,
				_ => false,
			})
			.unwrap_or(rest.len());
		// never nothing, a bracket being read before this is asked
		let (word, after) = rest.split_at(end.max(1));
		*rest = after;
		match word.eq_ignore_ascii_case(b"nil") {
			true => Self::Nil,
			false => Self::Atom(String::from_utf8_lossy(word).into()),
		}
	}
}

impl ImapLine {
	fn parse(line: &[u8]) -> Option<Self> {
		if line.starts_with(b"+") {
			return Self::Continue.xsome();
		}
		let (tag, rest) = line.split_at(line.iter().position(|b| *b == b' ')?);
		let rest = rest.trim_ascii_start();
		if let Some(status) = ImapStatus::parse(tag, rest) {
			return Self::Status(status).xsome();
		}
		(tag == b"*")
			.then(|| ImapValue::parse_line(rest))?
			.map(Self::Data)
	}
}

impl ImapStatus {
	/// Whether it ends a job early.
	pub fn is_refusal(&self) -> bool {
		self.word == StatusWord::Bye
			|| self.tag.is_some()
				&& matches!(self.word, StatusWord::No | StatusWord::Bad)
	}

	/// The word of a status nobody asked for, ie a greeting or a farewell.
	pub fn greeting(line: &[u8]) -> Option<StatusWord> {
		Self::parse(b"*", line.strip_prefix(b"* ")?).map(|status| status.word)
	}

	/// Whether it refuses who signs in, and not that anybody does now, ie
	/// `[UNAVAILABLE]` or `[ALERT] Too many connections`.
	pub fn is_of_login(&self) -> bool {
		self.word == StatusWord::No
			&& self.code.as_deref().is_none_or(|code| {
				matches!(
					code.to_ascii_uppercase().as_str(),
					"AUTHENTICATIONFAILED"
						| "AUTHORIZATIONFAILED"
						| "EXPIRED" | "PRIVACYREQUIRED"
						| "CONTACTADMIN" | "NOPERM"
				)
			})
	}

	fn parse(tag: &[u8], rest: &[u8]) -> Option<Self> {
		let rest = String::from_utf8_lossy(rest);
		let rest = rest.trim_end();
		let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
		let word = match word.to_ascii_uppercase().as_str() {
			"OK" => StatusWord::Ok,
			"NO" => StatusWord::No,
			"BAD" => StatusWord::Bad,
			"BYE" => StatusWord::Bye,
			"PREAUTH" => StatusWord::PreAuth,
			_ => return None,
		};
		let (code, text) = rest
			.strip_prefix('[')
			.and_then(|rest| rest.split_once(']'))
			.map(|(code, text)| (Some(code.into()), text.trim_start()))
			.unwrap_or((None, rest));
		Self {
			tag: (tag != b"*").then(|| String::from_utf8_lossy(tag).into()),
			word,
			code,
			text: text.into(),
		}
		.xsome()
	}
}

/// How many bytes follow a line that ends in a literal's length, ie `{310}`.
pub(crate) fn literal_len(line: &[u8]) -> Option<usize> {
	let line = line.strip_suffix(b"}")?;
	let digits = &line[line.iter().rposition(|byte| *byte == b'{')? + 1..];
	core::str::from_utf8(digits).ok()?.parse().ok()
}

/// Uids as a command names them, ie `1:17,21`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct UidSet(Vec<core::ops::RangeInclusive<u32>>);

impl UidSet {
	/// The set of `uids`, whatever their order.
	pub fn new(uids: impl IntoIterator<Item = u32>) -> Self {
		let mut uids = uids.into_iter().collect::<Vec<_>>();
		uids.sort_unstable();
		let mut ranges = Vec::<core::ops::RangeInclusive<u32>>::new();
		for uid in uids {
			match ranges.last_mut() {
				Some(last) if uid <= last.end().saturating_add(1) => {
					*last = *last.start()..=uid;
				}
				_ => ranges.push(uid..=uid),
			}
		}
		Self(ranges)
	}

	/// `None` where it is no set, and an empty one for no text.
	pub fn parse(text: &str) -> Option<Self> {
		let mut ranges = text
			.split(',')
			.filter(|range| !range.is_empty())
			.map(|range| {
				let (first, last) =
					range.split_once(':').unwrap_or((range, range));
				let (first, last) =
					(first.parse::<u32>().ok()?, last.parse::<u32>().ok()?);
				// either end may come first
				(first.min(last)..=first.max(last)).xsome()
			})
			.collect::<Option<Vec<_>>>()?;
		ranges.sort_unstable_by_key(|range| *range.start());
		Self(ranges).xsome()
	}

	pub fn uids(&self) -> impl Iterator<Item = u32> + '_ {
		self.0.iter().flat_map(|range| range.clone())
	}

	pub fn contains(&self, uid: u32) -> bool {
		let after = self.0.partition_point(|range| *range.start() <= uid);
		self.0[..after]
			.last()
			.is_some_and(|range| range.contains(&uid))
	}

	/// The same in several, each short enough for one command, since a server
	/// may refuse a line past 8,192 bytes
	/// ([RFC 7162](https://www.rfc-editor.org/rfc/rfc7162.html#section-4)).
	pub fn split(self) -> Vec<Self> {
		// a range is at most 22 bytes
		const MOST: usize = 256;
		self.0
			.chunks(MOST)
			.map(|ranges| Self(ranges.to_vec()))
			.collect()
	}
}

impl core::fmt::Display for UidSet {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		for (index, range) in self.0.iter().enumerate() {
			if index > 0 {
				f.write_str(",")?;
			}
			match range.start() == range.end() {
				true => write!(f, "{}", range.start())?,
				false => write!(f, "{}:{}", range.start(), range.end())?,
			}
		}
		Ok(())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The examples of [RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-8)
	/// and of those extending it.
	#[beet::test]
	fn reads_replies() {
		let reply = ImapReply::parse(
			b"* 18 EXISTS\r\n\
			* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n\
			* OK [UIDVALIDITY 3857529045] UIDs valid\r\n\
			* OK [PERMANENTFLAGS (\\Deleted \\Seen \\*)] Limited\r\n\
			a1 OK [READ-WRITE] SELECT completed\r\n\
			* 12 FETCH (FLAGS (\\Seen) UID 4827 INTERNALDATE \
			\"17-Jul-1996 02:44:25 -0700\" BODY[HEADER.FIELDS (FROM TO)] \
			{17}\r\nFrom: (a) \"b\"\r\n\r\n PREVIEW NIL)\r\n\
			* 3 FETCH (FLAGS (\\Deleted))\r\n\
			a2 OK FETCH completed\r\n",
		)
		.unwrap();
		reply.number("uidvalidity").xpect_eq(Some(3_857_529_045));
		let fetched = reply.fetched();
		fetched.len().xpect_eq(1);
		let mail = &fetched[0];
		mail.uid.xpect_eq(4827);
		mail.has_flag("\\seen").xpect_true();
		mail.preview.clone().xpect_none();
		mail.received
			.unwrap()
			.format_iso8601_secs()
			.xpect_eq("1996-07-17T09:44:25Z");
		mail.body
			.clone()
			.unwrap()
			.to_vec()
			.xpect_eq(b"From: (a) \"b\"\r\n\r\n".to_vec());
	}

	#[beet::test]
	fn reads_searches_and_folders() {
		ImapReply::parse(b"* SEARCH 84 2 882\r\na OK done\r\n")
			.unwrap()
			.found()
			.xpect_eq(vec![2, 84, 882]);
		ImapReply::parse(
			b"* ESEARCH (TAG \"a\") UID COUNT 3 ALL 4:2,9\r\na OK done\r\n",
		)
		.unwrap()
		.found()
		.xpect_eq(vec![2, 3, 4, 9]);
		ImapReply::parse(b"* SEARCH\r\na OK done\r\n")
			.unwrap()
			.found()
			.xpect_empty();
		let folders = ImapReply::parse(
			b"* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent \\\"Mail\\\"\"\r\n\
			* LIST () \".\" [Gmail].x\r\n\
			* LIST () NIL {60}\r\na\r\nb)\r\na OK done\r\n",
		);
		// a literal longer than it says is no reply
		folders.xpect_none();
		let folders = ImapReply::parse(
			b"* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent \\\"Mail\\\"\"\r\n\
			* LIST () NIL [Gmail].x\r\na OK done\r\n",
		)
		.unwrap()
		.listed();
		folders[0]
			.0
			.clone()
			.xpect_eq(vec![SmolStr::new("\\hasnochildren"), "\\sent".into()]);
		folders[0].1.xpect_eq(Some('/'));
		folders[0].2.to_vec().xpect_eq(b"Sent \"Mail\"".to_vec());
		folders[1].1.xpect_none();
		folders[1].2.to_vec().xpect_eq(b"[Gmail].x".to_vec());
	}

	#[beet::test]
	fn reads_refusals() {
		let refusal = |text: &str| ImapReply::refusal_in(text.as_bytes());
		refusal("a NO [NONEXISTENT] No such mailbox\r\n")
			.unwrap()
			.code
			.xpect_eq(Some("NONEXISTENT".into()));
		refusal("* NO [ALERT] nearly full\r\na OK done\r\n").xpect_none();
		refusal("* BYE too many connections\r\n")
			.unwrap()
			.word
			.xpect_eq(StatusWord::Bye);
	}

	/// Whatever a server sends is read or refused, and neither hangs nor panics.
	#[beet::test]
	fn refuses_what_is_no_reply() {
		for bytes in [
			b"<html></html>".as_slice(),
			b"",
			b"\r\n",
			b"* 1 FETCH (UID 4\r\na OK done\r\n",
			b"* 1 FETCH UID 4)\r\na OK done\r\n",
			b"* LIST () \"/\" \"Sent\r\na OK done\r\n",
			b"* 1 FETCH (BODY[] {99999999999999999999}\r\na OK done\r\n",
			b"* 1 FETCH (BODY[] {18446744073709551615}\r\na OK done\r\n",
			b"* 1 EXISTS\r\n",
		] {
			ImapReply::parse(bytes).xpect_none();
		}
		let deep = format!("* X {}\r\na OK done\r\n", "(".repeat(100_000));
		ImapReply::parse(deep.as_bytes()).xpect_none();
		// more is to come
		ImapReply::line_end(b"* 1 FETCH (BODY[] {5}\r\nabc").xpect_none();
		ImapReply::line_end(b"a OK").xpect_none();
	}

	#[beet::test]
	fn writes_uids() {
		let set = UidSet::new([5, 1, 2, 3, 9, 3]);
		set.to_string().xpect_eq("1:3,5,9");
		UidSet::parse("1:3,5,9").unwrap().xpect_eq(set.clone());
		set.contains(2).xpect_true();
		set.contains(4).xpect_false();
		UidSet::parse("").unwrap().uids().count().xpect_eq(0);
		UidSet::parse("1:*").xpect_none();
		UidSet::new((0..1000).map(|uid| uid * 2))
			.split()
			.len()
			.xpect_eq(4);
	}
}
