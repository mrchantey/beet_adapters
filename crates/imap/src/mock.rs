//! A mail server written from the RFCs, and the suites run over it.
use crate::command::*;
use crate::mail::*;
use crate::prelude::*;
use crate::reply::*;
use crate::submission::*;
use crate::transport::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailAddress;
use std::sync::Arc;
use std::sync::Mutex;

/// Which server is stood in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MockKind {
	/// The whole of [RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html),
	/// with a folder of all mail and previews.
	Full,
	/// [RFC 3501](https://www.rfc-editor.org/rfc/rfc3501.html) and no more, as
	/// some hosts still run, with no server to send by.
	Bare,
}

#[derive(Clone)]
struct ImapMock {
	kind: MockKind,
	/// Whether what is sent is put in Sent by the server.
	keeps_sent: bool,
	/// Whether it offers [RFC 6154](https://www.rfc-editor.org/rfc/rfc6154.html),
	/// which the second version of IMAP4 does not require.
	special_use: bool,
	state: Arc<Mutex<MockMailbox>>,
}

#[derive(Default)]
struct MockMailbox {
	folders: Vec<MockFolder>,
	/// What was handed in to be sent.
	sent: Vec<MockSent>,
	/// The user and mechanism each request signed in by.
	logins: Vec<(String, &'static str)>,
}

struct MockFolder {
	name: &'static str,
	attributes: &'static str,
	validity: u32,
	next: u32,
	mails: Vec<MockMail>,
}

#[derive(Clone)]
struct MockMail {
	uid: u32,
	flags: Vec<String>,
	received: Timestamp,
	mime: Vec<u8>,
}

struct MockSent {
	from: String,
	to: Vec<String>,
	mime: String,
}

/// What a command is refused with, its code included.
type Refused = (&'static str, &'static str);

const BAD: Refused = ("BAD", "Error in IMAP command");

impl MockFolder {
	fn add(&mut self, mime: &[u8], flags: &[&str], received: Timestamp) -> u32 {
		let uid = self.next;
		self.next += 1;
		self.mails.push(MockMail {
			uid,
			flags: flags.iter().map(ToString::to_string).collect(),
			received,
			mime: mime.to_vec(),
		});
		uid
	}
}

impl MockMail {
	/// The lines of this header, without its name.
	fn header(&self, name: &str) -> Option<String> {
		let mime = String::from_utf8_lossy(&self.mime);
		let head = mime.split("\r\n\r\n").next()?.replace("\r\n ", " ");
		head.replace("\r\n\t", " ").split("\r\n").find_map(|line| {
			let (held, value) = line.split_once(':')?;
			held.eq_ignore_ascii_case(name)
				.then(|| value.trim().to_string())
		})
	}

	fn has(&self, flag: &str) -> bool {
		self.flags
			.iter()
			.any(|held| held.eq_ignore_ascii_case(flag))
	}
}

impl ImapMock {
	const ADDRESS: &'static str = "ann@example.com";
	const PASSWORD: &'static str = "correct horse";
	/// 2024-03-01T12:00:00Z
	const NOON: i64 = 1_709_294_400;
	/// More than two pages.
	const MAILS: usize = 2 * ImapMail::PAGE + 5;

	fn new(kind: MockKind) -> Self {
		let folder = |validity, (name, attributes)| MockFolder {
			name,
			attributes,
			validity,
			next: 1,
			mails: Vec::new(),
		};
		let names: &[(&str, &str)] = match kind {
			MockKind::Full => &[
				("Archive", "\\HasNoChildren \\Archive"),
				("All Mail", "\\HasNoChildren \\All"),
				("Garden", "\\HasChildren \\Noselect"),
				("Garden/Beds &- Paths", "\\HasNoChildren"),
				("INBOX", "\\HasNoChildren"),
				("Entw&APw-rfe", "\\HasNoChildren \\Drafts"),
				("Papierkorb", "\\HasNoChildren \\Trash"),
				("Gesendet", "\\HasNoChildren \\Sent"),
				("Spam", "\\HasNoChildren \\Junk"),
			],
			MockKind::Bare => &[
				("INBOX", ""),
				("INBOX.Drafts", ""),
				("INBOX.Garden", ""),
				("INBOX.Sent Items", ""),
				("INBOX.Trash", ""),
			],
		};
		let mut mailbox = MockMailbox {
			folders: names
				.iter()
				.enumerate()
				.map(|(index, name)| folder(700 + index as u32, *name))
				.collect(),
			..default()
		};
		let inbox = mailbox.folder("INBOX").unwrap();
		inbox.next = 40;
		for index in 0..Self::MAILS {
			let mut mime = format!(
				"Received: from mail.example.com\r\nMessage-ID: \
				 <{index}@example.com>\r\nDate: Fri, 01 Mar 2024 12:00:00 \
				 +0000\r\nFrom: Wren Ash <wren@example.com>\r\nTo: Ann \
				 Ash\r\n <ann@example.com>\r\nSubject: Bed {index}\r\n"
			);
			if index == 4 {
				mime.push_str("References: <0@example.com>\r\n");
			}
			mime.push_str("\r\nWater it.\r\n");
			let flags: &[&str] = match index {
				0 | 7 => &["\\Seen"],
				3 => &["\\Seen", "\\Flagged"],
				_ => &[],
			};
			// brought in out of order, two of them at once
			let minute = match index {
				1 => 2,
				2 => 1,
				9 => 8,
				index => index,
			};
			inbox.add(mime.as_bytes(), flags, Self::minute(minute));
		}
		// marked and not cleared away, which is gone
		inbox.add(b"Subject: Gone\r\n\r\n", &["\\Deleted"], Self::minute(1));
		Self {
			kind,
			keeps_sent: false,
			special_use: false,
			state: Arc::new(Mutex::new(mailbox)),
		}
	}

