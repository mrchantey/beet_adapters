//! [`GmailMock`], Gmail as its documentation has it, and the suites run over
//! it.
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailAddress;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// One mailbox in memory.
#[derive(Clone)]
struct GmailMock {
	state: Arc<Mutex<GmailState>>,
	/// Whether a history record gives the labels of the mail it names, which it
	/// typically does not
	/// (<https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.history/list>).
	labels_history: bool,
}

/// `users.messages`, its fields as
/// <https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages>
/// has them.
#[derive(Clone)]
struct StoredMail {
	id: String,
	thread: String,
	labels: Vec<String>,
	/// Epoch milliseconds.
	date: i64,
	mime: String,
}

struct GmailState {
	mails: Vec<StoredMail>,
	/// The draft's id, and that of its mail.
	drafts: Vec<(String, String)>,
	/// The id and name of each.
	labels: Vec<(String, String)>,
	history: Vec<Json>,
	history_id: u64,
	/// How many ids were made.
	made: u64,
	/// When the last thing happened.
	now: i64,
	/// The quota units spent this minute, `None` where none are counted.
	spent: Option<u32>,
}

/// A refusal in the body of
/// <https://developers.google.com/workspace/gmail/api/guides/handle-errors>.
struct GmailRefusal {
	status: u16,
	reason: &'static str,
	message: &'static str,
}

impl GmailRefusal {
	const fn new(
		status: u16,
		reason: &'static str,
		message: &'static str,
	) -> Self {
		Self {
			status,
			reason,
			message,
		}
	}

	const NOT_FOUND: Self =
		Self::new(404, "notFound", "Requested entity was not found.");
	const INVALID: Self =
		Self::new(400, "invalidArgument", "Invalid argument.");
	const THROTTLED: Self =
		Self::new(403, "userRateLimitExceeded", "User Rate Limit Exceeded");

	fn body(&self) -> Json {
		json!({"error": {
			"code": self.status,
			"message": self.message,
			"errors": [{
				"domain": "global",
				"reason": self.reason,
				"message": self.message,
			}],
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.status))
	}
}

impl StoredMail {
	/// The header fields, unfolded (RFC 5322 §2.2.3).
	fn headers(&self) -> Vec<(String, String)> {
		let head = self.mime.split("\r\n\r\n").next().unwrap_or_default();
		head.replace("\r\n ", " ")
			.replace("\r\n\t", " ")
			.split("\r\n")
			.filter_map(|line| line.split_once(':'))
			.map(|(name, value)| (name.to_string(), value.trim().to_string()))
			.collect()
	}

	fn header(&self, name: &str) -> String {
		self.headers()
			.into_iter()
			.find(|(known, _)| known.eq_ignore_ascii_case(name))
			.map(|(_, value)| value)
			.unwrap_or_default()
	}

	fn has(&self, label: &str) -> bool {
		self.labels.iter().any(|known| known == label)
	}

	/// Whether one term of a search finds it
	/// (<https://support.google.com/mail/answer/7190>), dates in seconds as
	/// <https://developers.google.com/workspace/gmail/api/guides/filtering>
	/// has them.
	fn meets(&self, term: &str) -> bool {
		// whole words, side by side where quoted
		let words = |text: &str| {
			let words = text
				.to_lowercase()
				.split(|char: char| !char.is_alphanumeric())
				.filter(|word| !word.is_empty())
				.collect::<Vec<_>>()
				.join(" ");
			format!(" {words} ")
		};
		let holds =
			|text: String, word: &str| words(&text).contains(&words(word));
		if term.starts_with('"') {
			return holds(self.mime.clone(), term);
		}
		let (operator, value) = term.split_once(':').unwrap_or(("", term));
		match operator {
			"from" => holds(self.header("From"), value),
			"to" => holds(self.header("To"), value),
			"subject" => holds(self.header("Subject"), value),
			"rfc822msgid" => {
				self.header("Message-ID").trim_matches(['<', '>']) == value
			}
			"after" => self.date / 1_000 >= value.parse::<i64>().unwrap(),
			"before" => self.date / 1_000 < value.parse::<i64>().unwrap(),
			"in" if value == "archive" => {
				!["INBOX", "SENT", "DRAFT", "SPAM", "TRASH"]
					.iter()
					.any(|label| self.has(label))
			}
			_ => holds(self.mime.clone(), term),
		}
	}

