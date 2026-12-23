//! How a mailbox's own names are written as ids.
//!
//! IMAP numbers a mail within its folder alone, for as long as the folder
//! keeps its `UIDVALIDITY`
//! ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-2.3.1.1)),
//! so an id is all three.
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Which mail of which folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct MailPlace {
	/// The folder's name as the server writes it.
	pub folder: Bytes,
	pub validity: u32,
	pub uid: u32,
}

impl MailPlace {
	pub fn parse(id: &str) -> Result<Self> {
		let mut parts = id.splitn(3, '.');
		let mut next = || parts.next().unwrap_or_default();
		let (validity, uid) = (next().parse::<u32>(), next().parse::<u32>());
		match (validity, uid, unescape(next())) {
			(Ok(validity), Ok(uid), Some(folder)) if !folder.is_empty() => {
				Self {
					folder: folder.into(),
					validity,
					uid,
				}
				.xok()
			}
			_ => bevybail!(
				"`{id}` is no mail of a mailbox's: take one from `mail/list`"
			),
		}
	}

	pub fn id(&self) -> MailId {
		MailId::parse(&self.to_string())
			.expect("a place is written with no slash")
	}
}

impl core::fmt::Display for MailPlace {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}.{}.{}", self.validity, self.uid, escape(&self.folder))
	}
}

/// `bytes` as one path segment, all but letters, digits, `-`, `_` and `.`
/// written `=2F`.
pub(crate) fn escape(bytes: &[u8]) -> String {
	let mut text = String::with_capacity(bytes.len());
	for byte in bytes {
		match byte {
			b'-' | b'_' | b'.' => text.push(*byte as char),
			byte if byte.is_ascii_alphanumeric() => text.push(*byte as char),
			byte => text.push_str(&format!("={byte:02X}")),
		}
	}
	text
}

/// What [`escape`] wrote.
pub(crate) fn unescape(text: &str) -> Option<Vec<u8>> {
	let mut bytes = Vec::with_capacity(text.len());
	let mut rest = text.as_bytes();
	while let Some((first, after)) = rest.split_first() {
		rest = after;
		if *first != b'=' {
			bytes.push(*first);
			continue;
		}
		let (digits, after) = rest.split_at_checked(2)?;
		let digits = core::str::from_utf8(digits).ok()?;
		bytes.push(u8::from_str_radix(digits, 16).ok()?);
		rest = after;
	}
	bytes.xsome()
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn returns_what_it_was_given() {
		for folder in ["INBOX", "a/b c.d", "Caf\u{e9}", "100% =2F&-"] {
			let place = MailPlace {
				folder: Bytes::copy_from_slice(folder.as_bytes()),
				validity: 3_857_529_045,
				uid: 7,
			};
			MailPlace::parse(place.id().as_str())
				.unwrap()
				.xpect_eq(place);
		}
		for id in ["", "7", "1.2", "1.2.", "x.2.INBOX", "1.2.=G0", "1.2.=2"] {
			MailPlace::parse(id).xpect_err();
		}
	}
}
