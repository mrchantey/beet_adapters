//! The one place MIME is built and read.
use crate::prelude::*;
// named, since beet's prelude holds others
use crate::prelude::Mail;
use crate::prelude::MailAddress;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::mime::MimePart;
use mail_parser::AddressList;
use mail_parser::MessageParser;
use mail_parser::MessagePart;

impl OutgoingMail {
	/// To its `reply_to` else its `from`, subject and thread kept.
	pub fn reply_to(
		mail: &Mail,
		from: MailAddress,
		text: impl Into<String>,
	) -> Self {
		let is_reply = mail
			.subject
			.get(..3)
			.is_some_and(|start| start.eq_ignore_ascii_case("re:"));
		Self {
			from,
			to: match mail.reply_to.is_empty() {
				true => mail.from.clone(),
				false => mail.reply_to.clone(),
			},
			cc: Vec::new(),
			bcc: Vec::new(),
			subject: match is_reply {
				true => mail.subject.clone(),
				false => format!("Re: {}", mail.subject),
			},
			text: text.into(),
			html: None,
			attachments: Vec::new(),
			reply: Some(ReplyContext {
				mail: mail.state.id.clone(),
				thread: mail.state.thread.clone(),
				message_id: mail.message_id.clone(),
				references: mail.references.clone(),
			}),
		}
	}

	/// The `Message-ID` this is sent under for `token`, the same each time, so
	/// a lost reply is settled by [`MailProvider::find`].
	pub fn message_id(&self, token: &CallToken) -> Result<MailMessageId> {
		let from = Mime::address(&self.from)?;
		let domain = from.rsplit('@').next().unwrap_or_default();
		MailMessageId::parse(&format!("{}@{domain}", token.vendor_key()))
	}

	/// The message, its `Message-ID` made of `token`.
	///
	/// # Errors
	/// Errors on a line break in any header value, which would forge a header,
	/// and on an address that is not one alone.
	pub fn to_mime(&self, token: &CallToken) -> Result<Bytes> {
		// 1. who it is from and to
		let mut message = MessageBuilder::new()
			.message_id(self.message_id(token)?.to_string())
			.from(Mime::mailbox(&self.from)?)
			.subject(Mime::header(&self.subject)?)
			.text_body(self.text.as_str());
		if !self.to.is_empty() {
			message = message.to(Mime::mailboxes(&self.to)?);
		}
		if !self.cc.is_empty() {
			message = message.cc(Mime::mailboxes(&self.cc)?);
		}
		if !self.bcc.is_empty() {
			message = message.bcc(Mime::mailboxes(&self.bcc)?);
		}
		if let Some(html) = &self.html {
			message = message.html_body(html.as_str());
		}
		// 2. the thread it continues
		if let Some(reply) = &self.reply
			&& let Some(answered) = &reply.message_id
		{
			let thread = reply
				.references
				.iter()
				.filter(|id| *id != answered)
				.chain([answered])
				.map(ToString::to_string)
				.collect::<Vec<_>>();
			message =
				message.in_reply_to(answered.to_string()).references(thread);
		}
		// 3. its files
		for attachment in &self.attachments {
			let media_type =
				Mime::header(attachment.media.media_type().as_str())?;
			let bytes = attachment.media.bytes().to_vec();
			// a mail in a mail is never encoded, so one that would need it is
			// a file (https://www.rfc-editor.org/rfc/rfc2046.html#section-5.2.1)
			if media_type.starts_with("message/") {
				let name = attachment.filename.as_deref().unwrap_or("mail.eml");
				let name = Mime::header(name)?;
				let part = match Mime::is_plain(&bytes) {
					true => MimePart::new(media_type, bytes)
						.transfer_encoding("7bit"),
					false => MimePart::new("application/octet-stream", bytes),
				};
				message
					.attachments
					.get_or_insert_default()
					.push(part.attachment(name));
				continue;
			}
			message = match (&attachment.content_id, &attachment.filename) {
				(Some(id), _) => message.inline(
					media_type,
					MailMessageId::parse(id)?.to_string(),
					bytes,
				),
				(None, Some(filename)) => message.attachment(
					media_type,
					Mime::header(filename)?,
					bytes,
				),
				(None, None) => {
					message.attachment(media_type, "attachment", bytes)
				}
			};
		}
		Bytes::from(message.write_to_vec()?).xok()
	}