	/// What each `format` gives.
	fn json(&self, parts: &RequestParts) -> Json {
		let mut json = json!({
			"id": self.id,
			"threadId": self.thread,
			"labelIds": self.labels,
			"snippet": "",
			"internalDate": self.date.to_string(),
			"sizeEstimate": self.mime.len(),
		});
		if self.labels.is_empty() {
			json.as_object_mut().unwrap().remove("labelIds");
		}
		match parts.get_param("format").unwrap_or("full") {
			"raw" => {
				json["raw"] = BASE64_URL_SAFE.encode(&self.mime).into();
			}
			"minimal" => {}
			_ => {
				let named = parts.get_params("metadataHeaders");
				let headers = self
					.headers()
					.into_iter()
					.filter(|(name, _)| {
						named.is_empty()
							|| named
								.iter()
								.any(|named| named.eq_ignore_ascii_case(name))
					})
					.map(|(name, value)| json!({"name": name, "value": value}))
					.collect::<Vec<_>>();
				json["payload"] = json!({ "headers": headers });
			}
		}
		json
	}

	/// What a list and a history record name it by.
	fn named(&self) -> Json { json!({"id": self.id, "threadId": self.thread}) }
}

impl GmailState {
	/// Mail on a page, however many more are asked for, `maxResults` being the
	/// most there may be. Where quota is counted, all asked for are answered.
	const PAGE: usize = 3;
	/// The quota units one user may spend in a minute
	/// (<https://developers.google.com/workspace/gmail/api/reference/quota>).
	const A_MINUTE: u32 = 6_000;

	fn next_id(&mut self) -> String {
		self.made += 1;
		format!("18c0f{:011x}", self.made)
	}

	fn add(
		&mut self,
		mime: String,
		labels: &[&str],
		thread: Option<String>,
	) -> StoredMail {
		self.now += 1_000;
		let id = self.next_id();
		let mail = StoredMail {
			thread: thread.unwrap_or_else(|| id.clone()),
			id,
			labels: labels.iter().map(ToString::to_string).collect(),
			date: self.now,
			mime,
		};
		self.mails.push(mail.clone());
		mail
	}

	fn record(&mut self, kind: &str, change: Json) {
		// ids go up, with random gaps between
		self.history_id += 7;
		self.history.push(json!({
			"id": self.history_id.to_string(),
			"messages": [change["message"]],
			kind: [change],
		}));
	}

	/// The thread `about` names, where the mail's headers and subject agree,
	/// else none (<https://developers.google.com/workspace/gmail/api/guides/threads>).
	fn joins(
		&self,
		about: &Json,
		mail: &str,
	) -> Result<Option<String>, GmailRefusal> {
		let Some(thread) = about["threadId"].as_str() else {
			return Ok(None);
		};
		let mail = StoredMail {
			id: String::new(),
			thread: String::new(),
			labels: Vec::new(),
			date: 0,
			mime: mail.to_string(),
		};
		let subject = |mail: &StoredMail| {
			let subject = mail.header("Subject");
			subject
				.strip_prefix("Re: ")
				.map(ToString::to_string)
				.unwrap_or(subject)
		};
		let known = self
			.mails
			.iter()
			.filter(|known| known.thread == thread)
			.collect::<Vec<_>>();
		if known.is_empty() {
			return Err(GmailRefusal::NOT_FOUND);
		}
		let answers = mail.header("In-Reply-To");
		let is_its = known.iter().any(|known| {
			!answers.is_empty()
				&& known.header("Message-ID") == answers
				&& mail.header("References").contains(&answers)
				&& subject(known) == subject(&mail)
		});
		Ok(is_its.then(|| thread.to_string()))
	}

