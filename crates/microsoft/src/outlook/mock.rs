//! [`OutlookMock`], Outlook as Graph's documentation has it, and the suites run
//! over it.
use super::files::*;
use super::mail::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One mailbox in memory.
#[derive(Clone)]
struct OutlookMock {
	state: Arc<Mutex<OutlookState>>,
	/// Whether a delta query of one change type is told of marks and removals
	/// too, which the note at
	/// <https://learn.microsoft.com/en-us/graph/api/message-delta#odata-query-parameters>
	/// says of one that filters and nothing says of this.
	is_noisy: bool,
}

/// A message, its fields as
/// <https://learn.microsoft.com/en-us/graph/api/resources/message> has them.
#[derive(Clone)]
struct StoredMail {
	id: String,
	conversation: String,
	folder: String,
	/// Epoch seconds, a time being written to the second.
	received: i64,
	is_read: bool,
	flag: &'static str,
	is_draft: bool,
	mime: String,
	/// The name and bytes of each file put on it after it was made.
	files: Vec<(String, Vec<u8>)>,
}

struct StoredFolder {
	id: String,
	/// What Graph knows it by, `None` for a person's own.
	known: Option<&'static str>,
	name: &'static str,
	parent: Option<String>,
}

/// What a delta query is told.
#[derive(Clone)]
struct FolderEvent {
	folder: String,
	mail: String,
	/// `created`, `updated` or `deleted`.
	kind: &'static str,
}

struct UploadSession {
	mail: String,
	name: String,
	size: usize,
	bytes: Vec<u8>,
}

struct OutlookState {
	folders: Vec<StoredFolder>,
	mails: Vec<StoredMail>,
	events: Vec<FolderEvent>,
	uploads: Vec<UploadSession>,
	subscriptions: Vec<Json>,
	/// Whether there is room for no other large file.
	is_full: bool,
	/// How many ids were made.
	made: usize,
	/// When the last thing happened.
	now: i64,
}

/// A refusal in the body of <https://learn.microsoft.com/en-us/graph/errors>.
struct GraphRefusal {
	status: u16,
	code: &'static str,
	message: &'static str,
}

impl GraphRefusal {
	const fn new(
		status: u16,
		code: &'static str,
		message: &'static str,
	) -> Self {
		Self {
			status,
			code,
			message,
		}
	}

	const NOT_FOUND: Self = Self::new(
		404,
		"ErrorItemNotFound",
		"The specified object was not found in the store.",
	);
	const FULL: Self = Self::new(
		507,
		"ErrorQuotaExceeded",
		"The mailbox has exceeded its quota.",
	);
	const INVALID: Self =
		Self::new(400, "BadRequest", "The request is malformed.");
	/// <https://learn.microsoft.com/en-us/graph/api/user-list-messages#using-filter-and-orderby-in-the-same-query>
	const INEFFICIENT: Self = Self::new(
		400,
		"InefficientFilter",
		"The restriction or sort order is too complex for this operation.",
	);

	fn respond(&self) -> Response {
		Response::with_json(&json!({"error": {
			"code": self.code,
			"message": self.message,
			"innerError": {
				"request-id": "b1b2c3d4-0000-1111-2222-333344445555",
				"date": "2027-01-15T08:00:00",
			},
		}}))
		.unwrap()
		.with_status(StatusCode::new(self.status))
	}
}

/// What a request that is good is answered.
enum Answered {
	Json(u16, Json),
	Mime(String),
	/// Nothing but a status.
	Empty(u16),
}

impl Answered {
	fn respond(self) -> Result<Response> {
		match self {
			Self::Json(status, body) => Response::with_json(&body)?
				.with_status(StatusCode::new(status))
				.xok(),
			Self::Mime(mime) => Response::ok_text(mime).xok(),
			Self::Empty(status) => {
				Response::from_status(StatusCode::new(status)).xok()
			}
		}
	}
}

impl StoredMail {
	fn header(&self, name: &str) -> String {
		let head = self.mime.split("\r\n\r\n").next().unwrap_or_default();
		head.replace("\r\n ", " ")
			.replace("\r\n\t", " ")
			.split("\r\n")
			.filter_map(|line| line.split_once(':'))
			.find(|(known, _)| known.eq_ignore_ascii_case(name))
			.map(|(_, value)| value.trim().to_string())
			.unwrap_or_default()
	}

	/// Whom and what its headers name, each decoded.
	fn summary(&self) -> MailSummary {
		let headers =
			["From", "To", "Subject"].map(|name| (name, self.header(name)));
		MailSummary::from_headers(
			MailState {
				id: MailId::parse(&self.id).unwrap(),
				thread: None,
				folders: Vec::new(),
				received: Timestamp::from_secs(self.received),
				read: self.is_read,
				flagged: false,
			},
			headers.iter().map(|(name, value)| (*name, value.as_str())),
			None,
		)
	}

	/// The words of one written in no parts.
	fn text(&self) -> &str {
		self.mime
			.split_once("\r\n\r\n")
			.map(|(_, text)| text.trim())
			.unwrap_or_default()
	}

	fn time(&self) -> String {
		Timestamp::from_secs(self.received).format_iso8601_secs()
	}

