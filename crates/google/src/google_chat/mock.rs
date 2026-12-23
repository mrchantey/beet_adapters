//! [`GoogleChatMock`], answering as the
//! [discovery document](https://chat.googleapis.com/$discovery/rest?version=v1)
//! and the
//! [reference](https://developers.google.com/workspace/chat/api/reference/rest)
//! have each method. Its refusals are of the form
//! [AIP-193](https://google.aip.dev/193) gives, the reference showing none.
//! What no page says is marked `assumed`.
use super::api::*;
use super::feed::*;
use super::markup::*;
use super::product::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The spaces of a pottery, as one of its people sees them.
#[derive(Clone)]
struct GoogleChatMock(Arc<Mutex<State>>);

struct State {
	spaces: Vec<Json>,
	/// Each message, the oldest first, one deleted staying as its tombstone.
	messages: Vec<Json>,
	/// Each event with its space, the oldest first.
	events: Vec<(String, Json)>,
	/// The message each `requestId` made.
	requests: HashMap<String, String>,
	/// Each file by its upload token and its resource name.
	files: HashMap<String, (String, Vec<u8>)>,
	/// How far each space and thread is read.
	read: BTreeMap<String, String>,
	made: usize,
}

#[derive(Clone, Copy)]
struct ChatRefusal(u16, &'static str, &'static str);

impl ChatRefusal {
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.");
	const DENIED: Self = Self(
		403,
		"PERMISSION_DENIED",
		"The caller does not have permission",
	);
	const INVALID: Self = Self(
		400,
		"INVALID_ARGUMENT",
		"Request contains an invalid argument.",
	);