	/// Count what `parts` costs, refusing it where the minute is spent.
	fn spend(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
	) -> Result<(), GmailRefusal> {
		let Some(spent) = &mut self.spent else {
			return Ok(());
		};
		// whole unless it says otherwise
		let format = parts.get_param("format").unwrap_or("full");
		let is_whole = matches!(format, "full" | "raw");
		let units = match (*parts.method(), path) {
			(HttpMethod::Get, ["profile"] | ["labels"]) => 1,
			(HttpMethod::Get, ["history"]) => 2,
			(HttpMethod::Get, ["messages"]) => 5,
			(HttpMethod::Get, ["messages" | "drafts", _]) if is_whole => 60,
			(HttpMethod::Get, ["messages" | "drafts", _]) => 20,
			(HttpMethod::Get, ["threads", _]) if is_whole => 120,
			(HttpMethod::Get, ["threads", _]) => 40,
			(HttpMethod::Post, ["messages" | "drafts", "send"]) => 100,
			(HttpMethod::Post, ["messages", _, "modify"]) => 5,
			(HttpMethod::Post, ["drafts"]) => 10,
			_ => 0,
		};
		if *spent + units > Self::A_MINUTE {
			return Err(GmailRefusal::THROTTLED);
		}
		*spent += units;
		Ok(())
	}

	/// A page of `items`, the token being where the next starts.
	fn page<T: Clone>(
		&self,
		parts: &RequestParts,
		items: &[T],
	) -> (Vec<T>, Option<String>) {
		let number = |name| {
			parts
				.get_param(name)
				.map(|value| value.parse::<usize>().unwrap())
		};
		let start = number("pageToken").unwrap_or_default();
		let cap = match self.spent {
			Some(_) => usize::MAX,
			None => Self::PAGE,
		};
		let most = number("maxResults").unwrap_or(100).min(cap);
		let end = (start + most).min(items.len());
		let next = (end < items.len()).then(|| end.to_string());
		(items[start..end].to_vec(), next)
	}
}

impl GmailMock {
	const ADDRESS: &'static str = "ann@example.com";
	/// Every mail of the first page [`MailMockIds::received`] finds arrived
	/// from this until a second later.
	const NOON: i64 = 1_800_000_000_000;

	fn new(labels_history: bool) -> Self {
		let label = |id: &str, name: &str| (id.to_string(), name.to_string());
		let mut state = GmailState {
			mails: Vec::new(),
			drafts: Vec::new(),
			// https://developers.google.com/workspace/gmail/api/guides/labels
			labels: [
				"INBOX",
				"SENT",
				"DRAFT",
				"SPAM",
				"TRASH",
				"UNREAD",
				"STARRED",
				"IMPORTANT",
				"CATEGORY_SOCIAL",
			]
			.into_iter()
			.map(|name| label(name, name))
			.chain([
				label("Label_7", "Projects/Garden"),
				label("Label_1", "Projects"),
			])
			.collect(),
			history: Vec::new(),
			history_id: 9_000,
			made: 0,
			now: 0,
			spent: None,
		};
		for (index, millis, labels) in [
			(1, -90_000, &["INBOX", "IMPORTANT"][..]),
			(2, -80_000, &["INBOX", "UNREAD"]),
			(3, -60_500, &["INBOX", "CATEGORY_SOCIAL"]),
			(4, -60_000, &["INBOX", "UNREAD", "STARRED"]),
			(5, -30_000, &["INBOX", "Label_1"]),
			(6, 0, &["INBOX", "UNREAD"]),
			(7, 500, &["INBOX"]),
			(8, 900, &["INBOX", "UNREAD"]),
			(9, 60_000, &["INBOX", "UNREAD"]),
			(10, 70_000, &["Label_1"]),
			(11, 80_000, &[]),
			(12, 90_000, &["SPAM", "UNREAD"]),
			(13, 95_000, &["TRASH"]),
		] {
			// the fifth answers the first
			let thread = (index == 5).then(|| state.mails[0].thread.clone());
			let (subject, answers) = match index {
				5 => (
					"Re: Seedling 1".to_string(),
					"In-Reply-To: <mail-1@example.com>\r\nReferences: \
					 <mail-1@example.com>\r\n",
				),
				_ => (format!("Seedling {index}"), ""),
			};
			let mail = format!(
				"From: Robin Reed <robin@example.com>\r\nTo: \"Ash, Ann\" \
				 <ann@example.com>\r\nSubject: {subject}\r\nMessage-ID: \
				 <mail-{index}@example.com>\r\n{answers}Content-Type: \
				 text/plain; charset=utf-8\r\n\r\nIt has {index} leaves.\r\n"
			);
			state.now = Self::NOON + millis - 1_000;
			state.add(mail, labels, thread);
		}
		Self {
			state: Arc::new(Mutex::new(state)),
			labels_history,
		}
	}

