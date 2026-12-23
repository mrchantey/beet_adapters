//! [`SlackMock`], Slack written from its documentation, and the suites run
//! against it.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// A workspace an app is installed in, held in memory.
#[derive(Clone)]
pub(crate) struct SlackMock(Arc<Mutex<State>>);

struct State {
	/// Every conversation the app is in.
	channels: Vec<Json>,
	/// Every message with its channel, oldest first.
	messages: Vec<(String, Json)>,
	/// Each file by its id, and its bytes once they are uploaded.
	files: BTreeMap<String, (Json, Vec<u8>)>,
	/// How many messages were ever made, each a second after the last.
	made: u64,
	/// How many sockets were opened.
	opened: usize,
	/// How far each channel is read.
	read: BTreeMap<String, String>,
	/// Whether the app was installed without `files:read`.
	lacks_files_read: bool,
	/// Channels of limited access, whose history the app is not shown.
	limited: BTreeSet<String>,
}

impl SlackMock {
	pub const TEAM: &'static str = "T061EG9R6";
	pub const BOT: &'static str = "UBOT";
	/// A person of `#general`, one more who is not, and another app.
	pub const BILLY: &'static str = "U4004";
	const ROBIN: &'static str = "U4005";
	const OTHER_BOT: &'static str = "U4006";
	pub const GENERAL: &'static str = "C2001";
	/// A private one, named after the app.
	pub const OWN: &'static str = "C2002";
	const GROUP: &'static str = "C2003";
	const DIRECT: &'static str = "D2004";
	/// An app-level token, which opens a socket and nothing else.
	pub const APP_TOKEN: &'static str = "xapp-1-mock-credential-app";
	/// The most a page of a listing holds, fewer than are asked for, as
	/// <https://docs.slack.dev/apis/web-api/pagination> allows.
	const PAGE: usize = 2;
	/// The arguments read of a url or a form, whichever the method.
	const PARAMS: [&'static str; 9] = [
		"channel", "cursor", "file", "filename", "length", "limit", "oldest",
		"ts", "user",
	];

	/// The time of the message made `index` seconds in.
	pub fn ts(index: u64) -> String {
		format!("{}.000100", 1_600_000_000 + index)
	}

	fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap() }

	/// What the app sent, with the channel each is in.
	pub fn sent(&self) -> Vec<(String, Json)> {
		self.state()
			.messages
			.iter()
			.filter(|(_, message)| message["user"] == Self::BOT)
			.cloned()
			.collect()
	}

	pub fn opened(&self) -> usize { self.state().opened }

	/// Install the app without `files:read`.
	pub fn without_files_read(&self) { self.state().lacks_files_read = true; }

	/// Make `channel` one of limited access, its history shut to the app.
	pub fn limits(&self, channel: &str) {
		self.state().limited.insert(channel.to_string());
	}

	/// Billy says `text`, beneath `thread` where there is one.
	pub fn says(&self, text: &str, thread: Option<&str>) -> String {
		self.state()
			.say(Self::GENERAL, Self::BILLY, text, thread, Vec::new())
	}

	/// The app says `text`.
	pub fn answers(&self, text: &str) -> String {
		self.state()
			.say(Self::GENERAL, Self::BOT, text, None, Vec::new())
	}

	pub fn ids() -> VendorThreadMockIds {
		let thread = |id: &str| VendorThreadId::parse(id).unwrap();
		let actor = |id: &str| VendorActor::id("slack", id).unwrap();
		let post = |index: u64| VendorPostId::parse(&Self::ts(index)).unwrap();
		VendorThreadMockIds {
			thread: thread(Self::GENERAL),
			posts: (1..=30).chain(131..=230).map(post).collect(),
			file: Some((post(2), b"\x89PNG\r\n\x1a\nmock".to_vec())),
			threads: [Self::GENERAL, Self::OWN, Self::GROUP, Self::DIRECT]
				.map(thread)
				.to_vec(),
			actors: [Self::BOT, Self::BILLY, Self::OTHER_BOT]
				.map(actor)
				.to_vec(),
			person: actor(Self::ROBIN),
		}
	}

	// ---- the objects ----

	/// <https://docs.slack.dev/reference/objects/user-object>
	fn user(id: &str) -> Option<Json> {
		let (name, is_bot) = match id {
			Self::BOT => ("beetbot", true),
			Self::BILLY => ("billy", false),
			Self::ROBIN => ("robin", false),
			Self::OTHER_BOT => ("otherbot", true),
			_ => return None,
		};
		json!({
			"id": id,
			"team_id": Self::TEAM,
			"name": name,
			"deleted": false,
			"color": "9f69e7",
			"real_name": name,
			"tz": "America/New_York",
			"profile": {
				"avatar_hash": "ge3b51ca72de",
				"real_name": name,
				"display_name": "",
				"team": Self::TEAM,
			},
			"is_admin": false,
			"is_bot": is_bot,
			"updated": 1_502_138_686,
			"is_app_user": false,
		})
		.xsome()
	}

	/// <https://docs.slack.dev/reference/objects/conversation-object>, as
	/// <https://docs.slack.dev/reference/methods/users.conversations> lists
	/// one.
	fn channel(id: &str, name: Option<&str>, kind: &str) -> Json {
		let mut channel = json!({
			"id": id,
			"created": 1_449_252_889,
			"is_channel": kind == "channel",
			"is_group": kind == "private",
			"is_im": kind == "im",
			"is_mpim": kind == "mpim",
			"is_private": kind != "channel",
			"is_archived": false,
			"is_org_shared": false,
		});
		match name {
			Some(name) => channel["name"] = json!(name),
			None => channel["user"] = json!(Self::BILLY),
		}
		channel
	}

	// ---- the replies ----

	/// "a `200 OK`" with `ok` false, as
	/// <https://docs.slack.dev/apis/web-api#responses> has it.
	fn error(code: &str) -> Response {
		Response::with_json(&json!({ "ok": false, "error": code })).unwrap()
	}

	/// `items` as a page under `name`, its cursor where it goes on, by
	/// <https://docs.slack.dev/apis/web-api/pagination>.
	fn page(
		name: &str,
		items: &[Json],
		params: &BTreeMap<String, String>,
		most: usize,
	) -> Response {
		let limit = params
			.get("limit")
			.and_then(|limit| limit.parse::<usize>().ok())
			.unwrap_or(100)
			.min(most);
		let start = match params.get("cursor") {
			None => 0,
			Some(cursor) => {
				match cursor
					.strip_prefix("next:")
					.and_then(|start| start.parse::<usize>().ok())
				{
					Some(start) => start,
					None => return Self::error("invalid_cursor"),
				}
			}
		};
		let end = (start + limit).min(items.len());
		let next = match end < items.len() {
			true => format!("next:{end}"),
			false => String::new(),
		};
		Response::with_json(&json!({
			"ok": true,
			name: items[start.min(end)..end],
			"response_metadata": { "next_cursor": next },
		}))
		.unwrap()
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let authorization =
			parts.headers.first_raw("authorization").unwrap_or_default();
		if parts.url().host() == Some("files.slack.com") {
			return self.file(parts, &path, authorization, body);
		}
		let ["api", method] = path.as_slice() else {
			return Response::from_status(StatusCode::NOT_FOUND).xok();
		};
		// 1. whose token it is
		let Some(token) = authorization.strip_prefix("Bearer ") else {
			return Self::error("not_authed").xok();
		};
		if token.starts_with("xapp-") != (*method == "apps.connections.open") {
			return Self::error("not_allowed_token_type").xok();
		}
		// 2. its arguments: in the url of a read, else a form or json, by
		// https://docs.slack.dev/apis/web-api#post-bodies
		let is_read = *parts.method() == HttpMethod::Get;
		if is_read && !body.is_empty() {
			return Response::from_status(StatusCode::BAD_REQUEST).xok();
		}
		let content_type =
			parts.headers.first_raw("content-type").unwrap_or_default();
		let is_json = content_type.starts_with("application/json");
		let json = match is_json {
			true => serde_json::from_slice::<Json>(body)?,
			false => Json::Null,
		};
		let asked = match is_read || is_json {
			true => parts.clone(),
			false => {
				Request::get("form")
					.with_query_string(core::str::from_utf8(body)?)
					.into_parts()
					.0
			}
		};
		let params = Self::PARAMS
			.iter()
			.filter_map(|name| {
				let value = asked.get_param(name)?;
				(name.to_string(), value.to_string()).xsome()
			})
			.collect::<BTreeMap<_, _>>();
		// 3. what it answers, a method that takes no json seeing no argument
		// in any
		let mut state = self.state();
		match (is_read, *method) {
			(false, "auth.test") => state.auth_test(),
			(false, "apps.connections.open") => {
				state.opened += 1;
				// nobody's, so a test connects nowhere
				Response::with_json(&json!({
					"ok": true,
					"url": "wss://127.0.0.1:1/link/?ticket=12348&app_id=5678",
				}))
			}
			(true, "users.info") => {
				match params.get("user").and_then(|user| Self::user(user)) {
					Some(user) => Response::with_json(
						&json!({ "ok": true, "user": user }),
					),
					None => Self::error("user_not_found").xok(),
				}
			}
			(true, "users.conversations") => {
				Self::page("channels", &state.channels, &params, Self::PAGE)
					.xok()
			}
			// its scope, by
			// https://docs.slack.dev/reference/methods/files.info
			(true, "files.info") if state.lacks_files_read => {
				Response::with_json(&json!({
					"ok": false,
					"error": "missing_scope",
					"needed": "files:read",
					"provided": "chat:write,files:write",
				}))
			}
			(true, "files.info") => {
				match params.get("file").and_then(|id| state.files.get(id)) {
					Some((file, _)) => Response::with_json(
						&json!({ "ok": true, "file": file }),
					),
					None => Self::error("file_not_found").xok(),
				}
			}
			(false, "files.getUploadURLExternal") => state.upload(&params),
			(false, "files.completeUploadExternal") => state.share(&json),
			(false, "conversations.open") => state.open(&json),
			(true, method) if method.starts_with("conversations.") => {
				state.conversation(method, &params)
			}
			(false, method) => state.write(method, &json),
			(true, _) => Self::error("unknown_method").xok(),
		}
	}

	/// A file's bytes, and the address it is uploaded to, by
	/// <https://docs.slack.dev/messaging/working-with-files>.
	fn file(
		&self,
		parts: &RequestParts,
		path: &[&str],
		authorization: &str,
		body: &[u8],
	) -> Result<Response> {
		let mut state = self.state();
		match (*parts.method(), path) {
			(HttpMethod::Get, ["files-pri", id, _]) => {
				if !authorization.starts_with("Bearer ") {
					// a page to sign in with, assumed
					return Response::ok().with_body("<html>sign in").xok();
				}
				let id = id.rsplit('-').next().unwrap_or_default();
				match state.files.get(id) {
					Some((_, bytes)) => {
						Response::ok().with_body(bytes.clone()).xok()
					}
					None => Response::from_status(StatusCode::NOT_FOUND).xok(),
				}
			}
			// "Slack returns an HTTP 200 if the upload is successful"
			(HttpMethod::Post, ["upload", "v1", id]) => {
				if !authorization.is_empty() {
					bevybail!("an upload's address wants no token");
				}
				let Some((file, bytes)) = state.files.get_mut(*id) else {
					return Response::from_status(StatusCode::NOT_FOUND).xok();
				};
				if file["size"] != json!(body.len()) {
					return Response::from_status(StatusCode::BAD_REQUEST)
						.xok();
				}
				*bytes = body.to_vec();
				Response::ok()
					.with_body(format!("OK - {}", body.len()))
					.xok()
			}
			_ => Response::from_status(StatusCode::NOT_FOUND).xok(),
		}
	}
}