	fn body(&self) -> Json {
		let Self(code, status, message) = self;
		json!({"error": {
			"code": code, "message": message, "status": status,
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		Response::with_json(body)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

type Answered = Result<Json, ChatRefusal>;

impl GoogleChatMock {
	const ANN: &'static str = "1100";
	const ROBIN: &'static str = "1200";
	const WREN: &'static str = "1300";
	const BOT: &'static str = "1900";
	const STUDIO: &'static str = "AAQAstudio";
	const KILN: &'static str = "AAQAkiln";
	const GROUP: &'static str = "AAQAgroup";
	const DIRECT: &'static str = "robinAAAAE";
	/// Said in last a year ago.
	const DORMANT: &'static str = "AAQAdormant";
	/// The most on a page of a listing, the service being free to give fewer
	/// than are asked for.
	const PAGE: usize = 2;
	const PICTURE: &'static [u8] = b"\x89PNG\r\n\x1a\nmock";

	fn new() -> Self {
		let space = |id: &str, name: Option<&str>, kind: &str| {
			let mut space = json!({
				"name": format!("spaces/{id}"),
				"spaceType": kind,
				"spaceHistoryState": "HISTORY_ON",
				"lastActiveTime": Timestamp::now().format_iso8601(),
			});
			if let Some(name) = name {
				space["displayName"] = name.into();
			}
			space
		};
		let mut dormant = space(Self::DORMANT, Some("Dormant"), "SPACE");
		dormant["lastActiveTime"] = "2020-01-01T00:00:00.000000Z".into();
		let mut state = State {
			spaces: vec![
				space(Self::STUDIO, Some("Studio"), "SPACE"),
				space(Self::KILN, Some("Kiln"), "SPACE"),
				space(Self::GROUP, None, "GROUP_CHAT"),
				space(Self::DIRECT, None, "DIRECT_MESSAGE"),
				dormant,
			],
			messages: Vec::new(),
			events: Vec::new(),
			requests: default(),
			files: default(),
			read: default(),
			made: 0,
		};
		// a page of answers beneath the thirtieth, which a history of the space
		// leaves out
		for index in 1..=230 {
			let thread = (31..=130).contains(&index).then(|| Self::id(30));
			let text = format!("said {index}");
			state.say(Self::STUDIO, Self::ROBIN, &text, thread.as_deref());
			let time = format!(
				"2026-03-01T09:{:02}:{:02}.250125Z",
				index / 60,
				index % 60
			);
			state.messages.last_mut().unwrap()["createTime"] = time.into();
		}
		state.events.clear();
		let file = state.keep(Self::STUDIO, "cup.png", Self::PICTURE.to_vec());
		state.messages[1]["attachment"] = json!([State::attachment(&file)]);
		Self(Arc::new(Mutex::new(state)))
	}

	fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap() }

	/// The part of a name that a message made `index`th has twice, the first
	/// being its thread's, as `spaces/AAAAAAAAAAA/messages/BBBBBBBBBBB.BBBBBBBBBBB`
	/// is given for an example.
	fn id(index: usize) -> String { format!("m{index:04}") }

	fn ids() -> VendorThreadMockIds {
		let thread = |id: &str| ChatIds::thread(id, None).unwrap();
		let post = |index: usize| {
			let id = Self::id(index);
			VendorPostId::parse(&format!("{id}.{id}")).unwrap()
		};
		VendorThreadMockIds {
			thread: thread(Self::STUDIO),
			posts: (1..=30).chain(131..=230).map(post).collect(),
			file: Some((post(2), Self::PICTURE.to_vec())),
			threads: [
				Self::STUDIO,
				Self::KILN,
				Self::GROUP,
				Self::DIRECT,
				Self::DORMANT,
			]
			.map(thread)
			.to_vec(),
			actors: [Self::ANN, Self::ROBIN, Self::WREN, Self::BOT, "1400"]
				.map(|id| ChatIds::actor(id).unwrap())
				.to_vec(),
			person: ChatIds::actor(Self::WREN).unwrap(),
		}
	}

	/// By <https://developers.google.com/workspace/chat/api/reference/rest/v1/User>.
	fn user(id: &str) -> Json {
		let name = match id {
			Self::ANN => "Ann Alder",
			Self::ROBIN => "Robin Reed",
			Self::WREN => "Wren Moss",
			Self::BOT => "Kiln Bot",
			// one never met
			_ => {
				return json!({"name": format!("users/{id}"), "type": "HUMAN"});
			}
		};
		let kind = match id == Self::BOT {
			true => "BOT",
			false => "HUMAN",
		};
		json!({
			"name": format!("users/{id}"),
			"displayName": name,
			"type": kind,
		})
	}

	fn members(space: &str) -> Vec<Json> {
		let ids: &[&str] = match space {
			Self::DIRECT => &[Self::ANN, Self::ROBIN],
			_ => &[Self::ANN, Self::ROBIN, Self::WREN, Self::BOT, "1400"],
		};
		ids.iter()
			.map(|id| {
				json!({
					"name": format!("spaces/{space}/members/{id}"),
					"state": "JOINED",
					"role": "ROLE_MEMBER",
					"member": Self::user(id),
				})
			})
			.collect()
	}

	/// A page of `items` from the one `pageToken` names, at most `most` of them.
	fn page(
		name: &str,
		items: Vec<Json>,
		parts: &RequestParts,
		most: usize,
	) -> Answered {
		let start = match parts.get_param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|token| token.parse::<usize>().ok())
				.ok_or(ChatRefusal::INVALID)?,
			None => 0,
		};
		let asked = parts
			.get_param("pageSize")
			.and_then(|size| size.parse::<usize>().ok())
			.unwrap_or(25);
		let rest = items.iter().skip(start);
		let page = rest.take(asked.min(most)).cloned().collect::<Vec<_>>();
		let end = start + page.len();
		// an empty list is left out, as the api leaves out every default
		let mut answer = json!({});
		if !page.is_empty() {
			answer[name] = page.into();
		}
		if end < items.len() {
			answer["nextPageToken"] = format!("page-{end}").into();
		}
		Ok(answer)
	}

	/// Said by `sender`, answering the id.
	fn says(&self, space: &str, sender: &str, text: &str) -> String {
		self.state().say(space, sender, text, None)
	}

	/// `text` with a mention of the account before it.
	fn to_ann(text: &str) -> String {
		format!("<chat-user data-user=\"users/{}\"> {text}", Self::ANN)
	}

	/// The watch of the account, over this mock.
	fn feed(&self) -> ChatPosts {
		let transport = MockTransport::new(self.clone()).transport();
		let client = |base: &str| {
			ApiClient::new(
				GoogleChat::ID,
				Url::parse(base).unwrap(),
				Arc::new(NoAuth),
				GoogleReader,
			)
			.with_transport(transport.clone())
		};
		ChatPosts::new(ChatApi::new(
			client("https://chat.googleapis.com/"),
			client("https://www.googleapis.com/"),
			"office",
		))
	}

	/// What the feed tells of `space` once `happens`, asked for from before
	/// it.
	async fn told(&self, happens: impl FnOnce(&mut State)) -> Vec<PostArrival> {
		let feed = self.feed();
		let start = feed.start().await.unwrap();
		happens(&mut self.state());
		let ChangePoll::Changes { changes, .. } =
			feed.poll(start).await.unwrap()
		else {
			panic!("nothing lapsed");
		};
		changes
			.iter()
			.map(|change| PostArrival::from_change(change).unwrap())
			.collect()
	}

	/// Only what is asked for in Markdown reads as this adapter has it.
	fn is_markdown(syntax: Option<&str>) -> Result<(), ChatRefusal> {
		match syntax == Some(ChatMarkup::SYNTAX) {
			true => Ok(()),
			false => Err(ChatRefusal::INVALID),
		}
	}

	fn reply(&self, request: &Request, body: &[u8]) -> Answered {
		let parts = request.parts();
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| ChatRefusal::INVALID)
		};
		let mut state = self.state();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		match (*parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["oauth2", "v2", "userinfo"]) => {
				Ok(json!({"id": Self::ANN, "email": "ann@example.com"}))
			}
			(HttpMethod::Get, ["v1", "spaces"]) => {
				Self::page("spaces", state.spaces.clone(), parts, Self::PAGE)
			}
			(HttpMethod::Post, ["v1", "spaces:setup"]) => state.set_up(json()?),
			(HttpMethod::Patch, ["v1", "users", "me", "spaces", rest @ ..]) => {
				let name = rest.join("/");
				let is_state = matches!(
					rest,
					[_, "spaceReadState"]
						| [_, "threads", _, "threadReadState"]
				);
				let json = json()?;
				let time = json["lastReadTime"].as_str();
				let (true, Some(time), Some("lastReadTime")) =
					(is_state, time, parts.get_param("updateMask"))
				else {
					return Err(ChatRefusal::INVALID);
				};
				state.read.insert(name, time.into());
				Ok(json)
			}
			(method, ["v1", "spaces", space, rest @ ..]) => {
				if !state.has(space) {
					return Err(ChatRefusal::NOT_FOUND);
				}
				match (method, rest) {
					(HttpMethod::Get, ["members"]) => Self::page(
						"memberships",
						Self::members(space),
						parts,
						Self::PAGE,
					),
					(HttpMethod::Get, ["messages"]) => {
						Self::is_markdown(parts.get_param("markupSyntax"))?;
						state.list(space, parts)
					}
					(HttpMethod::Post, ["messages"]) => {
						state.create(space, parts, json()?)
					}
					(HttpMethod::Get, ["messages", id]) => {
						Self::is_markdown(parts.get_param("markupSyntax"))?;
						state
							.position(space, id)
							.map(|index| state.messages[index].clone())
							.ok_or(ChatRefusal::NOT_FOUND)
					}
					(HttpMethod::Patch, ["messages", id]) => {
						let json = json()?;
						Self::is_markdown(json["markupSyntax"].as_str())?;
						if parts.get_param("updateMask") != Some("text") {
							return Err(ChatRefusal::INVALID);
						}
						let index = state.own(space, id)?;
						let text = json["text"].as_str().unwrap_or_default();
						state.edit(index, text);
						Ok(state.messages[index].clone())
					}
					(HttpMethod::Delete, ["messages", id]) => {
						let index = state.own(space, id)?;
						let thread = &state.messages[index]["thread"]["name"];
						let has_replies = state.messages.iter().any(|held| {
							held["thread"]["name"] == *thread
								&& held["threadReply"] == true
								&& held["deleteTime"].is_null()
						});
						// "if a message has threaded replies, deletion fails"
						if state.messages[index]["threadReply"] != true
							&& has_replies
						{
							return Err(ChatRefusal::INVALID);
						}
						state.delete(index);
						Ok(json!({}))
					}
					(HttpMethod::Get, ["spaceEvents"]) => {
						state.events(space, parts)
					}
					_ => Err(ChatRefusal::NOT_FOUND),
				}
			}
			(
				HttpMethod::Post,
				["upload", "v1", "spaces", space, "attachments:upload"],
			) => state.upload(space, request, body),
			_ => Err(ChatRefusal::NOT_FOUND),
		}
	}

	/// The bytes of a file, where that is what is asked for.
	fn file(&self, request: &Request) -> Option<Response> {
		let path = request.url().path();
		let ["v1", "media", name @ ..] =
			&*path.iter().map(SmolStr::as_str).collect::<Vec<_>>()
		else {
			return None;
		};
		let state = self.state();
		let (media_type, bytes) = state.files.get(&name.join("/"))?;
		(request.get_param("alt") == Some("media")).then(|| {
			Response::ok_body(
				bytes.clone(),
				MediaType::from_content_type(media_type),
			)
		})
	}
}