	/// Begin a minute's quota, from when on it is counted.
	fn meter(&self) { self.state.lock().unwrap().spent = Some(0); }

	fn ids(&self) -> MailMockIds {
		let state = self.state.lock().unwrap();
		let id = |index: usize| MailId::parse(&state.mails[index].id).unwrap();
		let at = |millis| Timestamp::from_millis(Self::NOON + millis);
		MailMockIds {
			inbox: (0..9).rev().map(id).collect(),
			// the search asks a second wide of each end, so its first page is
			// of three that arrived just after
			received: TimeRange::new(at(-60_000), at(0)).unwrap(),
			folder: FolderId::parse("Label_7").unwrap(),
			thread: MailThreadId::parse(&state.mails[0].thread).unwrap(),
			of_thread: vec![id(0), id(4)],
			address: MailAddress {
				name: Some("Ann Ash".into()),
				address: Self::ADDRESS.into(),
			},
		}
	}

	/// The json and the mail of a `multipart/related` upload
	/// (<https://developers.google.com/workspace/gmail/api/guides/uploads#multipart>).
	fn upload(parts: &RequestParts, body: &str) -> Option<(Json, String)> {
		if parts.get_param("uploadType") != Some("multipart") {
			return None;
		}
		let boundary = parts
			.headers
			.first_raw("content-type")?
			.strip_prefix("multipart/related; boundary=\"")?
			.strip_suffix('"')?;
		let body = body
			.strip_prefix(&format!("--{boundary}\r\n"))?
			.strip_suffix(&format!("\r\n--{boundary}--\r\n"))?;
		let (about, mail) =
			body.split_once(&format!("\r\n--{boundary}\r\n"))?;
		let (head, about) = about.split_once("\r\n\r\n")?;
		if !head.contains("application/json") {
			return None;
		}
		let (head, mail) = mail.split_once("\r\n\r\n")?;
		if !head.contains("message/rfc822") {
			return None;
		}
		Some((serde_json::from_str(about).ok()?, mail.to_string()))
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &str,
	) -> Result<Json, GmailRefusal> {
		let mut state = self.state.lock().unwrap();
		let state = &mut *state;
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let is_upload = path.first() == Some(&"upload");
		let path = &path[usize::from(is_upload)..];
		let ["gmail", "v1", "users", "me", path @ ..] = path else {
			return Err(GmailRefusal::NOT_FOUND);
		};
		state.spend(parts, path)?;
		let json = || {
			serde_json::from_str::<Json>(body)
				.map_err(|_| GmailRefusal::INVALID)
		};
		let sent = || Self::upload(parts, body).ok_or(GmailRefusal::INVALID);
		match (*parts.method(), path) {
			// rest/v1/users/getProfile
			(HttpMethod::Get, ["profile"]) => Ok(json!({
				"emailAddress": Self::ADDRESS,
				"messagesTotal": state.mails.len(),
				"threadsTotal": state.mails.len(),
				"historyId": state.history_id.to_string(),
			})),
			// rest/v1/users.labels/list
			(HttpMethod::Get, ["labels"]) => Ok(json!({
				"labels": state
					.labels
					.iter()
					.map(|(id, name)| json!({
						"id": id,
						"name": name,
						"type": match id.starts_with("Label_") {
							true => "user",
							false => "system",
						},
					}))
					.collect::<Vec<_>>(),
			})),
			// rest/v1/users.messages/list
			(HttpMethod::Get, ["messages"]) => Self::list(state, parts),
			// rest/v1/users.messages/get
			(HttpMethod::Get, ["messages", id]) => state
				.mails
				.iter()
				.find(|mail| mail.id == *id)
				.map(|mail| mail.json(parts))
				.ok_or(GmailRefusal::NOT_FOUND),
			// rest/v1/users.messages/modify
			(HttpMethod::Post, ["messages", id, "modify"]) => {
				self.modify(state, id, &json()?)
			}
			// rest/v1/users.messages/send
			(HttpMethod::Post, ["messages", "send"]) if is_upload => {
				let (about, mail) = sent()?;
				let thread = state.joins(&about, &mail)?;
				Ok(self.arrive(state, mail, &["SENT"], thread).named())
			}
			// rest/v1/users.drafts/create
			(HttpMethod::Post, ["drafts"]) if is_upload => {
				let (about, mail) = sent()?;
				let thread = state.joins(&about["message"], &mail)?;
				let mail = self.arrive(state, mail, &["DRAFT"], thread);
				let id = format!("r-{}", state.next_id());
				state.drafts.push((id.clone(), mail.id.clone()));
				Ok(json!({"id": id, "message": mail.named()}))
			}
			// rest/v1/users.drafts/send, the draft deleted and a new message
			// made (https://developers.google.com/workspace/gmail/api/guides/drafts)
			(HttpMethod::Post, ["drafts", "send"]) => {
				let asked = json()?;
				let place = state
					.drafts
					.iter()
					.position(|(id, _)| asked["id"] == **id)
					.ok_or(GmailRefusal::NOT_FOUND)?;
				let (_, id) = state.drafts.remove(place);
				let draft = self.delete(state, &id);
				let thread = Some(draft.thread);
				Ok(self.arrive(state, draft.mime, &["SENT"], thread).named())
			}
			// rest/v1/users.drafts/get
			(HttpMethod::Get, ["drafts", id]) => state
				.drafts
				.iter()
				.find(|(known, _)| known == id)
				.and_then(|(_, mail)| {
					state.mails.iter().find(|known| known.id == *mail)
				})
				.map(|mail| json!({"id": id, "message": mail.json(parts)}))
				.ok_or(GmailRefusal::NOT_FOUND),
			// rest/v1/users.threads/get
			(HttpMethod::Get, ["threads", id]) => {
				let mails = state
					.mails
					.iter()
					.filter(|mail| mail.thread == *id)
					.map(|mail| mail.json(parts))
					.collect::<Vec<_>>();
				match mails.is_empty() {
					true => Err(GmailRefusal::NOT_FOUND),
					false => Ok(json!({"id": id, "messages": mails})),
				}
			}
			// rest/v1/users.history/list
			(HttpMethod::Get, ["history"]) => {
				let after = parts
					.get_param("startHistoryId")
					.and_then(|id| id.parse::<u64>().ok())
					.ok_or(GmailRefusal::INVALID)?;
				let records = state
					.history
					.iter()
					.filter(|record| {
						let id = record["id"].as_str().unwrap();
						id.parse::<u64>().unwrap() > after
					})
					.cloned()
					.collect::<Vec<_>>();
				let (records, next) = state.page(parts, &records);
				let mut page =
					json!({"historyId": state.history_id.to_string()});
				if !records.is_empty() {
					page["history"] = records.into();
				}
				if let Some(next) = next {
					page["nextPageToken"] = next.into();
				}
				Ok(page)
			}
			_ => Err(GmailRefusal::NOT_FOUND),
		}
	}