	/// The properties `$select` names, and the id
	/// (<https://learn.microsoft.com/en-us/graph/query-parameters#select-parameter>).
	fn json(&self, select: Option<&str>) -> Json {
		let mail = self.summary();
		let people = |people: &[MailAddress]| {
			people
				.iter()
				.map(|person| {
					json!({"emailAddress": {
						"name": person.name.as_ref().unwrap_or(&person.address),
						"address": person.address,
					}})
				})
				.collect::<Vec<_>>()
		};
		let whole = json!({
			"id": self.id,
			"conversationId": self.conversation,
			"parentFolderId": self.folder,
			"receivedDateTime": self.time(),
			"isRead": self.is_read,
			"isDraft": self.is_draft,
			"flag": {"flagStatus": self.flag},
			"internetMessageId": self.header("Message-ID"),
			"from": people(&mail.from).first(),
			"toRecipients": people(&mail.to),
			"subject": mail.subject,
			"bodyPreview": self.text(),
		});
		let mut json = json!({"@odata.etag": "W/\"CQAAABYA\""});
		for (name, value) in whole.as_object().unwrap() {
			let is_asked = select
				.is_none_or(|select| select.split(',').any(|one| one == name));
			if is_asked || name == "id" {
				json[name] = value.clone();
			}
		}
		json
	}

	/// Whether one condition of a `$filter` holds.
	fn meets(&self, condition: &str) -> Result<bool, GraphRefusal> {
		let mut parts = condition.splitn(3, ' ');
		let (Some(name), Some(operator), Some(value)) =
			(parts.next(), parts.next(), parts.next())
		else {
			return Err(GraphRefusal::INVALID);
		};
		let text = || {
			value
				.strip_prefix('\'')
				.and_then(|value| value.strip_suffix('\''))
				.map(|value| value.replace("''", "'"))
				.ok_or(GraphRefusal::INVALID)
		};
		Ok(match (name, operator) {
			("receivedDateTime", _) => {
				let time = Timestamp::parse_rfc3339(value)
					.ok_or(GraphRefusal::INVALID)?;
				let received = Timestamp::from_secs(self.received);
				match operator {
					"ge" => received >= time,
					"lt" => received < time,
					_ => return Err(GraphRefusal::INVALID),
				}
			}
			("isRead", "eq") => self.is_read.to_string() == value,
			("conversationId", "eq") => self.conversation == text()?,
			("internetMessageId", "eq") => self.header("Message-ID") == text()?,
			_ => return Err(GraphRefusal::INVALID),
		})
	}

	/// Whether one condition of a `$search` finds it, by whole words
	/// (<https://learn.microsoft.com/en-us/graph/search-query-parameter#using-search-on-message-collections>).
	fn is_found(&self, condition: &str) -> bool {
		let words = |text: &str| {
			let words = text
				.to_lowercase()
				.split(|char: char| !char.is_alphanumeric())
				.filter(|word| !word.is_empty())
				.collect::<Vec<_>>()
				.join(" ");
			format!(" {words} ")
		};
		let mail = self.summary();
		let text = self.text();
		let (within, word) = match condition.split_once(":\"") {
			Some(("from", word)) => (self.header("From"), word),
			Some(("to", word)) => (self.header("To"), word),
			Some(("subject", word)) => (mail.subject, word),
			_ => (
				format!("{} {} {text}", self.header("From"), mail.subject),
				condition,
			),
		};
		words(&within).contains(&words(word))
	}
}

impl OutlookState {
	/// Items on a page, however many more are asked for.
	const PAGE: usize = 3;

	fn next_id(&mut self) -> String {
		self.made += 1;
		format!("AAkALgAAAB-{:04}=", self.made)
	}

	fn folder(&self, name: &str) -> Result<&StoredFolder, GraphRefusal> {
		self.folders
			.iter()
			.find(|folder| {
				folder.id == name
					|| folder
						.known
						.is_some_and(|known| known.eq_ignore_ascii_case(name))
			})
			.ok_or(GraphRefusal::NOT_FOUND)
	}

	fn place(&self, id: &str) -> Result<usize, GraphRefusal> {
		self.mails
			.iter()
			.position(|mail| mail.id == id)
			.ok_or(GraphRefusal::NOT_FOUND)
	}

	/// Add a mail to the folder Graph knows by `folder`, joining the
	/// conversation of what it answers.
	fn add(&mut self, mime: String, folder: &str) -> StoredMail {
		self.now += 1;
		let id = self.next_id();
		let folder = self.folder(folder).ok().unwrap().id.clone();
		let mut mail = StoredMail {
			conversation: format!("AAQkAG'{id}"),
			id,
			folder,
			received: self.now,
			is_read: false,
			flag: "notFlagged",
			is_draft: false,
			mime,
			files: Vec::new(),
		};
		let answered = mail.header("In-Reply-To");
		if let Some(known) = self.mails.iter().find(|known| {
			!answered.is_empty() && known.header("Message-ID") == answered
		}) {
			mail.conversation = known.conversation.clone();
		}
		self.tell(&mail, "created");
		self.mails.push(mail.clone());
		mail
	}

	fn tell(&mut self, mail: &StoredMail, kind: &'static str) {
		self.events.push(FolderEvent {
			folder: mail.folder.clone(),
			mail: mail.id.clone(),
			kind,
		});
	}

	fn go(&mut self, place: usize, folder: &str) -> Result<(), GraphRefusal> {
		let folder = self.folder(folder)?.id.clone();
		let mail = self.mails[place].clone();
		self.tell(&mail, "deleted");
		self.mails[place].folder = folder;
		let mail = self.mails[place].clone();
		self.tell(&mail, "created");
		Ok(())
	}

	fn remove(&mut self, place: usize) {
		let mail = self.mails.remove(place);
		self.tell(&mail, "deleted");
	}

	fn folder_json(&self, folder: &StoredFolder) -> Json {
		let children = self
			.folders
			.iter()
			.filter(|child| child.parent.as_ref() == Some(&folder.id))
			.count();
		json!({
			"id": folder.id,
			"displayName": folder.name,
			"childFolderCount": children,
		})
	}