impl State {
	fn has(&self, space: &str) -> bool {
		let name = format!("spaces/{space}");
		self.spaces.iter().any(|held| held["name"] == name)
	}

	/// The message `id` of `space`, unless it is deleted.
	fn position(&self, space: &str, id: &str) -> Option<usize> {
		let name = format!("spaces/{space}/messages/{id}");
		self.messages.iter().position(|held| {
			held["name"] == name && held["deleteTime"].is_null()
		})
	}

	/// One of the account's, whoever else's being refused.
	fn own(&self, space: &str, id: &str) -> Result<usize, ChatRefusal> {
		let index = self.position(space, id).ok_or(ChatRefusal::NOT_FOUND)?;
		let ann = format!("users/{}", GoogleChatMock::ANN);
		match self.messages[index]["sender"]["name"] == ann {
			true => Ok(index),
			false => Err(ChatRefusal::DENIED),
		}
	}

	/// Make a message, in `thread` where there is one, and tell of it.
	fn say(
		&mut self,
		space: &str,
		sender: &str,
		text: &str,
		thread: Option<&str>,
	) -> String {
		self.made += 1;
		let id = GoogleChatMock::id(self.made);
		let id = format!("{}.{id}", thread.unwrap_or(&id));
		let parent = id.split('.').next().unwrap();
		// "Matches `<chat-user data-user="users/123456789012345678901">`"
		let annotations = text
			.split("<chat-user data-user=\"users/")
			.skip(1)
			.filter_map(|after| after.split('"').next())
			.map(|user| {
				json!({
					"type": "USER_MENTION",
					"startIndex": 0,
					"length": 4,
					"userMention": {
						"user": GoogleChatMock::user(user),
						"type": "MENTION",
					},
				})
			})
			.collect::<Vec<_>>();
		let mut message = json!({
			"name": format!("spaces/{space}/messages/{id}"),
			"sender": GoogleChatMock::user(sender),
			"createTime": Timestamp::now().format_iso8601(),
			"text": text,
			"formattedText": text,
			"thread": {
				"name": format!("spaces/{space}/threads/{parent}"),
			},
			"space": { "name": format!("spaces/{space}") },
		});
		if !annotations.is_empty() {
			message["annotations"] = annotations.into();
		}
		if thread.is_some() {
			message["threadReply"] = true.into();
		}
		self.messages.push(message.clone());
		self.tell(space, "created", "messageCreatedEventData", message);
		id
	}

