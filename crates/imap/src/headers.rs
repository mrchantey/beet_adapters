//! [`MailHeaders`], the headers of a mail as the server holds them.
use crate::ids::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Each header's name and value, its lines made one.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct MailHeaders(Vec<(String, String)>);

impl MailHeaders {
	/// Those a mail is listed by.
	pub const LISTED: &'static str =
		"(FROM TO SUBJECT MESSAGE-ID REFERENCES IN-REPLY-TO)";

	/// Reads the headers a mail begins with, whatever follows them.
	pub fn parse(mime: &[u8]) -> Self {
		let mut headers = Vec::<(String, String)>::new();
		for line in mime.split(|byte| *byte == b'\n') {
			let line = line.strip_suffix(b"\r").unwrap_or(line);
			if line.is_empty() {
				break;
			}
			let line = String::from_utf8_lossy(line);
			match line.split_once(':') {
				_ if line.starts_with([' ', '\t']) => {
					if let Some((_, value)) = headers.last_mut() {
						value.push_str(&line);
					}
				}
				Some((name, value)) => headers
					.push((name.trim_end().into(), value.trim_start().into())),
				None => {}
			}
		}
		Self(headers)
	}

	pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
		self.0
			.iter()
			.map(|(name, value)| (name.as_str(), value.as_str()))
	}

	pub fn message_id(&self) -> Option<MailMessageId> {
		self.first_id("message-id")
	}

	/// The mail thread it is of, named by the mail that began it: the first of
	/// its `References`, else what it answers, else itself
	/// ([RFC 5322](https://www.rfc-editor.org/rfc/rfc5322.html#section-3.6.4)).
	pub fn thread(&self) -> Option<MailThreadId> {
		self.first_id("references")
			.or_else(|| self.first_id("in-reply-to"))
			.or_else(|| self.message_id())
			.and_then(|id| {
				MailThreadId::parse(&escape(id.as_str().as_bytes())).ok()
			})
	}

	/// The first id of the header `name`, which need not stand apart from the
	/// next
	/// ([RFC 5322](https://www.rfc-editor.org/rfc/rfc5322.html#section-3.6.4)).
	fn first_id(&self, name: &str) -> Option<MailMessageId> {
		let (_, value) = self
			.iter()
			.find(|(held, _)| held.eq_ignore_ascii_case(name))?;
		let (_, opened) = value.split_once('<')?;
		let (id, _) = opened.split_once('>')?;
		MailMessageId::parse(id).ok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_a_thread_by_its_first_mail() {
		let thread = |mime: &str| {
			MailHeaders::parse(mime.as_bytes())
				.thread()
				.map(|thread| thread.to_string())
		};
		thread(
			"references: <a/1@example.com>\r\n <b@example.com>\r\n\
			 Message-ID: <c@example.com>\r\n\r\nReferences: <no@example.com>",
		)
		.xpect_eq(Some("a=2F1=40example.com".into()));
		thread("In-Reply-To: <b@example.com>\nMessage-ID: <c@example.com>\n")
			.xpect_eq(Some("b=40example.com".into()));
		thread("References: <a@example.com><b@example.com>\r\n")
			.xpect_eq(Some("a=40example.com".into()));
		thread("Message-Id:<c@example.com>\r\n")
			.xpect_eq(Some("c=40example.com".into()));
		thread("Subject: x\r\n\r\nMessage-ID: <c@example.com>").xpect_none();
	}
}