	/// The message with no `Bcc`, and every recipient beside it, for SMTP.
	pub fn to_smtp(
		&self,
		token: &CallToken,
	) -> Result<(Vec<MailAddress>, Bytes)> {
		let mut recipients = Vec::<MailAddress>::new();
		for address in self.to.iter().chain(&self.cc).chain(&self.bcc) {
			// one never written to a header is refused all the same
			Mime::address(address)?;
			if !recipients
				.iter()
				.any(|known| known.address == address.address)
			{
				recipients.push(address.clone());
			}
		}
		let mime = Self {
			bcc: Vec::new(),
			..self.clone()
		}
		.to_mime(token)?;
		(recipients, mime).xok()
	}

	/// What a receipt compares, each file as its [`Cid`].
	pub(super) fn digest(&self) -> impl Serialize + use<> {
		let files = self
			.attachments
			.iter()
			.map(|file| {
				(
					file.filename.clone(),
					file.content_id.clone(),
					file.media.media_type().clone(),
					Cid::new(Cid::RAW, file.media.bytes()).to_string(),
				)
			})
			.collect::<Vec<_>>();
		(
			(self.from.clone(), self.to.clone()),
			(self.cc.clone(), self.bcc.clone()),
			(self.subject.clone(), self.text.clone(), self.html.clone()),
			files,
			self.reply.clone(),
		)
	}
}

impl MimeMail {
	/// A draft as it now stands, for SMTP: who it is from, everybody it is to,
	/// and the message with no `Bcc`, dated now.
	///
	/// # Errors
	/// Errors where it is from or to nobody, or to an address that is not one
	/// alone.
	pub fn to_smtp(&self) -> Result<(MailAddress, Vec<MailAddress>, Bytes)> {
		let message =
			MessageParser::default().parse(&self.mime[..]).ok_or_else(
				|| bevyhow!("the draft `{}` is no MIME message", self.state.id),
			)?;
		// 1. whom its headers name
		let from = Mime::addresses(message.from())
			.into_iter()
			.next()
			.ok_or_else(|| {
				bevyhow!("the draft `{}` is from nobody", self.state.id)
			})?;
		Mime::address(&from)?;
		let mut recipients = Vec::<MailAddress>::new();
		for address in [message.to(), message.cc(), message.bcc()]
			.into_iter()
			.flat_map(Mime::addresses)
		{
			Mime::address(&address)?;
			if !recipients
				.iter()
				.any(|known| known.address == address.address)
			{
				recipients.push(address);
			}
		}
		if recipients.is_empty() {
			bevybail!("the draft `{}` is to nobody", self.state.id);
		}
		// 2. the rest as it is, byte for byte
		let mut mime =
			format!("Date: {}\r\n", Timestamp::now().format_rfc2822())
				.into_bytes();
		let mut is_headers = true;
		let mut is_kept = true;
		for line in self.mime.split_inclusive(|byte| *byte == b'\n') {
			if is_headers && line.trim_ascii().is_empty() {
				is_headers = false;
			} else if is_headers && !matches!(line.first(), Some(b' ' | b'\t'))
			{
				// a line begun by a space goes on with the one before it
				let name = line.split(|byte| *byte == b':').next();
				let name = name.unwrap_or_default().trim_ascii();
				is_kept = !name.eq_ignore_ascii_case(b"bcc")
					&& !name.eq_ignore_ascii_case(b"date");
			}
			if !is_headers || is_kept {
				mime.extend_from_slice(line);
			}
		}
		(from, recipients, mime.into()).xok()
	}
}