	fn edit(&mut self, index: usize, text: &str) {
		let message = &mut self.messages[index];
		message["text"] = text.into();
		message["formattedText"] = text.into();
		message["lastUpdateTime"] = Timestamp::now().format_iso8601().into();
		let message = message.clone();
		let space = Self::space_of(&message);
		self.tell(&space, "updated", "messageUpdatedEventData", message);
	}

	/// Leave its "deleted time and metadata about [its] deletion".
	fn delete(&mut self, index: usize) {
		let message = &mut self.messages[index];
		for said in ["text", "formattedText", "annotations", "attachment"] {
			message.as_object_mut().unwrap().remove(said);
		}
		message["deleteTime"] = Timestamp::now().format_iso8601().into();
		message["deletionMetadata"] = json!({"deletionType": "CREATOR"});
		// "Only the `name`, `createTime`, and `deletionMetadata` fields are
		// populated"
		let told = json!({
			"name": message["name"],
			"createTime": message["createTime"],
			"deletionMetadata": message["deletionMetadata"],
		});
		let space = Self::space_of(message);
		self.tell(&space, "deleted", "messageDeletedEventData", told);
	}

	fn space_of(message: &Json) -> String {
		let name = message["name"].as_str().unwrap();
		name.split('/').nth(1).unwrap().to_string()
	}

	fn tell(&mut self, space: &str, kind: &str, field: &str, message: Json) {
		let index = self.events.len();
		self.events.push((
			space.to_string(),
			json!({
				"name": format!("spaces/{space}/spaceEvents/e{index}"),
				"eventTime": Timestamp::now().format_iso8601(),
				"eventType": format!("google.workspace.chat.message.v1.{kind}"),
				field: { "message": message },
			}),
		));
	}