	/// The mail written in a request's base64
	/// (<https://learn.microsoft.com/en-us/graph/outlook-send-mime-message>).
	fn mime(parts: &RequestParts, body: &str) -> Result<String, GraphRefusal> {
		if parts.headers.first_raw("content-type") != Some("text/plain") {
			return Err(GraphRefusal::INVALID);
		}
		if body.len() > 4 * 1024 * 1024 {
			return Err(GraphRefusal::new(
				413,
				"ErrorRequestEntityTooLarge",
				"The request is too large.",
			));
		}
		BASE64_STANDARD
			.decode(body)
			.ok()
			.and_then(|mime| String::from_utf8(mime).ok())
			.ok_or(GraphRefusal::new(
				400,
				"ErrorMimeContentInvalidBase64String",
				"Invalid base64 string for MIME content.",
			))
	}
}

impl OutlookMock {
	const ADDRESS: &'static str = "ann@example.com";
	const GRAPH: &'static str = "https://graph.microsoft.com/v1.0";
	/// When the sixth mail of the inbox arrived, in epoch seconds.
	const NOON: i64 = 1_800_000_000;

	fn new(is_noisy: bool) -> Self {
		let folder = |known: Option<&'static str>,
		              id: &str,
		              name: &'static str,
		              parent: Option<&str>| StoredFolder {
			id: format!("AQMk-{id}="),
			known,
			name,
			parent: parent.map(|parent| format!("AQMk-{parent}=")),
		};
		let mut state = OutlookState {
			// named as a mailbox in German is
			folders: vec![
				folder(None, "projects", "Projects", None),
				folder(Some("archive"), "archive", "Archiv", None),
				folder(Some("inbox"), "inbox", "Posteingang", None),
				folder(Some("drafts"), "drafts", "Entwürfe", None),
				folder(Some("sentitems"), "sent", "Gesendete Elemente", None),
				folder(Some("junkemail"), "junk", "Junk-E-Mail", None),
				folder(
					Some("deleteditems"),
					"trash",
					"Gelöschte Elemente",
					None,
				),
				folder(Some("outbox"), "outbox", "Postausgang", None),
				folder(None, "garden", "Garden", Some("projects")),
				folder(None, "old", "Old", Some("trash")),
			],
			mails: Vec::new(),
			events: Vec::new(),
			uploads: Vec::new(),
			subscriptions: Vec::new(),
			is_full: false,
			made: 0,
			now: 0,
		};
		for (index, secs, folder, is_read, is_flagged) in [
			(1, -90, "inbox", true, false),
			(2, -80, "inbox", false, false),
			(3, -61, "inbox", true, false),
			(4, -60, "inbox", false, true),
			(5, -30, "inbox", true, false),
			(6, 0, "inbox", false, false),
			(7, 1, "inbox", true, false),
			(8, 2, "inbox", false, false),
			(9, 60, "inbox", false, false),
			(10, 70, "AQMk-projects=", true, false),
			(11, 80, "archive", true, false),
			(12, 90, "junkemail", false, false),
			(13, 95, "deleteditems", true, false),
			(14, 96, "AQMk-old=", true, false),
		] {
			// the fifth answers the first
			let (subject, answers) = match index {
				5 => (
					"Re: Seedling 1".to_string(),
					"In-Reply-To: <mail-1@example.com>\r\nReferences: \
					 <mail-1@example.com>\r\n",
				),
				_ => (format!("Seedling {index}"), ""),
			};
			let mime = format!(
				"From: Robin Reed <robin@example.com>\r\nTo: \"Ash, Ann\" \
				 <ann@example.com>\r\nSubject: {subject}\r\nMessage-ID: \
				 <mail-{index}@example.com>\r\n{answers}Content-Type: \
				 text/plain; charset=utf-8\r\n\r\nIt has {index} leaves.\r\n"
			);
			state.now = Self::NOON + secs - 1;
			state.add(mime, folder);
			let mail = state.mails.last_mut().unwrap();
			mail.is_read = is_read;
			if is_flagged {
				mail.flag = "flagged";
			}
		}
		Self {
			state: Arc::new(Mutex::new(state)),
			is_noisy,
		}
	}

	fn ids(&self) -> MailMockIds {
		let state = self.state.lock().unwrap();
		let id = |index: usize| MailId::parse(&state.mails[index].id).unwrap();
		let at = |secs| Timestamp::from_secs(Self::NOON + secs);
		MailMockIds {
			inbox: (0..9).rev().map(id).collect(),
			received: TimeRange::new(at(-60), at(0)).unwrap(),
			folder: FolderId::parse("AQMk-garden=").unwrap(),
			thread: MailThreadId::parse(&state.mails[0].conversation).unwrap(),
			of_thread: vec![id(0), id(4)],
			address: MailAddress {
				name: Some("Ann Ash".into()),
				address: Self::ADDRESS.into(),
			},
		}
	}