	fn minute(minute: usize) -> Timestamp {
		Timestamp::from_secs(Self::NOON + 60 * minute as i64)
	}

	fn transport(&self) -> MockTransport {
		MockTransport::new(self.clone())
			.with_secret("HOME_MAIL", Self::PASSWORD)
	}

	fn ids(&self) -> MailMockIds {
		let mut state = self.state.lock().unwrap();
		let inbox = state.folder("INBOX").unwrap();
		let mut mails = inbox
			.mails
			.iter()
			.filter(|mail| !mail.has("\\Deleted"))
			.collect::<Vec<_>>();
		let id = |mail: &MockMail| {
			MailId::parse(&format!("{}.{}.INBOX", inbox.validity, mail.uid))
				.unwrap()
		};
		let of_thread = vec![id(mails[0]), id(mails[4])];
		mails.sort_by_key(|mail| core::cmp::Reverse((mail.received, mail.uid)));
		MailMockIds {
			inbox: mails.into_iter().map(id).collect(),
			received: TimeRange::new(Self::minute(2), Self::minute(5)).unwrap(),
			folder: FolderId::parse(match self.kind {
				MockKind::Full => "Garden=2FBeds=20=26-=20Paths",
				MockKind::Bare => "INBOX.Garden",
			})
			.unwrap(),
			thread: MailThreadId::parse("0=40example.com").unwrap(),
			of_thread,
			address: MailAddress {
				name: Some("Ann Ash".into()),
				address: Self::ADDRESS.into(),
			},
		}
	}

	/// The capabilities named by
	/// [RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-7.2.2),
	/// what its second version requires being named by none of its own.
	fn capabilities(&self) -> &'static str {
		match (self.kind, self.special_use) {
			(MockKind::Full, false) => {
				"IMAP4rev2 AUTH=PLAIN AUTH=XOAUTH2 PREVIEW"
			}
			(MockKind::Full, true) => {
				"IMAP4rev2 AUTH=PLAIN AUTH=XOAUTH2 PREVIEW SPECIAL-USE"
			}
			(MockKind::Bare, _) => "IMAP4rev1",
		}
	}

	// ---- IMAP ----

	fn imap(&self, body: &[u8]) -> Vec<u8> {
		let mut state = self.state.lock().unwrap();
		let mut reply = Vec::new();
		let mut selected = None;
		for (index, command) in
			ImapJob::commands(body).unwrap().iter().enumerate()
		{
			let line = command.concat();
			let tag = ImapJob::tag(&line, index);
			let words = ImapValue::parse_line(&line).unwrap();
			match self.command(&mut state, &mut selected, &words) {
				Ok((untagged, code)) => {
					reply.extend(untagged);
					reply.extend(
						format!("{tag} OK {code}Completed\r\n").as_bytes(),
					);
				}
				Err((word, text)) => {
					// an older server says it in words alone
					let text = match (self.kind, text.split_once("] ")) {
						(MockKind::Bare, Some((_, text))) => text,
						_ => text,
					};
					reply.extend(format!("{tag} {word} {text}\r\n").as_bytes());
					break;
				}
			}
		}
		reply
	}