impl State {
	/// Say something, answering when.
	fn say(
		&mut self,
		channel: &str,
		user: &str,
		text: &str,
		thread: Option<&str>,
		files: Vec<Json>,
	) -> String {
		self.made += 1;
		let ts = SlackMock::ts(self.made);
		// https://docs.slack.dev/reference/events/message
		let mut message = json!({
			"type": "message",
			"user": user,
			"text": text,
			"ts": ts,
		});
		if !files.is_empty() {
			message["files"] = files.into();
		}
		if user == SlackMock::BOT {
			message["bot_id"] = json!("B2150000000");
		}
		if let Some(parent_ts) = thread {
			message["thread_ts"] = json!(parent_ts);
			let parent = self
				.messages
				.iter_mut()
				.map(|(_, message)| message)
				.find(|message| message["ts"] == parent_ts)
				.unwrap();
			message["parent_user_id"] = parent["user"].clone();
			let replies = parent["reply_count"].as_u64().unwrap_or_default();
			parent["thread_ts"] = json!(parent_ts);
			parent["reply_count"] = json!(replies + 1);
			parent["latest_reply"] = json!(ts);
		}
		self.messages.push((channel.to_string(), message));
		ts
	}

	/// <https://docs.slack.dev/reference/methods/auth.test>
	fn auth_test(&self) -> Result<Response> {
		// every http reply says when it was made
		let now = Timestamp::from_secs(1_600_000_001 + self.made as i64);
		Response::with_json(&json!({
			"ok": true,
			"url": "https://subarachnoid.slack.com/",
			"team": "Subarachnoid Workspace",
			"user": "beetbot",
			"team_id": SlackMock::TEAM,
			"user_id": SlackMock::BOT,
			"bot_id": "B2150000000",
		}))?
		.with_header("date", &now.format_rfc2822())
		.xok()
	}