	/// A page of `items`, the next's whole url holding what this one was asked
	/// (<https://learn.microsoft.com/en-us/graph/paging>).
	fn page<T>(
		parts: &RequestParts,
		items: Vec<T>,
		json: impl Fn(&T) -> Json,
	) -> Json {
		let start = parts
			.get_param("$skiptoken")
			.map(|token| token.parse::<usize>().unwrap())
			.unwrap_or_default();
		let most = parts
			.get_param("$top")
			.map(|most| most.parse::<usize>().unwrap())
			.unwrap_or(10)
			.min(OutlookState::PAGE);
		let end = (start + most).min(items.len());
		let mut page = json!({
			"value": items[start..end].iter().map(json).collect::<Vec<_>>(),
		});
		if end < items.len() {
			let next =
				parts.url().clone().set_param("$skiptoken", end.to_string());
			page["@odata.nextLink"] = next.to_string().into();
		}
		page
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Answered, GraphRefusal> {
		let mut state = self.state.lock().unwrap();
		let state = &mut *state;
		// Graph's sample links write `mailFolders('id')`, the same as
		// `mailFolders/id`
		let path = parts
			.url()
			.path()
			.iter()
			.flat_map(|segment| {
				match segment
					.split_once("('")
					.and_then(|(name, id)| Some((name, id.strip_suffix("')")?)))
				{
					Some((name, id)) => vec![name.to_string(), id.to_string()],
					None => vec![segment.to_string()],
				}
			})
			.collect::<Vec<_>>();
		let path = path.iter().map(String::as_str).collect::<Vec<_>>();
		let text = core::str::from_utf8(body).unwrap_or_default();
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| GraphRefusal::INVALID)
		};
		let select = parts.get_param("$select");
		let ["v1.0", path @ ..] = path.as_slice() else {
			return Err(GraphRefusal::NOT_FOUND);
		};
		Ok(match (*parts.method(), path) {
			// api/user-list-mailfolders
			(HttpMethod::Get, ["me", "mailFolders"]) => {
				let folders = state
					.folders
					.iter()
					.filter(|folder| folder.parent.is_none())
					.collect::<Vec<_>>();
				let page = Self::page(parts, folders, |folder| {
					state.folder_json(folder)
				});
				Answered::Json(200, page)
			}
			// api/mailfolder-get
			(HttpMethod::Get, ["me", "mailFolders", name]) => {
				let folder = state.folder(name)?;
				Answered::Json(200, state.folder_json(folder))
			}
			// api/mailfolder-list-childfolders
			(HttpMethod::Get, ["me", "mailFolders", name, "childFolders"]) => {
				let parent = state.folder(name)?;
				let folders = state
					.folders
					.iter()
					.filter(|folder| folder.parent.as_ref() == Some(&parent.id))
					.collect::<Vec<_>>();
				let page = Self::page(parts, folders, |folder| {
					state.folder_json(folder)
				});
				Answered::Json(200, page)
			}
			// api/user-list-messages
			(HttpMethod::Get, ["me", "messages"]) => {
				let mails = Self::search(state, parts, None)?;
				Answered::Json(
					200,
					Self::page(parts, mails, |mail| mail.json(select)),
				)
			}
			// api/mailfolder-list-messages
			(HttpMethod::Get, ["me", "mailFolders", name, "messages"]) => {
				let folder = state.folder(name)?.id.clone();
				let mails = Self::search(state, parts, Some(&folder))?;
				Answered::Json(
					200,
					Self::page(parts, mails, |mail| mail.json(select)),
				)
			}
			// api/message-delta
			(
				HttpMethod::Get,
				["me", "mailFolders", name, "messages", "delta"],
			) => {
				let folder = state.folder(name)?.id.clone();
				Answered::Json(200, self.delta(state, parts, &folder)?)
			}
			// api/message-get
			(HttpMethod::Get, ["me", "messages", id]) => {
				let mail = &state.mails[state.place(id)?];
				Answered::Json(200, mail.json(select))
			}
			// outlook-get-mime-message
			(HttpMethod::Get, ["me", "messages", id, "$value"]) => {
				Answered::Mime(state.mails[state.place(id)?].mime.clone())
			}
			// api/message-update
			(HttpMethod::Patch, ["me", "messages", id]) => {
				let change = json()?;
				let place = state.place(id)?;
				let mail = &mut state.mails[place];
				if let Some(is_read) = change["isRead"].as_bool() {
					mail.is_read = is_read;
				}
				match change["flag"]["flagStatus"].as_str() {
					Some("flagged") => mail.flag = "flagged",
					Some("notFlagged") => mail.flag = "notFlagged",
					Some(_) => return Err(GraphRefusal::INVALID),
					None => {}
				}
				let mail = mail.clone();
				state.tell(&mail, "updated");
				Answered::Json(200, mail.json(None))
			}
			// api/message-delete
			(HttpMethod::Delete, ["me", "messages", id]) => {
				state.remove(state.place(id)?);
				Answered::Empty(204)
			}
			// api/message-move, the id kept as outlook-immutable-id has it
			(HttpMethod::Post, ["me", "messages", id, "move"]) => {
				let place = state.place(id)?;
				let change = json()?;
				let folder = change["destinationId"]
					.as_str()
					.ok_or(GraphRefusal::INVALID)?;
				state.go(place, folder)?;
				Answered::Json(201, state.mails[place].json(None))
			}
			// api/user-sendmail
			(HttpMethod::Post, ["me", "sendMail"]) => {
				let mime = OutlookState::mime(parts, text)?;
				state.add(mime, "sentitems");
				state.mails.last_mut().unwrap().is_read = true;
				Answered::Empty(202)
			}
			// api/user-post-messages
			(HttpMethod::Post, ["me", "messages"]) => {
				let mime = OutlookState::mime(parts, text)?;
				state.add(mime, "drafts");
				let mail = state.mails.last_mut().unwrap();
				mail.is_draft = true;
				Answered::Json(201, mail.json(None))
			}
			// api/message-send, the draft's id being that of the mail sent as
			// outlook-immutable-id has it
			(HttpMethod::Post, ["me", "messages", id, "send"]) => {
				let place = state.place(id)?;
				if !state.mails[place].is_draft {
					return Err(GraphRefusal::INVALID);
				}
				state.go(place, "sentitems")?;
				state.now += 1;
				let mail = &mut state.mails[place];
				mail.is_draft = false;
				mail.received = state.now;
				Answered::Empty(202)
			}
			// api/message-post-attachments
			(HttpMethod::Post, ["me", "messages", id, "attachments"]) => {
				let file = json()?;
				let place = state.place(id)?;
				let bytes = file["contentBytes"]
					.as_str()
					.and_then(|bytes| BASE64_STANDARD.decode(bytes).ok())
					.filter(|bytes| bytes.len() < 3 * 1024 * 1024)
					.ok_or(GraphRefusal::INVALID)?;
				if file["@odata.type"] != "#microsoft.graph.fileAttachment" {
					return Err(GraphRefusal::INVALID);
				}
				let name = file["name"].as_str().unwrap().to_string();
				state.mails[place].files.push((name, bytes));
				Answered::Json(201, json!({"id": state.next_id()}))
			}
			// outlook-large-attachments, "Step 1"
			(
				HttpMethod::Post,
				["me", "messages", id, "attachments", "createUploadSession"],
			) => {
				let file = json()?["AttachmentItem"].clone();
				state.place(id)?;
				let size = file["size"].as_u64().unwrap() as usize;
				if size < 3 * 1024 * 1024 {
					return Err(GraphRefusal::new(
						400,
						"ErrorAttachmentSizeShouldNotBeLessThanMinimumSize",
						"The attachment is too small for an upload session.",
					));
				}
				state.uploads.push(UploadSession {
					mail: id.to_string(),
					name: file["name"].as_str().unwrap().into(),
					size,
					bytes: Vec::new(),
				});
				let session = state.uploads.len() - 1;
				Answered::Json(
					201,
					json!({
						"uploadUrl": format!(
							"https://outlook.office.com/api/v2.0/Users('ann@1')/Messages('{id}')/AttachmentSessions('{session}')?authtoken=eyJ0"
						),
						"expirationDateTime": "2027-01-16T08:00:00Z",
						"nextExpectedRanges": ["0-"],
					}),
				)
			}
			// api/subscription-list
			(HttpMethod::Get, ["subscriptions"]) => {
				let all = state.subscriptions.clone();
				// what each was made with is never said back
				let page = Self::page(parts, all, |known| {
					let mut known = known.clone();
					known["clientState"] = Json::Null;
					known
				});
				Answered::Json(200, page)
			}
			// api/subscription-post-subscriptions
			(HttpMethod::Post, ["subscriptions"]) => {
				let mut asked = json()?;
				let is_known = state.subscriptions.iter().any(|known| {
					known["resource"] == asked["resource"]
						&& known["changeType"] == asked["changeType"]
				});
				if is_known {
					return Err(GraphRefusal::new(
						409,
						"Conflict",
						"Subscription Id <> already exists for the requested \
						 combination.",
					));
				}
				let state_size =
					asked["clientState"].as_str().unwrap_or_default().len();
				if !(1..=128).contains(&state_size) {
					return Err(GraphRefusal::INVALID);
				}
				asked["id"] = state.next_id().into();
				state.subscriptions.push(asked.clone());
				Answered::Json(201, asked)
			}
			// api/subscription-delete
			(HttpMethod::Delete, ["subscriptions", id]) => {
				let place = state
					.subscriptions
					.iter()
					.position(|known| known["id"] == **id)
					.ok_or(GraphRefusal::NOT_FOUND)?;
				state.subscriptions.remove(place);
				Answered::Empty(204)
			}
			_ => return Err(GraphRefusal::NOT_FOUND),
		})
	}

	/// The mails a list finds, the newest first
	/// (<https://learn.microsoft.com/en-us/graph/api/user-list-messages>).
	fn search(
		state: &OutlookState,
		parts: &RequestParts,
		folder: Option<&str>,
	) -> Result<Vec<StoredMail>, GraphRefusal> {
		let filter = parts.get_param("$filter");
		let order = parts.get_param("$orderby");
		let search = parts.get_param("$search");
		if search.is_some() && (filter.is_some() || order.is_some()) {
			return Err(GraphRefusal::INVALID);
		}
		if let (Some(filter), Some(order)) = (filter, order)
			&& !filter.starts_with(order.split(' ').next().unwrap())
		{
			return Err(GraphRefusal::INEFFICIENT);
		}
		let conditions = filter
			.map(|filter| filter.split(" and ").collect::<Vec<_>>())
			.unwrap_or_default();
		let words = match search {
			// the whole is in double quotes, any within escaped
			Some(search) => search
				.strip_prefix('"')
				.and_then(|search| search.strip_suffix('"'))
				.ok_or(GraphRefusal::INVALID)?
				.replace("\\\"", "\""),
			None => String::new(),
		};
		let mut mails = Vec::new();
		for mail in &state.mails {
			let is_here = folder.is_none_or(|folder| mail.folder == folder);
			let mut is_met = words
				.split(" AND ")
				.filter(|word| !word.is_empty())
				.all(|word| mail.is_found(word));
			for condition in &conditions {
				is_met &= mail.meets(condition)?;
			}
			if is_here && is_met {
				mails.push(mail.clone());
			}
		}
		mails.sort_by_key(|mail| core::cmp::Reverse(mail.received));
		Ok(mails)
	}

	/// A round of a delta query: everything there, then what happened since
	/// (<https://learn.microsoft.com/en-us/graph/delta-query-messages>). Its
	/// tokens hold what it was first asked, so are all a later request has.
	fn delta(
		&self,
		state: &OutlookState,
		parts: &RequestParts,
		folder: &str,
	) -> Result<Json, GraphRefusal> {
		let most = parts
			.headers
			.first_raw("prefer")
			.and_then(|prefer| prefer.split("odata.maxpagesize=").nth(1))
			.and_then(|size| size.parse::<usize>().ok())
			.ok_or(GraphRefusal::INVALID)?
			.min(OutlookState::PAGE);
		// 1. the change type, where the round began and where it has got to
		let token = parts
			.get_param("$deltatoken")
			.or(parts.get_param("$skiptoken"));
		let token = match token {
			Some(token) => token.to_string(),
			None => {
				let kind = parts
					.get_param("changeType")
					.ok_or(GraphRefusal::INVALID)?;
				format!("{kind}.all.{}.0", state.events.len())
			}
		};
		let fields = token.split('.').collect::<Vec<_>>();
		let [kind, since, until, start] = fields.as_slice() else {
			return Err(GraphRefusal::INVALID);
		};
		let until = until.parse::<usize>().unwrap();
		let start = start.parse::<usize>().unwrap();
		// one saved after its round ends begins the next
		let until = match parts.get_param("$deltatoken") {
			Some(_) => state.events.len(),
			None => until,
		};
		// 2. what the round holds
		let gone =
			|id: &str| json!({"id": id, "@removed": {"reason": "deleted"}});
		let entries = match since.parse::<usize>() {
			Err(_) if *kind == "created" => state
				.mails
				.iter()
				.filter(|mail| mail.folder == folder)
				.map(|mail| mail.json(Some("receivedDateTime")))
				.collect::<Vec<_>>(),
			Err(_) => Vec::new(),
			Ok(since) => state.events[since..until]
				.iter()
				.filter(|event| event.folder == folder)
				.filter(|event| {
					event.kind == *kind
						|| (self.is_noisy && event.kind != "created")
				})
				.filter_map(|event| {
					let mail = state.mails.iter().find(|mail| {
						mail.id == event.mail && mail.folder == folder
					});
					match (event.kind, mail) {
						("deleted", _) => gone(&event.mail).xsome(),
						("updated", Some(mail)) => json!({
							"id": mail.id, "isRead": mail.is_read,
						})
						.xsome(),
						(_, Some(mail)) => {
							mail.json(Some("receivedDateTime")).xsome()
						}
						// come and gone within the round
						(_, None) => None,
					}
				})
				.collect(),
		};
		// 3. a page of it
		let end = (start + most).min(entries.len());
		let mut page = json!({ "value": entries[start..end] });
		let link = |name: &str, token: String| {
			format!(
				"{}/me/mailFolders('{}')/messages/delta?{name}={token}",
				Self::GRAPH,
				folder,
			)
		};
		match end < entries.len() {
			true => {
				page["@odata.nextLink"] =
					link("$skiptoken", format!("{kind}.{since}.{until}.{end}"))
						.into();
			}
			false => {
				page["@odata.deltaLink"] =
					link("$deltatoken", format!("{kind}.{until}.{until}.0"))
						.into();
			}
		}
		Ok(page)
	}

	/// A part of a file, put where the session said
	/// (<https://learn.microsoft.com/en-us/graph/outlook-large-attachments#step-2-use-the-upload-session-to-upload-a-range-of-bytes-of-the-file>).
	fn upload(&self, parts: &RequestParts, body: &[u8]) -> Response {
		let mut state = self.state.lock().unwrap();
		if state.is_full {
			return GraphRefusal::FULL.respond();
		}
		let range = parts.headers.first_raw("content-range").unwrap();
		let session = parts
			.url()
			.path()
			.last()
			.and_then(|last| last.strip_prefix("AttachmentSessions('"))
			.and_then(|last| last.strip_suffix("')"))
			.and_then(|session| session.parse::<usize>().ok())
			.unwrap();
		let upload = &mut state.uploads[session];
		let start = upload.bytes.len();
		upload.bytes.extend_from_slice(body);
		let end = upload.bytes.len();
		range.xpect_eq(
			format!("bytes {start}-{}/{}", end - 1, upload.size).as_str(),
		);
		if end < upload.size {
			return Response::with_json(&json!({
				"NextExpectedRanges": [format!("{end}")],
			}))
			.unwrap();
		}
		let file = (upload.name.clone(), upload.bytes.clone());
		let mail = upload.mail.clone();
		let place = state.place(&mail).ok().unwrap();
		state.mails[place].files.push(file);
		Response::from_status(StatusCode::new(201))
	}
}