	/// What is said before a command is answered, and the code it is answered
	/// with.
	fn command(
		&self,
		state: &mut MockMailbox,
		selected: &mut Option<(String, bool)>,
		words: &[ImapValue],
	) -> Result<(Vec<u8>, String), Refused> {
		let is_full = self.kind == MockKind::Full;
		let text = |index: usize| {
			words.get(index).and_then(ImapValue::text).ok_or(BAD)
		};
		let is = |index: usize, word: &str| {
			words.get(index).is_some_and(|held| held.is_word(word))
		};
		let said =
			|untagged: String| Ok((untagged.into_bytes(), String::new()));
		// ---- in no folder ----
		if is(0, "NOOP") && words.len() == 1 {
			return said(String::new());
		}
		if is(0, "CAPABILITY") && words.len() == 1 {
			return said(format!("* CAPABILITY {}\r\n", self.capabilities()));
		}
		// https://www.rfc-editor.org/rfc/rfc9051.html#section-6.3.9
		if is(0, "LIST") {
			let is_whole =
				text(1)?.is_empty() && text(2)? == "*" && words.len() == 3;
			let is_returning = words.len() == 5
				&& is(3, "RETURN")
				&& words[4]
					== ImapValue::List(vec![ImapValue::Atom(
						"SPECIAL-USE".into(),
					)]);
			// an option of RFC 6154's, unknown to a server that does not offer
			// it: https://www.rfc-editor.org/rfc/rfc9051.html#section-9
			if !is_whole && !(self.special_use && is_returning) {
				return Err(BAD);
			}
			return said(
				state
					.folders
					.iter()
					.map(|folder| {
						let separator = if is_full { '/' } else { '.' };
						format!(
							"* LIST ({}) \"{separator}\" \"{}\"\r\n",
							folder.attributes, folder.name
						)
					})
					.collect(),
			);
		}
		if (is(0, "SELECT") || is(0, "EXAMINE")) && words.len() == 2 {
			let name = text(1)?;
			let folder = state.folder(&name)?;
			// https://www.rfc-editor.org/rfc/rfc9051.html#section-6.3.2
			let untagged = format!(
				"* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n* \
				 {} EXISTS\r\n* OK [UIDVALIDITY {}] UIDs valid\r\n* OK \
				 [UIDNEXT {}] Predicted next UID\r\n",
				folder.mails.len(),
				folder.validity,
				folder.next
			);
			*selected = Some((name, is(0, "SELECT")));
			return said(untagged);
		}
		// https://www.rfc-editor.org/rfc/rfc9051.html#section-6.3.12
		if is(0, "APPEND") && words.len() == 4 {
			let ImapValue::List(flags) = &words[2] else {
				return Err(BAD);
			};
			let ImapValue::Text(mime) = &words[3] else {
				return Err(BAD);
			};
			let flags =
				flags.iter().filter_map(ImapValue::text).collect::<Vec<_>>();
			let flags = flags.iter().map(String::as_str).collect::<Vec<_>>();
			let folder = state.folder(&text(1)?)?;
			let uid = folder.add(mime, &flags, Timestamp::now());
			return Ok((Vec::new(), match is_full {
				true => format!("[APPENDUID {} {uid}] ", folder.validity),
				false => String::new(),
			}));
		}
		// ---- in the folder selected ----
		let (name, is_writable) =
			selected.clone().ok_or(("BAD", "No mailbox selected"))?;
		if is(0, "IDLE") && is_full {
			return said("* 4 EXISTS\r\n".into());
		}
		if !is(0, "UID") {
			return Err(BAD);
		}
		if is(1, "SEARCH") {
			let folder = state.folder(&name)?;
			let mut found = Vec::new();
			for mail in &folder.mails {
				let mut keys = &words[2..];
				let mut is_found = true;
				if keys.first().is_some_and(|key| key.is_word("CHARSET")) {
					keys = &keys[2..];
				}
				while !keys.is_empty() {
					is_found &= Self::matches(&mut keys, mail, folder.next)?;
				}
				if is_found {
					found.push(mail.uid);
				}
			}
			// https://www.rfc-editor.org/rfc/rfc9051.html#section-7.3.4
			return said(match (is_full, found.is_empty()) {
				(true, true) => "* ESEARCH (TAG \"uid1\") UID\r\n".into(),
				(true, false) => format!(
					"* ESEARCH (TAG \"uid1\") UID ALL {}\r\n",
					UidSet::new(found)
				),
				(false, _) => format!(
					"* SEARCH{}\r\n",
					found
						.iter()
						.map(|uid| format!(" {uid}"))
						.collect::<String>()
				),
			});
		}
		let uids = UidSet::parse(&text(2)?).ok_or(BAD)?;
		if is(1, "FETCH") && words.len() == 4 {
			let ImapValue::List(items) = &words[3] else {
				return Err(BAD);
			};
			// something another program did, which nobody asked about
			let mut untagged = b"* 1 FETCH (FLAGS (\\Seen))\r\n".to_vec();
			for (index, mail) in state.folder(&name)?.mails.iter().enumerate() {
				if uids.contains(mail.uid) {
					untagged.extend(
						format!("* {} FETCH (", index + 1).into_bytes(),
					);
					untagged.extend(self.items(mail, items)?);
					untagged.extend(b")\r\n");
				}
			}
			return Ok((untagged, String::new()));
		}
		if !is_writable {
			return Err(("NO", "[READ-ONLY] The mailbox is read only"));
		}
		if is(1, "STORE") && words.len() == 5 {
			let ImapValue::List(flags) = &words[4] else {
				return Err(BAD);
			};
			let is_added = match () {
				_ if is(3, "+FLAGS.SILENT") => true,
				_ if is(3, "-FLAGS.SILENT") => false,
				_ => return Err(BAD),
			};
			for mail in &mut state.folder(&name)?.mails {
				if !uids.contains(mail.uid) {
					continue;
				}
				for flag in flags.iter().filter_map(ImapValue::text) {
					mail.flags.retain(|held| !held.eq_ignore_ascii_case(&flag));
					if is_added {
						mail.flags.push(flag);
					}
				}
			}
			return said(String::new());
		}
		if is(1, "EXPUNGE") && words.len() == 3 && is_full {
			state.folder(&name)?.mails.retain(|mail| {
				!(uids.contains(mail.uid) && mail.has("\\Deleted"))
			});
			return said(String::new());
		}
		// https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.8, and its
		// code from #section-7.1
		let is_move = is(1, "MOVE") && is_full;
		if (is_move || is(1, "COPY")) && words.len() == 4 {
			let to = text(3)?;
			state.folder(&to)?;
			let from = state.folder(&name)?;
			let mails = from
				.mails
				.iter()
				.filter(|mail| uids.contains(mail.uid))
				.cloned()
				.collect::<Vec<_>>();
			if is_move {
				from.mails.retain(|mail| !uids.contains(mail.uid));
			}
			let to = state.folder(&to)?;
			let mut code = String::new();
			for mail in mails {
				let flags =
					mail.flags.iter().map(String::as_str).collect::<Vec<_>>();
				let uid = to.add(&mail.mime, &flags, mail.received);
				code = format!("[COPYUID {} {} {uid}] ", to.validity, mail.uid);
			}
			return match (is_full, is_move) {
				// a move says so before it is answered
				(true, true) if !code.is_empty() => {
					said(format!("* OK {code}Moved\r\n* 1 EXPUNGE\r\n"))
				}
				(true, false) => Ok((Vec::new(), code)),
				_ => said(String::new()),
			};
		}
		Err(BAD)
	}