	fn has(&self, channel: &str) -> bool {
		self.channels.iter().any(|held| held["id"] == channel)
	}

	/// The methods that read one.
	fn conversation(
		&self,
		method: &str,
		params: &BTreeMap<String, String>,
	) -> Result<Response> {
		let id = params
			.get("channel")
			.map(String::as_str)
			.unwrap_or_default();
		let Some(channel) =
			self.channels.iter().find(|channel| channel["id"] == id)
		else {
			return SlackMock::error("channel_not_found").xok();
		};
		let held = self
			.messages
			.iter()
			.filter(|(channel, _)| channel == id)
			.map(|(_, message)| message);
		match method {
			// https://docs.slack.dev/reference/methods/conversations.info
			"conversations.info" => {
				Response::with_json(&json!({ "ok": true, "channel": channel }))
			}
			// https://docs.slack.dev/reference/methods/conversations.members
			"conversations.members" => {
				let members =
					[SlackMock::BOT, SlackMock::BILLY, SlackMock::OTHER_BOT]
						.map(|member| json!(member));
				SlackMock::page("members", &members, params, SlackMock::PAGE)
					.xok()
			}
			// newest first, a reply being in no history unless it was also
			// sent to the channel, by
			// https://docs.slack.dev/reference/methods/conversations.history
			// https://docs.slack.dev/reference/methods/conversations.history#errors
			"conversations.history" if self.limited.contains(id) => {
				SlackMock::error("channel_is_limited_access").xok()
			}
			"conversations.history" => {
				let messages = held
					.filter(|message| {
						message["thread_ts"].is_null()
							|| message["thread_ts"] == message["ts"]
							|| message["subtype"] == "thread_broadcast"
					})
					.rev()
					.cloned()
					.collect::<Vec<_>>();
				SlackMock::page("messages", &messages, params, 999).xok()
			}
			// oldest first and its parent before them, by
			// https://docs.slack.dev/reference/methods/conversations.replies
			"conversations.replies" => {
				let parent = params.get("ts").cloned().unwrap_or_default();
				let oldest = params
					.get("oldest")
					.and_then(|oldest| SlackTime::parse(oldest))
					.unwrap_or_default();
				let messages = held
					.filter(|message| {
						let ts = message["ts"].as_str().unwrap();
						ts == parent
							|| message["thread_ts"] == parent.as_str()
								&& SlackTime::parse(ts).unwrap() > oldest
					})
					.cloned()
					.collect::<Vec<_>>();
				match messages.is_empty() {
					true => SlackMock::error("thread_not_found").xok(),
					false => {
						SlackMock::page("messages", &messages, params, 1_000)
							.xok()
					}
				}
			}
			_ => SlackMock::error("unknown_method").xok(),
		}
	}

	/// <https://docs.slack.dev/reference/methods/conversations.open>
	fn open(&mut self, json: &Json) -> Result<Response> {
		let user = json["users"].as_str().unwrap_or_default().to_string();
		if SlackMock::user(&user).is_none() {
			return SlackMock::error("user_not_found").xok();
		}
		let held = self
			.channels
			.iter()
			.find(|channel| channel["user"] == user.as_str())
			.cloned();
		let channel = held.unwrap_or_else(|| {
			let mut channel =
				SlackMock::channel(&format!("D{user}"), None, "im");
			channel["user"] = json!(user);
			self.channels.push(channel.clone());
			channel
		});
		let channel = match json["return_im"] == true {
			true => channel,
			false => json!({ "id": channel["id"] }),
		};
		Response::with_json(&json!({ "ok": true, "channel": channel }))
	}