	/// By
	/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages/list>.
	fn list(&self, space: &str, parts: &RequestParts) -> Answered {
		let prefix = format!("spaces/{space}/messages/");
		let mut found = self
			.messages
			.iter()
			.filter(|held| held["name"].as_str().unwrap().starts_with(&prefix))
			.filter(|held| {
				parts.get_param("showDeleted") == Some("true")
					|| held["deleteTime"].is_null()
			})
			.cloned()
			.collect::<Vec<_>>();
		for wanted in parts
			.get_param("filter")
			.into_iter()
			.flat_map(|filter| filter.split(" AND "))
		{
			// it compares by time, and a name whole
			let bound = |time: &str| {
				Timestamp::parse_iso8601(time.trim_matches('"'))
					.map(|time| time.millis())
					.ok_or(ChatRefusal::INVALID)
			};
			let made = |held: &Json| {
				bound(held["createTime"].as_str().unwrap()).unwrap_or_default()
			};
			if let Some(name) = wanted.strip_prefix("thread.name = ") {
				found.retain(|held| held["thread"]["name"] == name);
			} else if let Some(time) = wanted.strip_prefix("createTime > ") {
				let time = bound(time)?;
				found.retain(|held| made(held) > time);
			} else if let Some(time) = wanted.strip_prefix("createTime < ") {
				let time = bound(time)?;
				found.retain(|held| made(held) < time);
			} else {
				return Err(ChatRefusal::INVALID);
			}
		}
		match parts.get_param("orderBy") {
			None | Some("createTime ASC") => {}
			Some("createTime DESC") => found.reverse(),
			Some(_) => return Err(ChatRefusal::INVALID),
		}
		GoogleChatMock::page("messages", found, parts, 1000)
	}

	/// By
	/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages/create>.
	fn create(
		&mut self,
		space: &str,
		parts: &RequestParts,
		json: Json,
	) -> Answered {
		// 1. "the request returns that message"
		let request = parts.get_param("requestId").map(str::to_string);
		if let Some(name) =
			request.as_ref().and_then(|id| self.requests.get(id))
		{
			return Ok(json!({ "name": name }));
		}
		GoogleChatMock::is_markdown(json["markupSyntax"].as_str())?;
		let text = json["text"].as_str().unwrap_or_default().to_string();
		if text.len() > 4096 {
			return Err(ChatRefusal::INVALID);
		}
		// 2. the thread it answers in, passed over where nothing says to
		let thread = match (
			json["thread"]["name"].as_str(),
			parts.get_param("messageReplyOption"),
		) {
			(Some(name), Some("REPLY_MESSAGE_OR_FAIL")) => {
				if !self
					.messages
					.iter()
					.any(|held| held["thread"]["name"] == name)
				{
					return Err(ChatRefusal::NOT_FOUND);
				}
				Some(ChatIds::last(name).to_string())
			}
			_ => None,
		};
		// 3. what it quotes: "if `last_update_time` doesn't match the latest
		// version of the quoted message, the request fails"
		let quote = &json["quotedMessageMetadata"];
		if let Some(name) = quote["name"].as_str() {
			let quoted = self
				.messages
				.iter()
				.find(|held| held["name"] == name)
				.ok_or(ChatRefusal::NOT_FOUND)?;
			let version = match quoted["lastUpdateTime"].is_null() {
				true => &quoted["createTime"],
				false => &quoted["lastUpdateTime"],
			};
			if quote["lastUpdateTime"] != *version {
				return Err(ChatRefusal::INVALID);
			}
		}
		// 4. its files, each as its upload answered it
		let mut attached = Vec::new();
		for file in json["attachment"].as_array().into_iter().flatten() {
			let token = file["attachmentDataRef"]["attachmentUploadToken"]
				.as_str()
				.and_then(|token| token.strip_prefix("upload-"))
				.filter(|token| self.files.contains_key(*token))
				.ok_or(ChatRefusal::INVALID)?;
			attached.push(Self::attachment(token));
		}
		if text.is_empty() && attached.is_empty() {
			return Err(ChatRefusal::INVALID);
		}
		let id = self.say(space, GoogleChatMock::ANN, &text, thread.as_deref());
		let message = self.messages.last_mut().unwrap();
		if !quote.is_null() {
			message["quotedMessageMetadata"] = quote.clone();
			message["quotedMessageMetadata"]["quoteType"] = "REPLY".into();
		}
		if !attached.is_empty() {
			message["attachment"] = attached.into();
		}
		let name = format!("spaces/{space}/messages/{id}");
		if let Some(request) = request {
			self.requests.insert(request, name);
		}
		Ok(message.clone())
	}

	/// Keep a file, answering its resource name, its form `assumed`.
	fn keep(&mut self, space: &str, name: &str, bytes: Vec<u8>) -> String {
		let id = format!("spaces/{space}/files={}/{name}", self.files.len());
		let media_type = MediaType::from_path(name).to_string();
		self.files.insert(id.clone(), (media_type, bytes));
		id
	}