	/// The newest first
	/// (<https://developers.google.com/workspace/gmail/api/guides/list-messages>).
	fn list(
		state: &GmailState,
		parts: &RequestParts,
	) -> Result<Json, GmailRefusal> {
		let query = parts.get_param("q").unwrap_or_default();
		// split at the spaces outside quotes
		let mut is_quoted = false;
		let terms = query
			.split(|char: char| {
				is_quoted ^= char == '"';
				char == ' ' && !is_quoted
			})
			.filter(|term| !term.is_empty())
			.collect::<Vec<_>>();
		let labels = parts.get_params("labelIds");
		let has_bins = parts.get_param("includeSpamTrash") == Some("true");
		let mut mails = state
			.mails
			.iter()
			.filter(|mail| {
				(has_bins || !(mail.has("SPAM") || mail.has("TRASH")))
					&& labels.iter().all(|label| mail.has(label))
					&& terms.iter().all(|term| mail.meets(term))
			})
			.collect::<Vec<_>>();
		mails.sort_by_key(|mail| core::cmp::Reverse(mail.date));
		let count = mails.len();
		let (mails, next) = state.page(parts, &mails);
		let mut page = json!({ "resultSizeEstimate": count });
		if !mails.is_empty() {
			page["messages"] = mails.iter().map(|mail| mail.named()).collect();
		}
		if let Some(next) = next {
			page["nextPageToken"] = next.into();
		}
		Ok(page)
	}