	/// The methods that write in one.
	fn write(&mut self, method: &str, json: &Json) -> Result<Response> {
		let channel = json["channel"].as_str().unwrap_or_default().to_string();
		if !self.has(&channel) {
			return SlackMock::error("channel_not_found").xok();
		}
		let ts = json["ts"].as_str().unwrap_or_default().to_string();
		let place = self.messages.iter().position(|(held, message)| {
			*held == channel && message["ts"] == ts.as_str()
		});
		let is_own = place.is_some_and(|place| {
			self.messages[place].1["user"] == SlackMock::BOT
		});
		match (method, place) {
			// https://docs.slack.dev/reference/methods/chat.postMessage
			("chat.postMessage", _) => {
				let text = json["text"].as_str().unwrap_or_default();
				if text.is_empty() {
					return SlackMock::error("no_text").xok();
				}
				let thread = json["thread_ts"].as_str();
				let ts = self.say(
					&channel,
					SlackMock::BOT,
					text,
					thread,
					Vec::new(),
				);
				let message = &self.messages.last().unwrap().1;
				Response::with_json(&json!({
					"ok": true,
					"channel": channel,
					"ts": ts,
					"message": message,
				}))
			}
			// https://docs.slack.dev/reference/methods/conversations.mark
			("conversations.mark", _) => {
				self.read.insert(channel, ts);
				Response::with_json(&json!({ "ok": true }))
			}
			(_, None) => SlackMock::error("message_not_found").xok(),
			// https://docs.slack.dev/reference/methods/chat.update
			("chat.update", Some(_)) if !is_own => {
				SlackMock::error("cant_update_message").xok()
			}
			("chat.update", Some(place)) => {
				let message = &mut self.messages[place].1;
				message["text"] = json["text"].clone();
				message["edited"] = json!({ "user": SlackMock::BOT, "ts": ts });
				Response::with_json(&json!({
					"ok": true,
					"channel": channel,
					"ts": ts,
					"text": json["text"],
				}))
			}
			// https://docs.slack.dev/reference/methods/chat.delete
			("chat.delete", Some(_)) if !is_own => {
				SlackMock::error("cant_delete_message").xok()
			}
			("chat.delete", Some(place)) => {
				self.messages.remove(place);
				Response::with_json(
					&json!({ "ok": true, "channel": channel, "ts": ts }),
				)
			}
			_ => SlackMock::error("unknown_method").xok(),
		}
	}

	/// Keep a file, by <https://docs.slack.dev/reference/objects/file-object>.
	fn keep(&mut self, name: &str, size: usize, bytes: Vec<u8>) -> Json {
		let id = format!("F{}", 8_001 + self.files.len());
		let team = SlackMock::TEAM;
		let file = json!({
			"id": id,
			"created": 1_531_763_342,
			"timestamp": 1_531_763_342,
			"name": name,
			"title": name,
			"mimetype": MediaType::from_path(name).to_string(),
			"size": size,
			"mode": "hosted",
			"is_external": false,
			"url_private": format!(
				"https://files.slack.com/files-pri/{team}-{id}/{name}"
			),
			"url_private_download": format!(
				"https://files.slack.com/files-pri/{team}-{id}/download/{name}"
			),
			"shares": {},
		});
		self.files.insert(id, (file.clone(), bytes));
		file
	}

	/// <https://docs.slack.dev/reference/methods/files.getUploadURLExternal>
	fn upload(
		&mut self,
		params: &BTreeMap<String, String>,
	) -> Result<Response> {
		let (Some(name), Some(length)) =
			(params.get("filename"), params.get("length"))
		else {
			return SlackMock::error("missing_argument").xok();
		};
		let file = self.keep(name, length.parse()?, Vec::new());
		let id = file["id"].as_str().unwrap();
		Response::with_json(&json!({
			"ok": true,
			"upload_url": format!("https://files.slack.com/upload/v1/{id}"),
			"file_id": id,
		}))
	}