	/// Whether `mail` meets the first of `keys`, which is taken off them
	/// ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-6.4.4)).
	fn matches(
		keys: &mut &[ImapValue],
		mail: &MockMail,
		next: u32,
	) -> Result<bool, Refused> {
		let mut take = || {
			let (first, rest) = keys.split_first().ok_or(BAD)?;
			*keys = rest;
			first.text().ok_or(BAD)
		};
		let key = take()?.to_ascii_uppercase();
		let holds = |text: Option<String>, word: &str| {
			text.is_some_and(|text| {
				text.to_lowercase().contains(&word.to_lowercase())
			})
		};
		let day = |text: &str| -> Result<Date, Refused> {
			let mut parts = text.split('-');
			let mut part = || parts.next().ok_or(BAD);
			let (day, month, year) = (part()?, part()?, part()?);
			let month =
				MONTHS.iter().position(|known| *known == month).ok_or(BAD)?;
			Date::parse(&format!("{year}-{:02}-{day:0>2}", month + 1))
				.map_err(|_| BAD)
		};
		let received = Date::from(mail.received);
		match key.as_str() {
			"UNDELETED" => !mail.has("\\Deleted"),
			"UNSEEN" => !mail.has("\\Seen"),
			"SINCE" => received >= day(&take()?)?,
			"BEFORE" => received < day(&take()?)?,
			"FROM" | "TO" | "SUBJECT" => holds(mail.header(&key), &take()?),
			"TEXT" => holds(
				String::from_utf8_lossy(&mail.mime).into_owned().into(),
				&take()?,
			),
			"HEADER" => {
				let name = take()?;
				holds(mail.header(&name), &take()?)
			}
			"UID" => {
				let set = take()?.replace('*', &(next - 1).to_string());
				UidSet::parse(&set).ok_or(BAD)?.contains(mail.uid)
			}
			"OR" => {
				let left = Self::matches(keys, mail, next)?;
				let right = Self::matches(keys, mail, next)?;
				left || right
			}
			_ => return Err(BAD),
		}
		.xmap(Ok)
	}