	fn modify(
		&self,
		state: &mut GmailState,
		id: &str,
		change: &Json,
	) -> Result<Json, GmailRefusal> {
		let labels = |name: &str| {
			change[name]
				.as_array()
				.into_iter()
				.flatten()
				.map(|label| label.as_str().unwrap().to_string())
				.collect::<Vec<_>>()
		};
		let (added, removed) =
			(labels("addLabelIds"), labels("removeLabelIds"));
		// the two Gmail alone puts on, and those there are none of
		let is_invalid = added.iter().chain(&removed).any(|label| {
			["SENT", "DRAFT"].contains(&label.as_str())
				|| !state.labels.iter().any(|(known, _)| known == label)
		});
		if is_invalid || (added.is_empty() && removed.is_empty()) {
			return Err(GmailRefusal::INVALID);
		}
		let place = state
			.mails
			.iter()
			.position(|mail| mail.id == id)
			.ok_or(GmailRefusal::NOT_FOUND)?;
		for (kind, labels, is_added) in [
			("labelsAdded", added, true),
			("labelsRemoved", removed, false),
		] {
			let mail = &mut state.mails[place];
			let changed = labels
				.into_iter()
				.filter(|label| mail.has(label) != is_added)
				.collect::<Vec<_>>();
			if changed.is_empty() {
				continue;
			}
			match is_added {
				true => mail.labels.extend(changed.clone()),
				false => mail.labels.retain(|label| !changed.contains(label)),
			}
			let mail = mail.clone();
			state.record(
				kind,
				json!({"message": self.told(&mail), "labelIds": changed}),
			);
		}
		let mut answer = state.mails[place].named();
		answer["labelIds"] = json!(state.mails[place].labels);
		Ok(answer)
	}

	/// Add a mail, and tell the history.
	fn arrive(
		&self,
		state: &mut GmailState,
		mail: String,
		labels: &[&str],
		thread: Option<String>,
	) -> StoredMail {
		let mail = state.add(mail, labels, thread);
		state.record("messagesAdded", json!({"message": self.told(&mail)}));
		mail
	}

	/// Delete a mail, and tell the history.
	fn delete(&self, state: &mut GmailState, id: &str) -> StoredMail {
		let place = state.mails.iter().position(|mail| mail.id == id).unwrap();
		let mail = state.mails.remove(place);
		state.record("messagesDeleted", json!({"message": self.told(&mail)}));
		mail
	}