	/// By
	/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages.attachments>.
	fn attachment(file: &str) -> Json {
		let name = ChatIds::last(file);
		json!({
			"name": "spaces/any/messages/any/attachments/any",
			"contentName": name,
			"contentType": MediaType::from_path(name).to_string(),
			"attachmentDataRef": { "resourceName": file },
			"source": "UPLOADED_CONTENT",
		})
	}

	/// By
	/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/media/upload>,
	/// its two parts as Drive's guide has them, Chat's showing none.
	fn upload(
		&mut self,
		space: &str,
		request: &Request,
		body: &[u8],
	) -> Answered {
		let boundary = request
			.headers
			.first_raw("content-type")
			.and_then(|sent| {
				sent.strip_prefix("multipart/related; boundary=")
					.map(|boundary| boundary.trim_matches('"').to_string())
			})
			.ok_or(ChatRefusal::INVALID)?;
		if request.get_param("uploadType") != Some("multipart") {
			return Err(ChatRefusal::INVALID);
		}
		let between = |start: usize, needle: &[u8]| {
			body[start..]
				.windows(needle.len())
				.position(|window| window == needle)
				.map(|offset| start + offset)
				.ok_or(ChatRefusal::INVALID)
		};
		let mark = format!("\r\n--{boundary}");
		let about = between(0, b"\r\n\r\n")? + 4;
		let about_end = between(about, mark.as_bytes())?;
		let file = between(about_end, b"\r\n\r\n")? + 4;
		let file_end = between(file, mark.as_bytes())?;
		let about = serde_json::from_slice::<Json>(&body[about..about_end])
			.map_err(|_| ChatRefusal::INVALID)?;
		let name = about["filename"].as_str().ok_or(ChatRefusal::INVALID)?;
		let id = self.keep(space, name, body[file..file_end].to_vec());
		Ok(json!({ "attachmentDataRef": {
			"resourceName": id,
			"attachmentUploadToken": format!("upload-{id}"),
		}}))
	}

	/// "If a DM already exists between two users, [..] the existing DM is
	/// returned."
	fn set_up(&mut self, json: Json) -> Answered {
		let member = &json["memberships"][0]["member"];
		let (Some("DIRECT_MESSAGE"), Some(user), Some("HUMAN")) = (
			json["space"]["spaceType"].as_str(),
			member["name"].as_str(),
			member["type"].as_str(),
		) else {
			return Err(ChatRefusal::INVALID);
		};
		let name = match ChatIds::last(user) {
			GoogleChatMock::ROBIN => {
				format!("spaces/{}", GoogleChatMock::DIRECT)
			}
			user => format!("spaces/direct{user}"),
		};
		if let Some(held) = self.spaces.iter().find(|held| held["name"] == name)
		{
			return Ok(held.clone());
		}
		let space = json!({"name": name, "spaceType": "DIRECT_MESSAGE"});
		self.spaces.push(space.clone());
		Ok(space)
	}

	/// By
	/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.spaceEvents/list>.
	fn events(&self, space: &str, parts: &RequestParts) -> Answered {
		let filter = parts.get_param("filter").ok_or(ChatRefusal::INVALID)?;
		let (since, kinds) =
			filter.split_once(" AND ").ok_or(ChatRefusal::INVALID)?;
		let since = since
			.strip_prefix("start_time=\"")
			.and_then(|since| since.strip_suffix('"'))
			.and_then(Timestamp::parse_iso8601)
			.ok_or(ChatRefusal::INVALID)?;
		// "You can list events that occurred up to 28 days ago", the refusal of
		// a time before that `assumed`
		// (<https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.spaceEvents/list>)
		let oldest = Timestamp::now().millis() - 28 * 24 * 60 * 60 * 1000;
		if since.millis() < oldest {
			return Err(ChatRefusal::INVALID);
		}
		let kinds = kinds
			.trim_matches(['(', ')'])
			.split(" OR ")
			.map(|kind| {
				kind.strip_prefix("event_types:\"")
					.and_then(|kind| kind.strip_suffix('"'))
					.ok_or(ChatRefusal::INVALID)
			})
			.collect::<Result<Vec<_>, _>>()?;
		let found = self
			.events
			.iter()
			.filter(|(held, _)| held == space)
			.map(|(_, event)| event.clone())
			.filter(|event| {
				let time = event["eventTime"].as_str().unwrap();
				// "Exclusive timestamp"
				Timestamp::parse_iso8601(time).unwrap() > since
					&& kinds.contains(&event["eventType"].as_str().unwrap())
			})
			.collect();
		GoogleChatMock::page("spaceEvents", found, parts, GoogleChatMock::PAGE)
	}
}