	/// What a `FETCH` says of `mail`
	/// ([RFC 9051](https://www.rfc-editor.org/rfc/rfc9051.html#section-7.5.2)).
	fn items(
		&self,
		mail: &MockMail,
		items: &[ImapValue],
	) -> Result<Vec<u8>, Refused> {
		let literal = |name: &str, text: &[u8]| {
			[format!("{name} {{{}}}\r\n", text.len()).as_bytes(), text].concat()
		};
		let mut said = Vec::<Vec<u8>>::new();
		let mut items = items.iter().peekable();
		while let Some(item) = items.next() {
			let item = item.text().ok_or(BAD)?;
			said.push(match item.as_str() {
				"UID" => format!("UID {}", mail.uid).into_bytes(),
				"FLAGS" => {
					format!("FLAGS ({})", mail.flags.join(" ")).into_bytes()
				}
				"INTERNALDATE" => Self::internal_date(mail).into_bytes(),
				// https://www.rfc-editor.org/rfc/rfc8970.html#section-3
				"PREVIEW" if self.kind == MockKind::Full => {
					items.next();
					match mail.uid % 2 {
						0 => b"PREVIEW \"Water \\\"it\\\".\"".to_vec(),
						_ => b"PREVIEW NIL".to_vec(),
					}
				}
				// without `.PEEK` it would be marked as read
				"BODY.PEEK[]" => literal("BODY[]", &mail.mime),
				item => {
					let fields = item
						.strip_prefix("BODY.PEEK[HEADER.FIELDS (")
						.and_then(|fields| fields.strip_suffix(")]"))
						.ok_or(BAD)?;
					let mut head = fields
						.split(' ')
						.filter_map(|name| {
							let value = mail.header(name)?;
							Some(format!("{name}: {value}\r\n"))
						})
						.collect::<String>();
					head.push_str("\r\n");
					literal(
						&format!("BODY[HEADER.FIELDS ({fields})]"),
						head.as_bytes(),
					)
				}
			});
		}
		said.join(b" ".as_slice()).xmap(Ok)
	}

	/// As a server far from Greenwich writes it.
	fn internal_date(mail: &MockMail) -> String {
		let there = mail.received + Duration::from_secs(10 * 60 * 60);
		let (year, month, day) = Date::from(there).civil();
		let time = there.format_iso8601_secs();
		let time = time.split_once('T').unwrap().1.trim_end_matches('Z');
		format!(
			"INTERNALDATE \"{day:>2}-{}-{year} {time} +1000\"",
			MONTHS[month as usize - 1]
		)
	}

	// ---- SMTP ----

	/// ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html#appendix-D.1)).
	fn smtp(&self, body: &[u8]) -> Vec<u8> {
		let (envelope, data) = SmtpJob::parts(body).unwrap();
		let address = |line: &[u8]| {
			let line = String::from_utf8_lossy(line).into_owned();
			let (_, rest) = line.split_once('<').unwrap();
			rest.split_once('>').unwrap().0.to_string()
		};
		let mut reply = Vec::new();
		let mut to = Vec::new();
		for line in &envelope[1..] {
			let address = address(line);
			if address.starts_with("nobody@") {
				reply.extend(b"550 5.1.1 No such user here\r\n");
				return [b"250 OK\r\n".to_vec(), reply].concat();
			}
			reply.extend(b"250 OK\r\n");
			to.push(address);
		}
		// what its dots hid
		let mime = String::from_utf8(data.to_vec())
			.unwrap()
			.strip_suffix("\r\n.\r\n")
			.unwrap()
			.replace("\r\n..", "\r\n.");
		let mut state = self.state.lock().unwrap();
		if self.keeps_sent {
			state.role("Sent").add(
				mime.as_bytes(),
				&["\\Seen"],
				Timestamp::now(),
			);
		}
		state.sent.push(MockSent {
			from: address(envelope[0]),
			to,
			mime,
		});
		[
			b"250 OK\r\n".to_vec(),
			reply,
			b"354 End data with <CR><LF>.<CR><LF>\r\n".to_vec(),
			b"250 2.0.0 OK queued\r\n".to_vec(),
		]
		.concat()
	}
}

impl MockMailbox {
	fn folder(&mut self, name: &str) -> Result<&mut MockFolder, Refused> {
		self.folders
			.iter_mut()
			.find(|folder| {
				folder.name == name && !folder.attributes.contains("Noselect")
			})
			.ok_or(("NO", "[NONEXISTENT] Mailbox does not exist"))
	}

	/// The folder said to be for this, or called it.
	fn role(&mut self, role: &str) -> &mut MockFolder {
		self.folders
			.iter_mut()
			.find(|folder| {
				folder.attributes.contains(&format!("\\{role}"))
					|| folder.name.contains(role)
			})
			.unwrap()
	}
}