	/// A mail as a history record has it.
	fn told(&self, mail: &StoredMail) -> Json {
		let mut told = mail.named();
		if self.labels_history {
			told["labelIds"] = json!(mail.labels);
		}
		told
	}
}

impl VendorMock for GmailMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let body = core::str::from_utf8(&body)?;
			match this.reply(&parts, body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond(&refusal.body()).xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/gmail/api/guides/handle-errors>,
	/// which names no header saying how long to wait. A refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it, the reason beside it assumed.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_history = request
			.parts()
			.url()
			.path()
			.last()
			.is_some_and(|last| last == "history");
		let refused = match refusal {
			MockRefusal::LapsedToken => {
				GmailRefusal::new(401, "authError", "Invalid Credentials")
			}
			MockRefusal::RefusedScope => GmailRefusal::new(
				403,
				"insufficientPermissions",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => GmailRefusal::new(
				403,
				"domainPolicy",
				"The domain administrators have disabled Gmail apps.",
			),
			MockRefusal::Throttled { .. } => GmailRefusal::THROTTLED,
			MockRefusal::QuotaSpent => GmailRefusal::new(
				403,
				"dailyLimitExceeded",
				"Daily Limit Exceeded",
			),
			MockRefusal::NotFound => GmailRefusal::NOT_FOUND,
			// rest/v1/users.history/list: "an invalid or out of date
			// startHistoryId typically returns an HTTP 404 error code"
			MockRefusal::CursorExpired if is_history => GmailRefusal::NOT_FOUND,
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => {
				GmailRefusal::new(500, "backendError", "Backend Error")
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		refused.respond(&body).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state.lock().unwrap();
		let state = &mut *state;
		let newest = state
			.mails
			.iter()
			.rev()
			.find(|mail| mail.has("INBOX"))
			.map(|mail| mail.id.clone())
			.unwrap();
		match event {
			MockEvent::Arrives { .. } => {
				let mail = "From: robin@example.com\r\nTo: \
				            ann@example.com\r\nSubject: Another\r\n\r\nHi.\r\n";
				self.arrive(state, mail.into(), &["INBOX", "UNREAD"], None);
			}
			MockEvent::Changes { .. } => {
				let change = json!({"removeLabelIds": ["UNREAD"]});
				self.modify(state, &newest, &change).ok().unwrap();
			}
			MockEvent::Vanishes { .. } => {
				self.delete(state, &newest);
			}
		}
	}
}

/// Run `test` with a mailbox, its account and its tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: GmailMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) -> Result
where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<Gmail account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock).run(&scene, test).await
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	let mock = GmailMock::new(true);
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
	for labels_history in [true, false] {
		with_scene(
			GmailMock::new(labels_history),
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

/// What comes into the folder and what leaves it, whether or not a record says
/// how the mail is labeled, and no mark or mail of elsewhere.
#[beet::test]
async fn tells_what_arrives_and_leaves() {
	for labels_history in [true, false] {
		let mock = GmailMock::new(labels_history);
		let first = mock.ids().inbox[0].clone();
		with_scene(mock, r#"watch=["mail"]"#, |scene| async move {
			let feed = scene.feed("mail").await?;
			let mail = scene.handle::<MailClient>().await?;
			let landed = async || feed.pass().await.map(|state| state.landed);
			landed().await?.xpect_eq(0);
			// 1. marks, and mail sent, are not of the inbox
			mail.mark(first.clone(), MailMark::Read, true).await?;
			mail.mark(first.clone(), MailMark::Flagged, true).await?;
			let token = CallToken::mint();
			mail.send(
				OutgoingMail {
					from: MailAddress::new(GmailMock::ADDRESS),
					to: vec![MailAddress::new("robin@example.com")],
					cc: Vec::new(),
					bcc: Vec::new(),
					subject: "Seeds".into(),
					text: "Any left?".into(),
					html: None,
					attachments: Vec::new(),
					reply: None,
				},
				token,
			)
			.await?;
			landed().await?.xpect_eq(0);
			// 2. out, by the archive and the trash, and in again
			let inbox = FolderRef::Role(FolderRole::Inbox);
			for (role, told) in
				[(FolderRole::Archive, 1), (FolderRole::Trash, 3)]
			{
				let away = FolderRef::Role(role);
				let moved = mail
					.move_to(first.clone(), inbox.clone(), away.clone())
					.await?;
				landed().await?.xpect_eq(told);
				mail.move_to(moved, away, inbox.clone()).await?;
				landed().await?.xpect_eq(told + 1);
			}
			// 3. deleted
			scene.mock.happen(MockEvent::Vanishes {
				resource: "mail".into(),
			});
			landed().await?.xpect_eq(5);
			OK
		})
		.await
		.unwrap();
	}
}

/// A mail read costs 20 of a minute's 6,000 units, so what a page of history
/// names has to be readable within one, or the feed never gets past it. The
/// client first outlasts the quota for its minute.
#[beet::test(timeout_ms = 120_000)]
async fn gets_through_a_burst() {
	let mock = GmailMock::new(false);
	let quota = mock.clone();
	with_scene(mock, r#"watch=["mail"]"#, move |scene| async move {
		let feed = scene.feed("mail").await?;
		feed.pass().await?;
		for _ in 0..350 {
			scene.mock.happen(MockEvent::Arrives {
				resource: "mail".into(),
			});
		}
		// one minute's quota does not reach the end
		quota.meter();
		feed.pass().await.is_err().xpect_true();
		// the next does
		quota.meter();
		feed.pass().await?.landed.xpect_eq(350);
		OK
	})
	.await
	.unwrap();
}