impl VendorMock for OutlookMock {
	fn install(&self, app: &mut App) { app.add_plugins(MicrosoftPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let authorization = parts.headers.first_raw("authorization");
			let body = body.into_bytes().await?;
			// signed by its url, and handed no credential
			if parts.url().host() == Some("outlook.office.com") {
				authorization.xpect_none();
				return this.upload(&parts, &body).xok();
			}
			let is_known = authorization
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body.into()),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			// every id is asked to be one that does not change
			parts
				.headers
				.first_raw("prefer")
				.unwrap()
				.contains(r#"IdType="ImmutableId""#)
				.xpect_true();
			match this.reply(&parts, &body) {
				Ok(answered) => answered.respond(),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By <https://learn.microsoft.com/en-us/graph/errors> and, for a throttle,
	/// <https://learn.microsoft.com/en-us/graph/throttling>. No page tells a
	/// scope that is missing from any other refusal.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_delta = request
			.url()
			.path()
			.last()
			.is_some_and(|last| last == "delta");
		let is_thread = request
			.get_param("$filter")
			.is_some_and(|filter| filter.starts_with("conversationId"));
		let refused = match refusal {
			MockRefusal::LapsedToken => GraphRefusal::new(
				401,
				"InvalidAuthenticationToken",
				"Lifetime validation failed, the token is expired.",
			),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				GraphRefusal::new(
					403,
					"ErrorAccessDenied",
					"Access is denied. Check credentials and try again.",
				)
			}
			MockRefusal::Throttled { wait } => {
				return GraphRefusal::new(
					429,
					"TooManyRequests",
					"Please retry again later.",
				)
				.respond()
				.with_header("Retry-After", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::QuotaSpent => GraphRefusal::FULL,
			// a list of a conversation there is none of is empty
			MockRefusal::NotFound if is_thread => return None,
			MockRefusal::NotFound => GraphRefusal::NOT_FOUND,
			// delta-query-overview, "Synchronization reset"
			MockRefusal::CursorExpired if is_delta => GraphRefusal::new(
				410,
				"syncStateNotFound",
				"The sync state generation is not found.",
			),
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => GraphRefusal::new(
				503,
				"serviceNotAvailable",
				"The service is temporarily unavailable.",
			),
		};
		refused.respond().xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state.lock().unwrap();
		let state = &mut *state;
		let newest = state
			.mails
			.iter()
			.rposition(|mail| mail.folder == "AQMk-inbox=")
			.unwrap();
		match event {
			MockEvent::Arrives { .. } => {
				let mime = "From: robin@example.com\r\nTo: \
				            ann@example.com\r\nSubject: Another\r\n\r\nHi.\r\n";
				state.add(mime.into(), "inbox");
			}
			MockEvent::Changes { .. } => {
				state.mails[newest].is_read = true;
				let mail = state.mails[newest].clone();
				state.tell(&mail, "updated");
			}
			MockEvent::Vanishes { .. } => state.remove(newest),
		}
	}
}

/// Run `test` with a mailbox, its account and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: OutlookMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) -> Result
where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"/>
<Router>
	<Outlook account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock).run(&scene, test).await
}

fn outgoing(attachments: Vec<MailAttachment>) -> OutgoingMail {
	OutgoingMail {
		from: MailAddress::new(OutlookMock::ADDRESS),
		to: vec![MailAddress::new("robin@example.com")],
		cc: Vec::new(),
		bcc: Vec::new(),
		subject: "Seeds".into(),
		text: "Any left?".into(),
		html: None,
		attachments,
		reply: None,
	}
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = OutlookMock::new(false);
	let ids = mock.ids();
	with_scene(mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		MailClient::run(mail, scene.mock.clone(), ids).await
	})
	.await
	.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	for is_noisy in [true, false] {
		with_scene(
			OutlookMock::new(is_noisy),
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

/// What was thrown away is not in a search of everywhere, wherever in the
/// trash it is, and roles are known in any language.
#[beet::test]
async fn searches_all_but_what_was_thrown_away() {
	with_scene(OutlookMock::new(false), "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let mut subjects = Vec::new();
		let mut page = None;
		loop {
			let search = MailSearch {
				folder: None,
				..default()
			};
			let found = mail.list(search, page).await?;
			subjects.extend(found.items.into_iter().map(|mail| mail.subject));
			match found.next {
				Some(next) => page = Some(next),
				None => break,
			}
		}
		subjects.len().xpect_eq(11);
		subjects.contains(&"Seedling 11".to_string()).xpect_true();
		subjects.contains(&"Seedling 14".to_string()).xpect_false();
		let folders = mail.folders().await?;
		let names = |role: Option<FolderRole>| {
			folders
				.iter()
				.filter(|folder| folder.role == role)
				.map(|folder| folder.path.join("/"))
				.collect::<Vec<_>>()
		};
		names(Some(FolderRole::Sent))
			.xpect_eq(vec!["Gesendete Elemente".to_string()]);
		names(None).xpect_eq(vec![
			"Projects".to_string(),
			"Projects/Garden".into(),
			"Gelöschte Elemente/Old".into(),
		]);
		OK
	})
	.await
	.unwrap();
}

/// What comes into the folder and what leaves it, and no mark or mail of
/// elsewhere, whatever else a query is told.
#[beet::test]
async fn tells_what_arrives_and_leaves() {
	for is_noisy in [true, false] {
		let mock = OutlookMock::new(is_noisy);
		let first = mock.ids().inbox[0].clone();
		with_scene(mock, r#"watch=["mail"]"#, |scene| async move {
			let feed = scene.feed("mail").await?;
			let mail = scene.handle::<MailClient>().await?;
			let landed = async || feed.pass().await.map(|state| state.landed);
			landed().await?.xpect_eq(0);
			// 1. marks, and mail sent, are not of the inbox
			mail.mark(first.clone(), MailMark::Read, true).await?;
			mail.mark(first.clone(), MailMark::Flagged, true).await?;
			mail.send(outgoing(Vec::new()), CallToken::mint()).await?;
			landed().await?.xpect_eq(0);
			// 2. out, by the archive and the trash, and in again
			let inbox = FolderRef::Role(FolderRole::Inbox);
			for (role, told) in
				[(FolderRole::Archive, 1), (FolderRole::Trash, 3)]
			{
				let away = FolderRef::Role(role);
				mail.move_to(first.clone(), inbox.clone(), away.clone())
					.await?;
				landed().await?.xpect_eq(told);
				mail.move_to(first.clone(), away, inbox.clone()).await?;
				landed().await?.xpect_eq(told + 1);
			}
			// 3. out and in between two passes, which ends with it there
			let away = FolderRef::Role(FolderRole::Archive);
			mail.move_to(first.clone(), inbox.clone(), away.clone())
				.await?;
			mail.move_to(first.clone(), away, inbox.clone()).await?;
			landed().await?.xpect_eq(5);
			// 4. deleted
			scene.mock.happen(MockEvent::Vanishes {
				resource: "mail".into(),
			});
			landed().await?.xpect_eq(6);
			OK
		})
		.await
		.unwrap();
	}
}

/// A mail is moved out of the folder named and no other, and never through one
/// that is Outlook's to fill, whichever way that is named.
#[beet::test]
async fn moves_only_from_where_it_is() {
	let mock = OutlookMock::new(false);
	let first = mock.ids().inbox[0].clone();
	with_scene(mock, "", |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let folder = |text: &str| text.parse::<FolderRef>().unwrap();
		mail.move_to(first.clone(), folder("archive"), folder("trash"))
			.await
			.unwrap_err()
			.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		mail.move_to(first.clone(), folder("inbox"), folder("id:AQMk-sent="))
			.await
			.unwrap_err()
			.downcast_ref::<MailError>()
			.unwrap()
			.xpect_eq(MailError::NoFolder {
				role: FolderRole::Sent,
			});
		let state = mail.get_mime(first).await?.unwrap().state;
		state.folders[0].as_str().xpect_eq("AQMk-inbox=");
		OK
	})
	.await
	.unwrap();
}

