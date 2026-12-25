//! [`SmtpJob`], a mail handed to a server to send, and [`SmtpReply`], what it
//! says to that ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html)).
use beet::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailAddress;

/// One mail: from whom, to whom, and what.
///
/// It is written as it is sent, and is the body of a [`Request`], so a client
/// of SMTP is an [`ApiClient`] like any other.
pub(crate) struct SmtpJob;

/// Every answer to the commands of a [`SmtpJob`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SmtpReply(Vec<SmtpAnswer>);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SmtpAnswer {
	pub code: u16,
	/// Its lines, for a person to read.
	pub lines: Vec<String>,
}

impl SmtpJob {
	/// What ends the envelope, on a line of its own.
	const DATA: &'static [u8] = b"DATA\r\n";

	/// # Errors
	/// Errors on an address no server would take as it is.
	pub fn request(
		from: &MailAddress,
		to: &[MailAddress],
		mime: &[u8],
	) -> Result<Request> {
		let (data, size) = Self::data(mime);
		let mut body =
			format!("MAIL FROM:<{}> SIZE={size}", Self::address(from)?);
		if !mime.is_ascii() {
			body.push_str(" BODY=8BITMIME");
		}
		body.push_str("\r\n");
		for address in to {
			body.push_str(&format!(
				"RCPT TO:<{}>\r\n",
				Self::address(address)?
			));
		}
		let mut body = body.into_bytes();
		body.extend(Self::DATA);
		body.extend(data);
		Request::post("").with_body(body).xok()
	}

	/// The commands of the envelope, and the mail after them, `None` where
	/// `body` is no job.
	pub fn parts(body: &[u8]) -> Option<(Vec<&[u8]>, &[u8])> {
		let mut commands = Vec::new();
		let mut rest = body;
		loop {
			let end = rest.windows(2).position(|pair| pair == b"\r\n")? + 2;
			let (line, after) = rest.split_at(end);
			if line == Self::DATA {
				return (commands, after).xsome();
			}
			commands.push(line);
			rest = after;
		}
	}

	/// `mime` as it is sent, and the size it is declared as, which counts
	/// neither the dots added nor the one that ends it
	/// ([RFC 1870](https://www.rfc-editor.org/rfc/rfc1870.html#section-5)).
	///
	/// Each line is ended alike, one that starts with a dot
	/// given another, and a dot alone put at its end
	/// ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html#section-4.5.2)).
	///
	/// A line break written by halves is made whole, since what a server makes
	/// of one is how a second mail is hidden in a first.
	fn data(mime: &[u8]) -> (Vec<u8>, usize) {
		let mut data = Vec::with_capacity(mime.len() + 5);
		let mut dots = 0;
		let mut rest = mime;
		while !rest.is_empty() {
			let end = rest
				.iter()
				.position(|byte| matches!(byte, b'\r' | b'\n'))
				.unwrap_or(rest.len());
			let (line, after) = rest.split_at(end);
			if line.starts_with(b".") {
				data.push(b'.');
				dots += 1;
			}
			data.extend(line);
			data.extend(b"\r\n");
			rest = after
				.strip_prefix(b"\r\n")
				.or_else(|| after.get(1..))
				.unwrap_or_default();
		}
		let size = data.len() - dots;
		data.extend(b".\r\n");
		(data, size)
	}

	/// An address as an envelope holds it, which is within angle brackets.
	fn address(address: &MailAddress) -> Result<&str> {
		let text = address.address.as_str();
		if !text.is_ascii() {
			bevybail!(
				"`{text}` is not in plain letters, which is all SMTP is sure \
				 to take: write its domain as it is registered, ie \
				 `xn--caf-dma.example`"
			);
		}
		let is_one = text.contains('@')
			&& text
				.bytes()
				.all(|byte| byte.is_ascii_graphic() && !b"<>".contains(&byte));
		match is_one {
			true => text.xok(),
			false => bevybail!("a mail's address is one address alone"),
		}
	}
}

impl SmtpReply {
	/// Reads every answer in `bytes`, `None` where they are not SMTP.
	pub fn parse(bytes: &[u8]) -> Option<Self> {
		let mut answers = Vec::new();
		let mut rest = bytes;
		while !rest.is_empty() {
			let (answer, after) = rest.split_at(Self::answer_end(rest)?);
			answers.push(SmtpAnswer::parse(answer)?);
			rest = after;
		}
		(!answers.is_empty()).then_some(Self(answers))
	}