impl VendorMock for ImapMock {
	fn install(&self, app: &mut App) {
		app.add_plugins(ImapPlugin);
		app.add_plugins(beet_adapters_google::prelude::GooglePlugin);
	}

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let protocol = parts.url().path().join("/");
			if parts.url().host() == Some("www.googleapis.com") {
				// https://www.googleapis.com/discovery/v1/apis/oauth2/v2/rest
				return Response::with_json(&serde_json::json!({
					"id": "1", "email": Self::ADDRESS,
				}));
			}
			let login = MailLogin::of(&parts)?;
			let mechanism = login.mechanism();
			let user = match login {
				MailLogin::Password { user, password } => {
					password.xpect_eq(Self::PASSWORD);
					user
				}
				MailLogin::Token { user, .. } => user,
			};
			this.state.lock().unwrap().logins.push((user, mechanism));
			match protocol.as_str() {
				"imap" => wire_reply(this.imap(&body)),
				"smtp" => wire_reply(this.smtp(&body)),
				_ => bevybail!("no mail server is at `{}`", parts.url()),
			}
			.xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		if request.url().path().join("/") == "smtp" {
			// https://www.rfc-editor.org/rfc/rfc4954.html#section-6
			return match refusal {
				MockRefusal::LapsedToken => {
					"535 5.7.8 Authentication credentials invalid\r\n"
				}
				MockRefusal::Throttled { .. } | MockRefusal::Unavailable => {
					"421 4.3.2 Try again later\r\n"
				}
				_ => return None,
			}
			.xmap(wire_reply)
			.xsome();
		}
		let body = request.body.try_clone()?.try_into_bytes()?;
		let tag = ImapJob::tag(&body, 0);
		let opens = tag.starts_with("select") || tag.starts_with("examine");
		// https://www.rfc-editor.org/rfc/rfc5530.html#section-3
		let text = match refusal {
			MockRefusal::LapsedToken => {
				"authenticate2 NO [AUTHENTICATIONFAILED] Authentication \
				 failed\r\n"
					.into()
			}
			MockRefusal::NotFound if opens && self.kind == MockKind::Bare => {
				format!("{tag} NO Mailbox does not exist\r\n")
			}
			MockRefusal::NotFound if opens => {
				format!("{tag} NO [NONEXISTENT] No such mailbox\r\n")
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				format!("{tag} NO [NOPERM] Access denied\r\n")
			}
			MockRefusal::Throttled { .. } => {
				format!("{tag} NO [INUSE] Mailbox in use\r\n")
			}
			MockRefusal::QuotaSpent => {
				format!("{tag} NO [OVERQUOTA] Over quota\r\n")
			}
			MockRefusal::Unavailable => {
				format!("{tag} NO [UNAVAILABLE] Backend is down\r\n")
			}
			MockRefusal::NotFound | MockRefusal::CursorExpired => return None,
		};
		wire_reply(text).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state.lock().unwrap();
		let inbox = state.folder("INBOX").unwrap();
		match event {
			MockEvent::Arrives { .. } => {
				inbox.add(
					b"From: robin@example.com\r\nSubject: Another\r\n\r\nHi.\r\n",
					&[],
					Timestamp::now(),
				);
			}
			MockEvent::Changes { .. } => {
				inbox.mails[0].flags = vec!["\\Flagged".into()];
			}
			MockEvent::Vanishes { .. } => {
				inbox.mails.remove(0);
			}
		}
	}
}