impl Mail {
	/// Reads what the vendor holds.
	pub(super) fn parse(mail: MimeMail) -> Result<Self> {
		let message =
			MessageParser::default().parse(&mail.mime[..]).ok_or_else(
				|| bevyhow!("the mail `{}` is no MIME message", mail.state.id),
			)?;
		// a mail naming only what it answers still names its thread
		let references = message
			.references()
			.or_else(|| message.in_reply_to())
			.map(|ids| {
				ids.iter()
					.filter_map(|id| MailMessageId::parse(id).ok())
					.collect()
			})
			.unwrap_or_default();
		// the parser offers a plain text body as html, and html as plain text
		let has_html = message
			.html_body()
			.any(|part| part.is_content_type("text", "html"));
		Self {
			message_id: message
				.message_id()
				.and_then(|id| MailMessageId::parse(id).ok()),
			references,
			from: Mime::addresses(message.from()),
			reply_to: Mime::addresses(message.reply_to()),
			to: Mime::addresses(message.to()),
			cc: Mime::addresses(message.cc()),
			subject: message.subject().unwrap_or_default().into(),
			date: message
				.date()
				.filter(|date| date.is_valid())
				.map(|date| Timestamp::from_secs(date.to_timestamp())),
			text: Mime::joined(message.text_bodies()),
			html: has_html
				.then(|| Mime::joined(message.html_bodies()))
				.flatten(),
			attachments: message.attachments().map(Mime::attachment).collect(),
			state: mail.state,
		}
		.xok()
	}
}

impl MailSummary {
	/// Reads the headers a vendor lists a mail by, each a name in any case and
	/// its value as the mail holds it or already decoded. Any but `From`, `To`,
	/// `Subject` and `Message-ID` is passed over.
	pub fn from_headers<'a>(
		state: MailState,
		headers: impl IntoIterator<Item = (&'a str, &'a str)>,
		preview: Option<String>,
	) -> Self {
		// one line each, so a value holding a line break is no header of its own
		let mut text = String::new();
		for (name, value) in headers {
			if ["from", "to", "subject", "message-id"]
				.iter()
				.any(|known| name.eq_ignore_ascii_case(known))
			{
				let value = value.split_ascii_whitespace().collect::<Vec<_>>();
				text.push_str(&format!("{name}: {}\r\n", value.join(" ")));
			}
		}
		text.push_str("\r\n");
		let message = MessageParser::default().parse(text.as_bytes());
		let message = message.as_ref();
		Self {
			state,
			message_id: message
				.and_then(|message| message.message_id())
				.and_then(|id| MailMessageId::parse(id).ok()),
			from: Mime::addresses(message.and_then(|message| message.from())),
			to: Mime::addresses(message.and_then(|message| message.to())),
			subject: message
				.and_then(|message| message.subject())
				.unwrap_or_default()
				.into(),
			preview,
		}
	}
}

/// Between a header and the types here.
struct Mime;

impl Mime {
	/// Text that is one header value and no more.
	fn header(value: &str) -> Result<&str> {
		if value.chars().any(|char| matches!(char, '\r' | '\n' | '\0')) {
			bevybail!("a mail's header may hold no line break");
		}
		value.xok()
	}

	/// One address and no more, since another may hide behind a comma.
	fn address(address: &MailAddress) -> Result<&str> {
		let text = address.address.as_str();
		let is_one = text.rsplit_once('@').is_some_and(|(name, domain)| {
			!name.is_empty() && !domain.is_empty()
		}) && !text.chars().any(|char| {
			char.is_whitespace()
				|| char.is_control()
				|| matches!(char, '<' | '>' | ',' | ';')
		});
		if !is_one {
			bevybail!(
				"a mail's address is one address alone, ie `ann@example.com`"
			);
		}
		text.xok()
	}