/// A draft too large for one request has its files put on it after, the large
/// ones in parts, and is taken away where one cannot be.
#[beet::test(timeout_ms = 30_000)]
async fn drafts_with_large_files() {
	let file = |name: &str, size: usize| MailAttachment {
		filename: Some(name.into()),
		content_id: None,
		media: MediaBytes::new(MediaType::Bytes, vec![7; size]),
	};
	let files =
		move || vec![file("small", 10), file("large", OutlookFiles::LARGE + 5)];
	let mock = OutlookMock::new(false);
	let state = mock.state.clone();
	with_scene(mock, "", move |scene| async move {
		let mail = scene.handle::<MailClient>().await?;
		let drafts = || {
			state
				.lock()
				.unwrap()
				.mails
				.iter()
				.filter(|mail| mail.is_draft)
				.cloned()
				.collect::<Vec<_>>()
		};
		// 1. whole
		mail.create_draft(outgoing(files()), CallToken::mint())
			.await?;
		drafts()[0]
			.files
			.iter()
			.map(|(name, bytes)| (name.as_str(), bytes.len()))
			.collect::<Vec<_>>()
			.xpect_eq(vec![("small", 10), ("large", OutlookFiles::LARGE + 5)]);
		// 2. refused at the second file, nothing being left
		state.lock().unwrap().is_full = true;
		mail.create_draft(outgoing(files()), CallToken::mint())
			.await
			.unwrap_err()
			.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
		drafts().len().xpect_eq(1);
		// 3. a mail sent at once has no draft to put them on
		mail.send(outgoing(files()), CallToken::mint())
			.await
			.unwrap_err()
			.downcast_ref::<MailError>()
			.unwrap()
			.xmap(|err| {
				matches!(err, MailError::TooLarge {
					limit: OutlookMail::LARGEST,
					..
				})
			})
			.xpect_true();
		OK
	})
	.await
	.unwrap();
}