/// Run `test` with a mailbox and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &ImapMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) -> Result
where
	Fut: 'static + Future<Output = Result>,
{
	let smtp = match mock.kind {
		MockKind::Full => r#"smtp="smtp.example.com""#,
		MockKind::Bare => "",
	};
	let scene = format!(
		r#"
<ImapAccount bx:ref="home" name="home" secret="HOME_MAIL"
	user="ann@example.com" host="imap.example.com" {smtp}/>
<Router>
	<Imap account=$entity:home {tag}/>
</Router>
"#
	);
	mock.transport().run(&scene, test).await
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	for (kind, keeps_sent) in [
		(MockKind::Full, false),
		(MockKind::Full, true),
		(MockKind::Bare, false),
	] {
		let mock = ImapMock {
			keeps_sent,
			..ImapMock::new(kind)
		};
		let ids = mock.ids();
		with_scene(&mock, "", move |scene| async move {
			let mail = scene.handle::<MailClient>().await?;
			mail.supports(MailAbility::Send)
				.xpect_eq(kind == MockKind::Full);
			MailClient::run(mail, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
	}
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	for kind in [MockKind::Full, MockKind::Bare] {
		with_scene(
			&ImapMock::new(kind),
			r#"watch=["mail"]"#,
			|scene| async move {
				let feed = scene.feed("mail").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			},
		)
		.await
		.unwrap();
	}
}

/// What comes into the folder and what leaves it, and no mark, and every mail
/// listed again where the folder is numbered anew.
#[beet::test]
async fn tells_what_arrives_and_leaves() {
	let mock = ImapMock::new(MockKind::Full);
	let state = mock.state.clone();
	with_scene(&mock, r#"watch=["mail"]"#, |scene| async move {
		let feed = scene.feed("mail").await?;
		let landed = async || feed.pass().await.map(|state| state.landed);
		let happen = |event: fn(SmolStr) -> MockEvent| {
			scene.mock.happen(event("mail".into()))
		};
		landed().await?.xpect_eq(0);
		happen(|resource| MockEvent::Changes { resource });
		landed().await?.xpect_eq(0);
		happen(|resource| MockEvent::Arrives { resource });
		happen(|resource| MockEvent::Vanishes { resource });
		landed().await?.xpect_eq(2);
		let count = {
			let mut state = state.lock().unwrap();
			let inbox = state.folder("INBOX").unwrap();
			inbox.validity += 1;
			// one of them is marked as gone, and that all were listed is told
			inbox.mails.len() as u64
		};
		landed().await?.xpect_eq(2 + count);
		OK
	})
	.await
	.unwrap();
}

/// A server that cannot say when a mail comes is asked as often as the tag has
/// it.
#[beet::test]
async fn asks_as_often_as_told() {
	let tag = r#"watch=["mail"] every="10ms""#;
	with_scene(&ImapMock::new(MockKind::Bare), tag, |scene| async move {
		let feed = scene.feed("mail").await?;
		feed.pass().await?;
		async_ext::timeout(Duration::from_secs(2), feed.wait()).await?
	})
	.await
	.unwrap();
}

fn letter(to: &str) -> OutgoingMail {
	OutgoingMail {
		from: MailAddress::new(ImapMock::ADDRESS),
		to: vec![MailAddress::new(to)],
		cc: Vec::new(),
		bcc: vec![MailAddress::new("finch@example.com")],
		subject: "Seeds".into(),
		text: ".\r\nAny left?".into(),
		html: None,
		attachments: Vec::new(),
		reply: None,
	}
}

/// Whoever is told unseen is sent to and named to nobody else, and no mail is
/// sent to some of those it is for.
#[beet::test]
async fn sends_to_all_or_none() {
	let mock = ImapMock::new(MockKind::Full);
	let state = mock.state.clone();
	with_scene(&mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		mail.send(letter("robin@example.com"), CallToken::mint())
			.await?;
		mail.send(letter("nobody@example.com"), CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("No such user here");
		let mut state = state.lock().unwrap();
		state.sent.len().xpect_eq(1);
		let sent = &state.sent[0];
		sent.from.as_str().xpect_eq(ImapMock::ADDRESS);
		sent.to
			.clone()
			.xpect_eq(vec!["robin@example.com", "finch@example.com"]);
		sent.mime.as_str().xnot().xpect_contains("finch");
		let kept = state.role("Sent").mails.clone();
		kept.len().xpect_eq(1);
		kept[0]
			.header("bcc")
			.unwrap()
			.xpect_contains("finch@example.com");
		OK
	})
	.await
	.unwrap();
}

/// A draft is written anew by whichever program changes it, and is sent as it
/// then stands.
#[beet::test]
async fn sends_a_draft_changed_elsewhere() {
	let mock = ImapMock::new(MockKind::Full);
	let state = mock.state.clone();
	with_scene(&mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let draft = mail
			.create_draft(letter("robin@example.com"), CallToken::mint())
			.await?;
		{
			let mut state = state.lock().unwrap();
			let drafts = state.role("Drafts");
			let old = drafts.mails.remove(0);
			let mime = String::from_utf8(old.mime.clone()).unwrap();
			let mime = mime.replace("Any left?", "None left.");
			drafts.add(mime.as_bytes(), &["\\Draft"], old.received);
		}
		mail.send_draft(draft.clone(), CallToken::mint()).await?;
		{
			let mut state = state.lock().unwrap();
			state.sent[0].mime.as_str().xpect_contains("None left.");
			state.sent[0].mime.as_str().xnot().xpect_contains("finch");
			state.role("Drafts").mails.len().xpect_eq(0);
			state.role("Sent").mails[0]
				.header("bcc")
				.unwrap()
				.xpect_contains("finch@example.com");
		}
		// and once
		mail.send_draft(draft, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Drafts holds no");
		OK
	})
	.await
	.unwrap();
}

/// A mail in a folder and in the one of everything is told of once, where it
/// is kept, and one in no other folder all the same.
#[beet::test]
async fn tells_of_a_mail_once() {
	let mock = ImapMock::new(MockKind::Full);
	{
		let mut state = mock.state.lock().unwrap();
		let inbox = state.folder("INBOX").unwrap().mails.clone();
		let all = state.folder("All Mail").unwrap();
		for mail in &inbox[..5] {
			all.add(&mail.mime, &[], mail.received);
		}
		all.add(
			b"Message-ID: <alone@example.com>\r\nSubject: Bed alone\r\n\r\n",
			&[],
			ImapMock::minute(500),
		);
	}
	with_scene(&mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let found = mail
			.list(
				MailSearch {
					folder: None,
					subject: Some("Bed".into()),
					received: Some(TimeRange::new(
						ImapMock::minute(0),
						ImapMock::minute(3),
					)?),
					..default()
				},
				None,
			)
			.await?;
		found
			.items
			.iter()
			.map(|mail| mail.state.folders[0].to_string())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["INBOX", "INBOX", "INBOX"]);
		let alone = mail
			.list(
				MailSearch {
					folder: None,
					subject: Some("alone".into()),
					..default()
				},
				None,
			)
			.await?;
		alone.items.len().xpect_eq(1);
		alone.items[0].state.folders[0]
			.to_string()
			.xpect_eq("All=20Mail");
		OK
	})
	.await
	.unwrap();
}