	fn mailbox(address: &MailAddress) -> Result<Address<'_>> {
		let name = address.name.as_deref().map(Self::header).transpose()?;
		Address::new_address(name, Self::address(address)?).xok()
	}

	fn mailboxes(addresses: &[MailAddress]) -> Result<Address<'_>> {
		addresses
			.iter()
			.map(Self::mailbox)
			.collect::<Result<Vec<_>>>()?
			.xmap(Address::new_list)
			.xok()
	}

	fn addresses(list: Option<AddressList<'_>>) -> Vec<MailAddress> {
		list.into_iter()
			.flat_map(|list| list.mailboxes())
			.filter_map(|mailbox| {
				Some(MailAddress {
					name: mailbox.name().map(SmolStr::new),
					address: mailbox.address()?.into(),
				})
			})
			.collect()
	}

	fn joined<'a>(
		bodies: impl Iterator<Item = std::borrow::Cow<'a, str>>,
	) -> Option<String> {
		let text = bodies.collect::<Vec<_>>().join("\n");
		(!text.trim().is_empty()).then_some(text)
	}

	/// Whether `bytes` go as they are through any server
	/// ([RFC 2045](https://www.rfc-editor.org/rfc/rfc2045.html#section-2.7)).
	fn is_plain(bytes: &[u8]) -> bool {
		bytes.ends_with(b"\r\n")
			&& bytes.split_inclusive(|byte| *byte == b'\n').all(|line| {
				line.strip_suffix(b"\r\n").is_some_and(|line| {
					line.len() <= 998
						&& line.iter().all(|byte| {
							byte.is_ascii() && !matches!(byte, 0 | b'\r')
						})
				})
			})
	}

	fn attachment(part: MessagePart<'_>) -> MailAttachment {
		let media_type = part
			.content_type()
			.and_then(|kind| {
				let subtype = kind.subtype()?;
				MediaType::from_content_type(&format!(
					"{}/{subtype}",
					kind.ctype()
				))
				.xsome()
			})
			.unwrap_or(MediaType::Bytes);
		MailAttachment {
			filename: part.attachment_name().map(SmolStr::new),
			content_id: part
				.content_id()
				.map(|id| id.trim_matches(['<', '>']).into()),
			media: MediaBytes::new(media_type, part.decoded().into_owned()),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn outgoing() -> OutgoingMail {
		OutgoingMail {
			from: MailAddress::new("shop@example.com"),
			to: vec![MailAddress {
				name: Some("Ann".into()),
				address: "ann@example.com".into(),
			}],
			cc: Vec::new(),
			bcc: vec![MailAddress::new("books@example.com")],
			subject: "Your order ☕".into(),
			text: "It is ready.".into(),
			html: None,
			attachments: vec![MailAttachment {
				filename: Some("order.txt".into()),
				content_id: None,
				media: MediaBytes::new_text("one cup"),
			}],
			reply: None,
		}
	}

	fn state() -> MailState {
		MailState {
			id: MailId::parse("m1").unwrap(),
			thread: None,
			folders: Vec::new(),
			received: Timestamp::from_secs(1_800_000_000),
			read: false,
			flagged: false,
		}
	}

	fn received(mime: Bytes) -> Mail {
		Mail::parse(MimeMail {
			state: state(),
			mime,
		})
		.unwrap()
	}

	#[beet::test]
	fn reads_what_it_writes() {
		let token = CallToken::new("order 7");
		let mail = received(outgoing().to_mime(&token).unwrap());
		mail.message_id
			.xpect_eq(Some(outgoing().message_id(&token).unwrap()));
		mail.to.xpect_eq(outgoing().to);
		mail.subject.xpect_eq("Your order ☕".to_string());
		mail.text.unwrap().trim().xpect_eq("It is ready.");
		mail.html.xpect_none();
		mail.attachments[0]
			.media
			.as_utf8()
			.unwrap()
			.xpect_eq("one cup");
	}

	/// A mail forwarded whole goes as it is, else as a file.
	#[beet::test]
	fn attaches_a_mail() {
		for (body, media_type) in [
			("Kept.\r\n", "message/rfc822"),
			("Kept, caf\u{e9}.\r\n", "application/octet-stream"),
		] {
			let kept = format!("Subject: Old\r\n\r\n{body}");
			let mime = OutgoingMail {
				attachments: vec![MailAttachment {
					filename: Some("old.eml".into()),
					content_id: None,
					media: MediaBytes::new(
						MediaType::from_content_type("message/rfc822"),
						kept.clone().into_bytes(),
					),
				}],
				..outgoing()
			}
			.to_mime(&CallToken::new("order 7"))
			.unwrap();
			let text = String::from_utf8(mime.to_vec()).unwrap();
			text.contains(&kept)
				.xpect_eq(media_type == "message/rfc822");
			let file = received(mime).attachments.remove(0);
			file.filename.xpect_eq(Some("old.eml".into()));
			file.media.media_type().as_str().xpect_eq(media_type);
			file.media.bytes().xpect_eq(kept.as_bytes());
		}
	}

	/// Vendors differ on whether a header they list is decoded.
	#[beet::test]
	fn summarizes_by_headers() {
		for (name, subject) in [
			("=?utf-8?q?Zo=C3=AB?=", "=?utf-8?b?WW91ciBvcmRlciDimJU=?="),
			("Zoë", "Your order ☕"),
		] {
			let from = format!("{name} <zoe@example.com>");
			let summary = MailSummary::from_headers(
				state(),
				[
					("FROM", from.as_str()),
					("To", "ann@example.com,\r\n \"B, Co\" <b@example.com>"),
					("Subject", subject),
					("Message-Id", "<1@example.com>"),
					("X-Mailer", "Beet"),
				],
				None,
			);
			summary.from.xpect_eq(vec![MailAddress {
				name: Some("Zoë".into()),
				address: "zoe@example.com".into(),
			}]);
			summary.to.len().xpect_eq(2);
			summary.to[1].name.clone().unwrap().xpect_eq("B, Co");
			summary.subject.as_str().xpect_eq("Your order ☕");
			summary
				.message_id
				.unwrap()
				.as_str()
				.xpect_eq("1@example.com");
		}
		// a value is one header and no more
		let forged = MailSummary::from_headers(
			state(),
			[("Subject", "Hi\r\nFrom: eve@example.com")],
			None,
		);
		forged.from.is_empty().xpect_true();
		forged.message_id.xpect_none();
	}

	#[beet::test]
	fn a_reply_keeps_its_thread() {
		let first = received(outgoing().to_mime(&CallToken::mint()).unwrap());
		let reply = OutgoingMail::reply_to(
			&first,
			MailAddress::new("ann@example.com"),
			"Thanks",
		);
		(&reply.to).xpect_eq(vec![MailAddress::new("shop@example.com")]);
		reply.subject.as_str().xpect_eq("Re: Your order ☕");
		received(reply.to_mime(&CallToken::mint()).unwrap())
			.references
			.xpect_eq(vec![first.message_id.unwrap()]);
	}

	#[beet::test]
	fn a_draft_names_no_bcc() {
		let state = MailState {
			id: MailId::parse("1").unwrap(),
			thread: None,
			folders: Vec::new(),
			received: Timestamp::now(),
			read: true,
			flagged: false,
		};
		let draft = |mime: &'static str| MimeMail {
			state: state.clone(),
			mime: Bytes::from_static(mime.as_bytes()),
		};
		let (from, recipients, mime) = draft(
			"From: Ann <ann@example.com>\r\nBCC: finch@example.com,\r\n \
			 robin@example.com\r\nTo: wren@example.com\r\nDate: Thu, 01 Jan \
			 1970 00:00:00 +0000\r\nSubject: Tea\r\n\r\nBcc: is a word here\r\n",
		)
		.to_smtp()
		.unwrap();
		from.address.as_str().xpect_eq("ann@example.com");
		recipients
			.iter()
			.map(|address| address.address.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"wren@example.com",
				"finch@example.com",
				"robin@example.com",
			]);
		String::from_utf8(mime.to_vec())
			.unwrap()
			.xpect_ends_with(
				"From: Ann <ann@example.com>\r\nTo: \
				 wren@example.com\r\nSubject: Tea\r\n\r\nBcc: is a word here\r\n",
			)
			.xpect_starts_with("Date: ")
			.xnot()
			.xpect_contains("1970");
		draft("From: ann@example.com\r\n\r\nTo nobody\r\n")
			.to_smtp()
			.unwrap_err()
			.to_string()
			.xpect_contains("is to nobody");
	}

	#[beet::test]
	fn smtp_names_no_bcc() {
		let (recipients, mime) =
			outgoing().to_smtp(&CallToken::mint()).unwrap();
		recipients.len().xpect_eq(2);
		String::from_utf8_lossy(&mime)
			.contains("books@example.com")
			.xpect_false();
	}

	#[beet::test]
	fn forges_no_header() {
		let token = CallToken::mint();
		OutgoingMail {
			subject: "Hi\r\nBcc: eve@example.com".into(),
			..outgoing()
		}
		.to_mime(&token)
		.unwrap_err();
		OutgoingMail {
			to: vec![MailAddress::new("ann@example.com>, <eve@example.com")],
			..outgoing()
		}
		.to_mime(&token)
		.unwrap_err();
	}
}