/// An address is proven by its token, registered once however often it is
/// asked, and its deliveries known by the secret they hold.
#[beet::test]
async fn its_hook_conforms() {
	let mock = OutlookMock::new(false);
	let state = mock.state.clone();
	with_scene(
		mock,
		r#"watch=["mail"] folders=["inbox", "archive"]"#,
		|scene| async move {
			let hook = scene.hook().await?;
			// 1. a subscription for each folder, moved to another address,
			// which Graph refuses while the first stands, and renewed in place
			for host in ["old", "us", "us"] {
				let registered = hook
					.register(Url::parse(format!(
						"https://{host}.example.com"
					))?)
					.await?;
				registered.lapses.is_some().xpect_true();
			}
			let subscriptions = state.lock().unwrap().subscriptions.clone();
			subscriptions.len().xpect_eq(2);
			subscriptions[0]["resource"]
				.as_str()
				.unwrap()
				.xpect_eq("me/mailFolders('inbox')/messages");
			let url = subscriptions[0]["notificationUrl"].as_str().unwrap();
			url.xpect_eq("https://us.example.com/changes/hook/outlook");
			// 2. a delivery, as `change-notifications-delivery-webhooks` has it
			let delivery = json!({"value": [{
				"subscriptionId": subscriptions[0]["id"],
				"clientState": subscriptions[0]["clientState"],
				"changeType": "created",
				"resource": "Users/1/Messages/AAMkAG",
				"resourceData": {"id": "AAMkAG"},
			}]});
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: Request::post(url).with_json_body(&delivery)?,
					old: None,
				})
				.await?;
			// 3. the handshake, as text, and none that holds markup
			let deliver = async |token: &str| {
				let parts =
					Request::post(url).with_param("validationToken", token);
				let (parts, _) = parts.into_parts();
				hook.deliver(&parts, &Bytes::new(), Timestamp::now()).await
			};
			let answer = deliver("Validation: 1+2").await?.unwrap();
			answer.text().await?.as_str().xpect_eq("Validation: 1+2");
			deliver("<script>").await?.is_none().xpect_true();
			// 4. ended
			hook.unregister().await?.xpect_true();
			state.lock().unwrap().subscriptions.len().xpect_eq(0);
			OK
		},
	)
	.await
	.unwrap();
}