/// A server is asked what its folders are for only where it offers to say, the
/// second version of IMAP4 not requiring it to.
#[beet::test]
async fn asks_what_folders_are_for_where_offered() {
	for special_use in [false, true] {
		let mock = ImapMock {
			special_use,
			..ImapMock::new(MockKind::Full)
		};
		with_scene(&mock, "", |scene| async move {
			let mail = scene.handle::<MailClient>().await?;
			mail.folders()
				.await?
				.iter()
				.any(|folder| folder.role == Some(FolderRole::Sent))
				.xpect_true();
			OK
		})
		.await
		.unwrap();
	}
}

/// A copy of a sent draft names everybody told unseen on lines no longer than
/// a mail's may be.
#[beet::test]
async fn keeps_hidden_names_folded() {
	let mock = ImapMock::new(MockKind::Full);
	let state = mock.state.clone();
	with_scene(&mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let mut many = letter("robin@example.com");
		many.bcc = (0..60)
			.map(|index| MailAddress::new(format!("finch{index}@example.com")))
			.collect();
		let draft = mail.create_draft(many, CallToken::mint()).await?;
		mail.send_draft(draft, CallToken::mint()).await?;
		let mut state = state.lock().unwrap();
		let kept = state.role("Sent").mails[0].clone();
		// https://www.rfc-editor.org/rfc/rfc5322.html#section-2.1.1
		String::from_utf8_lossy(&kept.mime)
			.split("\r\n")
			.all(|line| line.len() <= 998)
			.xpect_true();
		kept.header("bcc")
			.unwrap()
			.xpect_contains("finch59@example.com");
		OK
	})
	.await
	.unwrap();
}

/// A Google account signs in by its token, naming whose it is, and Gmail keeps
/// what is sent by itself.
#[beet::test]
async fn takes_a_google_account() {
	let mock = ImapMock {
		keeps_sent: true,
		..ImapMock::new(MockKind::Full)
	};
	let state = mock.state.clone();
	let scene = r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<Imap account=$entity:office verbs=["mail"]/>
</Router>
"#;
	mock.transport()
		.run(scene, |scene| async move {
			let mail = scene.handle::<MailClient>().await?;
			mail.list(default(), None).await?.items.len().xpect_eq(50);
			mail.send(letter("robin@example.com"), CallToken::mint())
				.await?;
			let mut state = state.lock().unwrap();
			state
				.logins
				.iter()
				.all(|login| *login == (ImapMock::ADDRESS.into(), "XOAUTH2"))
				.xpect_true();
			state.role("Sent").mails.len().xpect_eq(1);
			OK
		})
		.await
		.unwrap();
}

/// Text is found whatever letters it is in, and ends no command.
#[beet::test]
async fn searches_for_any_text() {
	let mock = ImapMock::new(MockKind::Bare);
	mock.state.lock().unwrap().folder("INBOX").unwrap().add(
		"Subject: x\r\n\r\nThe caf\u{e9} is \"open\"\r\n".as_bytes(),
		&[],
		ImapMock::minute(900),
	);
	with_scene(&mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		for (text, count) in
			[("caf\u{e9} is \"open\"", 1), ("x\r\nDELETE INBOX", 0)]
		{
			mail.list(
				MailSearch {
					text: Some(text.into()),
					..default()
				},
				None,
			)
			.await?
			.items
			.len()
			.xpect_eq(count);
		}
		OK
	})
	.await
	.unwrap();
}