	/// <https://docs.slack.dev/reference/methods/files.completeUploadExternal>,
	/// whose answer says no more than each file's id and title.
	fn share(&mut self, json: &Json) -> Result<Response> {
		let channel =
			json["channel_id"].as_str().unwrap_or_default().to_string();
		if !self.has(&channel) {
			return SlackMock::error("channel_not_found").xok();
		}
		let ids = json["files"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(|file| file["id"].as_str())
			.map(str::to_string)
			.collect::<Vec<_>>();
		if ids.iter().any(|id| {
			self.files.get(id).is_none_or(|(_, bytes)| bytes.is_empty())
		}) {
			return SlackMock::error("file_not_found").xok();
		}
		let files = ids
			.iter()
			.map(|id| self.files[id].0.clone())
			.collect::<Vec<_>>();
		let ts = self.say(
			&channel,
			SlackMock::BOT,
			json["initial_comment"].as_str().unwrap_or_default(),
			json["thread_ts"].as_str(),
			files,
		);
		for id in &ids {
			let file = &mut self.files.get_mut(id).unwrap().0;
			file["shares"] = json!({ "public": { &channel: [{
				"reply_users": [],
				"reply_users_count": 0,
				"reply_count": 0,
				"ts": ts,
				"channel_name": "general",
				"team_id": SlackMock::TEAM,
			}] } });
		}
		let answered = ids
			.iter()
			.map(|id| json!({ "id": id, "title": self.files[id].0["title"] }))
			.collect::<Vec<_>>();
		Response::with_json(&json!({ "ok": true, "files": answered }))
	}
}

impl Default for SlackMock {
	fn default() -> Self {
		let mut state = State {
			channels: vec![
				Self::channel(Self::GENERAL, Some("general"), "channel"),
				Self::channel(Self::OWN, Some("beetbot"), "private"),
				Self::channel(
					Self::GROUP,
					Some("mpdm-billy--robin--beetbot-1"),
					"mpim",
				),
				Self::channel(Self::DIRECT, None, "im"),
			],
			messages: Vec::new(),
			files: default(),
			made: 0,
			opened: 0,
			read: default(),
			lacks_files_read: false,
			limited: default(),
		};
		for index in 1..=230 {
			let text = format!("said {index}");
			state.say(Self::GENERAL, Self::BILLY, &text, None, Vec::new());
			// a hundred who joined, by
			// https://docs.slack.dev/reference/events/message/channel_join
			if (31..=130).contains(&index) {
				let message = &mut state.messages.last_mut().unwrap().1;
				message["subtype"] = json!("channel_join");
				message["text"] = json!("<@U4004> has joined the channel");
			}
		}
		let bytes = b"\x89PNG\r\n\x1a\nmock".to_vec();
		let file = state.keep("cat.png", bytes.len(), bytes);
		state.messages[1].1["files"] = json!([file]);
		Self(Arc::new(Mutex::new(state)))
	}
}

impl VendorMock for SlackMock {
	fn install(&self, app: &mut App) { app.add_plugins(SlackPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			this.reply(&parts, &body)
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			// https://docs.slack.dev/reference/methods/chat.postMessage#errors
			MockRefusal::LapsedToken => Self::error("token_revoked"),
			MockRefusal::RefusedScope => Response::with_json(&json!({
				"ok": false,
				"error": "missing_scope",
				"needed": "channels:history",
				"provided": "chat:write",
			}))
			.unwrap(),
			MockRefusal::Forbidden => Self::error("not_in_channel"),
			MockRefusal::NotFound => Self::error("channel_not_found"),
			MockRefusal::Unavailable => Self::error("service_unavailable"),
			// https://docs.slack.dev/apis/web-api/rate-limits, which shows no
			// body
			MockRefusal::Throttled { wait } => {
				Response::from_status(StatusCode::TOO_MANY_REQUESTS)
					.with_header("retry-after", &wait.as_secs().to_string())
			}
			// it counts by the minute alone, and a time never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.says("<@UBOT> hello", None);
		}
	}
}

/// An app whose posts are watched, with no socket.
pub(crate) const SCENE: &str = r#"
<SlackAccount bx:ref="work" name="work" secret="BOT_SLACK"/>
<Router>
	<Slack account=$entity:work watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: SlackMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.run(SCENE, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	run(default(), async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), SlackMock::ids()).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_posts_conform() {
	run(default(), async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// The thread beneath a message is one of its own: sent to, read whole, and
/// what is said in it found while no socket is open, however old its parent.
#[beet::test(timeout_ms = 30_000)]
async fn a_thread_beneath_a_message_is_its_own() {
	let mock = SlackMock::default();
	let slack = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let feed = scene.feed("posts").await?;
		feed.pass().await?.landed.xpect_eq(0);
		// 1. a reply of the account's, which is no post of the channel
		let parent = SlackMock::ts(200);
		let thread = SlackIds::thread(SlackMock::GENERAL, Some(&parent))?;
		let sent = threads
			.send(
				thread.clone(),
				vec!["an answer".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		// 2. one of a person's to it, which lands in it
		slack.says("<@UBOT> thanks", Some(&parent));
		feed.pass().await?.landed.xpect_eq(1);
		feed.pass().await?.landed.xpect_eq(1);
		// 3. read whole, the message it hangs from first
		let held = threads.history(thread.clone(), None).await?;
		held.next.is_none().xpect_true();
		held.items
			.iter()
			.map(|post| post.text.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["said 200", "an answer", "thanks"]);
		held.items[0].thread.clone().xpect_eq(Some(thread.clone()));
		held.items[1].id.clone().xpect_eq(sent[0].clone());
		let newest = threads
			.history(SlackIds::thread(SlackMock::GENERAL, None)?, None)
			.await?;
		newest
			.items
			.iter()
			.any(|post| post.id == sent[0])
			.xpect_false();
		// 4. an answer to the account's own words is to it
		let said = threads
			.send(
				SlackIds::thread(SlackMock::GENERAL, None)?,
				vec!["a question".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		slack.says("yes", Some(said[0].as_str()));
		feed.pass().await?.landed.xpect_eq(2);
		// 5. Slack marks only a channel
		threads
			.mark_read(thread, sent[0].clone())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("never a thread");
		OK
	})
	.await;
}

/// The files are in their message before it is asked for, so failing to ask is
/// no refusal of the send. Asking takes `files:read`, by
/// <https://docs.slack.dev/reference/methods/files.info>.
#[beet::test(timeout_ms = 30_000)]
async fn a_file_sent_and_not_found_again_is_unknown() {
	Slack::scopes()
		.into_iter()
		.find(|need| need.used_by == "vendor-threads/send")
		.unwrap()
		.any_of[0]
		.contains("files:read")
		.xpect_true();
	let mock = SlackMock::default();
	let slack = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		slack.without_files_read();
		let file = IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![1, 2, 3],
			file_stem: None,
		};
		let err = threads
			.send(
				SlackIds::thread(SlackMock::GENERAL, None)?,
				vec![file],
				None,
				CallToken::mint(),
			)
			.await
			.unwrap_err();
		slack.sent().len().xpect_eq(1);
		err.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		OK
	})
	.await;
}

/// A channel of limited access is passed over, and the rest are read.
#[beet::test(timeout_ms = 30_000)]
async fn a_closed_channel_stops_no_other() {
	let mock = SlackMock::default();
	let slack = mock.clone();
	run(mock, async move |scene| {
		let feed = scene.feed("posts").await?;
		feed.pass().await?.landed.xpect_eq(0);
		slack.limits(SlackMock::OWN);
		slack.says("<@UBOT> hello", None);
		feed.pass().await?.landed.xpect_eq(1);
		OK
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: what is said to the app is
/// answered in the channel it was said in, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_mention_is_answered() {
	const CHATBOT: &str = r#"
<SlackAccount bx:ref="work" name="work" secret="BOT_SLACK"/>
<Router>
	<ChangeRoutes/>
	<Slack account=$entity:work watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = SlackMock::default();
	let slack = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			// 1. the thread the example ships, its model scripted
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			// 2. a poll from now, then a mention
			let poll = || Request::get("changes/poll");
			router.exchange(poll()).await.into_result().await?;
			slack.says("<@UBOT> hello", None);
			router.exchange(poll()).await.into_result().await?;
			for _ in 0..500 {
				if !slack.sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// 3. nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = slack.sent();
			sent.len().xpect_eq(1);
			sent[0].0.as_str().xpect_eq(SlackMock::GENERAL);
			sent[0].1["text"]
				.as_str()
				.unwrap()
				.xpect_contains("you said:")
				.xpect_contains("hello");
			OK
		})
		.await
		.unwrap();
}