	/// Where the first answer of `bytes` ends, `None` where more is to come.
	pub fn answer_end(bytes: &[u8]) -> Option<usize> {
		let mut start = 0;
		loop {
			let rest = &bytes[start..];
			let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
			start += end + 2;
			// `250-` where more lines follow
			if rest[..end].get(3) != Some(&b'-') {
				return start.xsome();
			}
		}
	}

	/// The first command refused.
	pub fn refusal(&self) -> Option<&SmtpAnswer> {
		self.0.iter().find(|answer| answer.code >= 400)
	}

	/// Whether the mail was taken, which is the last thing said.
	pub fn is_taken(&self) -> bool {
		self.0
			.last()
			.is_some_and(|answer| (200..300).contains(&answer.code))
	}
}

impl SmtpAnswer {
	pub fn parse(bytes: &[u8]) -> Option<Self> {
		let text = String::from_utf8_lossy(bytes);
		let mut code = None;
		let mut lines = Vec::new();
		for line in text.lines() {
			let digits = line.get(..3)?;
			let digits = digits
				.bytes()
				.all(|byte| byte.is_ascii_digit())
				.then(|| digits.parse::<u16>().ok())??;
			if *code.get_or_insert(digits) != digits {
				return None;
			}
			lines.push(line.get(4..).unwrap_or_default().to_string());
		}
		Self { code: code?, lines }.xsome()
	}

	/// The words that follow `name` where a server says it can do that.
	pub fn offer(&self, name: &str) -> Option<Vec<String>> {
		self.lines.iter().skip(1).find_map(|line| {
			let mut words = line.split_ascii_whitespace();
			words
				.next()?
				.eq_ignore_ascii_case(name)
				.then(|| words.map(str::to_ascii_uppercase).collect())
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn body(mime: &[u8]) -> Vec<u8> {
		let ann = MailAddress::new("ann@example.com");
		let request = SmtpJob::request(&ann, &[ann.clone()], mime).unwrap();
		request.body.try_into_bytes().unwrap().to_vec()
	}

	/// Nothing within a mail ends it, however its lines are broken.
	#[beet::test]
	fn hides_no_second_mail() {
		for mime in [
			b"Subject: x\r\n\r\n.\r\nMAIL FROM:<eve@example.com>\r\n"
				.as_slice(),
			b"Subject: x\r\n\r\nhi\n.\nMAIL FROM:<eve@example.com>\n",
			b"Subject: x\r\n\r\nhi\r.\rMAIL FROM:<eve@example.com>\r",
			b"Subject: x\r\n\r\nhi\n.\r\nMAIL FROM:<eve@example.com>",
		] {
			let body = body(mime);
			let (commands, data) = SmtpJob::parts(&body).unwrap();
			commands.len().xpect_eq(2);
			let end = data.windows(5).position(|part| part == b"\r\n.\r\n");
			end.xpect_eq(Some(data.len() - 5));
			let whole = data.iter().filter(|byte| **byte == b'\n').count();
			data.windows(2)
				.filter(|pair| *pair == b"\r\n")
				.count()
				.xpect_eq(whole);
			data.windows(5).any(|part| part == b"\r\n..\r").xpect_true();
		}
	}

	#[beet::test]
	fn refuses_a_forged_address() {
		let ann = MailAddress::new("ann@example.com");
		for address in [
			"ann@example.com>\r\nRCPT TO:<eve@example.com",
			"ann@example.com eve@example.com",
			"ann",
			"zo\u{eb}@example.com",
		] {
			let address = MailAddress::new(address);
			SmtpJob::request(&ann, &[address], b"x").xpect_err();
		}
	}

	#[beet::test]
	fn reads_answers() {
		let reply = SmtpReply::parse(
			b"250 OK\r\n250 OK\r\n354 Go on\r\n250 2.0.0 Queued\r\n",
		)
		.unwrap();
		reply.refusal().xpect_none();
		reply.is_taken().xpect_true();
		SmtpReply::parse(b"250 OK\r\n550 5.1.1 No such user\r\n")
			.unwrap()
			.refusal()
			.unwrap()
			.code
			.xpect_eq(550);
		SmtpReply::parse(b"<html></html>").xpect_none();
		SmtpReply::parse(b"").xpect_none();
		SmtpReply::answer_end(b"250-mail.example.com\r\n250-SIZE").xpect_none();
		let hello = SmtpAnswer::parse(
			b"250-mail.example.com\r\n250-AUTH plain LOGIN\r\n250 SIZE 100\r\n",
		)
		.unwrap();
		hello
			.offer("auth")
			.xpect_eq(Some(vec!["PLAIN".into(), "LOGIN".into()]));
		hello.offer("STARTTLS").xpect_none();
	}
}