impl VendorMock for GoogleChatMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			// a test of its own signs in nobody
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_none_or(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			if let Some(file) = this.file(&request) {
				return file.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let request = Request::from_parts(parts, default());
			match this.reply(&request, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond(&refusal.body()).xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/chat/limits>, which names no
	/// time to wait. A refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = match refusal {
			MockRefusal::LapsedToken => ChatRefusal(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			),
			MockRefusal::RefusedScope => ChatRefusal(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => ChatRefusal::DENIED,
			MockRefusal::Throttled { .. } => ChatRefusal(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Message reads per minute'",
			),
			MockRefusal::NotFound => ChatRefusal::NOT_FOUND,
			MockRefusal::Unavailable => ChatRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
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
		if let MockEvent::Arrives { .. } = event {
			self.says(Self::STUDIO, Self::ROBIN, &Self::to_ann("hello"));
		}
	}
}

/// Run `test` with the spaces of `mock` watched.
async fn with_scene<Fut>(
	mock: &GoogleChatMock,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	MockTransport::new(mock.clone())
		.run(
			r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleChat account=$entity:office watch=["posts"]/>
</Router>
"#,
			test,
		)
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	with_scene(&GoogleChatMock::new(), |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let ids = GoogleChatMock::ids();
		VendorThreads::run(threads, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	with_scene(&GoogleChatMock::new(), |scene| async move {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// What is said to the account is told as that: in a direct message, by a
/// mention, by a quote of its own words and beneath them.
#[beet::test]
async fn tells_who_is_spoken_to() {
	let told = GoogleChatMock::new()
		.told(|state| {
			let (ann, robin) = (GoogleChatMock::ANN, GoogleChatMock::ROBIN);
			let studio = GoogleChatMock::STUDIO;
			// 1. of the account's own, and a bot's, nothing is told
			let asked = state.say(studio, ann, "who fires today?", None);
			state.say(studio, GoogleChatMock::BOT, "kiln at 900", None);
			let thread = asked.split('.').next().unwrap();
			// 2. to nobody, to it by name, beneath its words and quoting them
			state.say(studio, robin, "morning all", None);
			state.say(studio, robin, &GoogleChatMock::to_ann("you do"), None);
			state.say(studio, robin, "or I", Some(thread));
			state.say(studio, robin, "that", None);
			let quote = json!({
				"name": format!("spaces/{studio}/messages/{asked}"),
				"quoteType": "REPLY",
			});
			state.messages.last_mut().unwrap()["quotedMessageMetadata"] = quote;
			// 3. to it alone
			state.say(GoogleChatMock::DIRECT, robin, "coming?", None);
		})
		.await;
	told.iter()
		.map(|arrival| {
			let PostEvent::Posted(post) = &arrival.event else {
				panic!("each was posted");
			};
			post.author.name().xpect_eq("Robin Reed");
			(post.text.as_str(), arrival.addressed)
		})
		.collect::<Vec<_>>()
		.xpect_eq(vec![
			("morning all", false),
			("you do", true),
			("or I", true),
			("that", true),
			("coming?", true),
		]);
	// a direct one goes by who is in it
	told[4].thread.name.as_deref().xpect_eq(Some("Robin Reed"));
	told[4]
		.thread
		.kind
		.clone()
		.xpect_eq(VendorThreadKind::Direct);
	// what is beneath a message is in a thread of its own
	let PostEvent::Posted(quoting) = &told[3].event else {
		unreachable!()
	};
	let studio = ChatIds::thread(GoogleChatMock::STUDIO, None).unwrap();
	told[2]
		.thread
		.kind
		.clone()
		.xpect_eq(VendorThreadKind::Subthread {
			parent: studio,
			beneath: quoting.reply_to.clone(),
		});
}

/// A quiet account's cursor is never asked from once it is older than what
/// Google lists, and moves on.
#[beet::test]
async fn a_long_quiet_account_is_still_asked() {
	let feed = GoogleChatMock::new().feed();
	let long_ago = Timestamp::from_millis(
		Timestamp::now().millis() - 40 * 24 * 60 * 60 * 1000,
	);
	let cursor = ChangeCursor::new(long_ago.format_iso8601());
	let ChangePoll::Changes { cursor, .. } = feed.poll(cursor).await.unwrap()
	else {
		panic!("nothing lapsed");
	};
	(ChatIds::time(cursor.as_str()).unwrap() > long_ago).xpect_true();
}

/// An edit and a deletion are told of the thread the message was in, which the
/// event of a deletion does not say.
#[beet::test]
async fn tells_what_became_of_a_message() {
	let mock = GoogleChatMock::new();
	let told = mock
		.told(|state| {
			let studio = GoogleChatMock::STUDIO;
			let robin = GoogleChatMock::ROBIN;
			let thread = GoogleChatMock::id(30);
			state.say(studio, robin, "as it was", Some(&thread));
			let index = state.messages.len() - 1;
			state.edit(index, "as it is");
			state.say(studio, robin, "gone", Some(&thread));
			state.delete(index + 1);
		})
		.await;
	let thread =
		ChatIds::thread(GoogleChatMock::STUDIO, Some(&GoogleChatMock::id(30)))
			.unwrap();
	told.iter()
		.all(|arrival| arrival.thread.id == thread)
		.xpect_true();
	// one gone before it was read is told only as that
	told.len().xpect_eq(3);
	let PostEvent::Edited(edited) = &told[1].event else {
		panic!("it was edited");
	};
	edited.text.as_str().xpect_eq("as it is");
	let PostEvent::Deleted { author, .. } = &told[2].event else {
		panic!("it was deleted");
	};
	author
		.clone()
		.xpect_eq(Some(ChatIds::actor(GoogleChatMock::ROBIN).unwrap()));
}

/// A space's history leaves out what is said beneath a message, which is a
/// thread read whole and answered in.
#[beet::test(timeout_ms = 30_000)]
async fn a_thread_beneath_a_message_is_its_own() {
	let mock = GoogleChatMock::new();
	let chat = mock.clone();
	with_scene(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let id = GoogleChatMock::id(230);
		let thread = ChatIds::thread(GoogleChatMock::STUDIO, Some(&id))?;
		// 1. answered in twice, the second quoting the first
		let token = CallToken::mint;
		let sent = threads
			.send(thread.clone(), vec!["an answer".into()], None, token())
			.await?;
		let quoting = threads
			.send(
				thread.clone(),
				vec!["and more".into()],
				Some(sent[0].clone()),
				token(),
			)
			.await?;
		let held = threads.history(thread.clone(), None).await?;
		held.items
			.iter()
			.map(|post| post.text.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["said 230", "an answer", "and more"]);
		held.items[0].thread.clone().xpect_eq(Some(thread.clone()));
		held.items[2]
			.reply_to
			.clone()
			.xpect_eq(Some(sent[0].clone()));
		// 2. which the space's own does not hold
		let studio = ChatIds::thread(GoogleChatMock::STUDIO, None)?;
		let newest = threads.history(studio, None).await?;
		newest
			.items
			.last()
			.unwrap()
			.text
			.as_str()
			.xpect_eq("said 230");
		// 3. read as far as the last, in that thread
		threads.mark_read(thread, quoting[0].clone()).await?;
		let read = chat.state().read.keys().cloned().collect::<Vec<_>>();
		read.xpect_eq(vec![format!(
			"{}/threads/{id}/threadReadState",
			GoogleChatMock::STUDIO
		)]);
		OK
	})
	.await;
}

/// What others said beneath a message is not taken along with it, and a file
/// kept in Drive says where it is.
#[beet::test]
async fn refuses_what_it_should_not_do() {
	let mock = GoogleChatMock::new();
	let chat = mock.clone();
	with_scene(&mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let studio = ChatIds::thread(GoogleChatMock::STUDIO, None)?;
		let asked =
			chat.says(GoogleChatMock::STUDIO, GoogleChatMock::ANN, "who?");
		let thread = asked.split('.').next().unwrap();
		chat.state().say(
			GoogleChatMock::STUDIO,
			GoogleChatMock::ROBIN,
			"me",
			Some(thread),
		);
		threads
			.delete(studio, VendorPostId::parse(&asked)?)
			.await
			.unwrap_err();
		let file = |reference: &str| VendorFile {
			reference: reference.into(),
			name: None,
			media_type: None,
			size: None,
		};
		threads
			.read_file(file("drive:1PhotoOfACup"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`1PhotoOfACup` in Google Drive");
		threads
			.read_file(file("spaces/../../../v1/spaces"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("no file of Google Chat's");
		OK
	})
	.await;
}
