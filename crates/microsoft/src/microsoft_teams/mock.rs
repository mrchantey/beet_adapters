//! [`TeamsMock`], the Teams of Microsoft Graph written from its documentation,
//! and the suites run against it.
//!
//! Each reply cites its page under <https://learn.microsoft.com/en-us/graph/>.
//! What no page says is marked `assumed`.
use super::ids::*;
use super::link::*;
use super::posts::*;
use crate::graph::*;
use crate::graph_mock::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

/// An organization as one person of it sees it.
#[derive(Clone)]
struct TeamsMock(Arc<Mutex<TeamsState>>);

struct TeamsState {
	chats: Vec<StoredChat>,
	/// Every message with the chat or channel it was said in, as they were
	/// said.
	messages: Vec<(String, Json)>,
	/// What is kept with a message, by its url.
	hosted: BTreeMap<String, Vec<u8>>,
	files: Vec<StoredFile>,
	subscriptions: GraphSubscriptions,
	/// Each `mark` asked for, and its body.
	marks: Vec<(String, Json)>,
}

#[derive(Clone)]
struct StoredChat {
	id: String,
	kind: &'static str,
	topic: Option<&'static str>,
	members: Vec<&'static str>,
	read: String,
}

#[derive(Clone)]
struct StoredFile {
	name: String,
	bytes: Vec<u8>,
	/// Whom it was shared with.
	readers: Vec<String>,
}

enum Answered {
	Json(u16, Json),
	Bytes(Vec<u8>),
	Empty,
}

impl From<(u16, Json)> for Answered {
	fn from((status, body): (u16, Json)) -> Self {
		match body.is_null() {
			true => Self::Empty,
			false => Self::Json(status, body),
		}
	}
}

impl Answered {
	fn respond(self) -> Result<Response> {
		match self {
			Self::Json(status, json) => {
				let mut response = Response::with_json(&json)?;
				response.parts.status = StatusCode::new(status);
				response.xok()
			}
			Self::Bytes(bytes) => {
				Response::ok_body(bytes, MediaType::Bytes).xok()
			}
			Self::Empty => Response::from_status(StatusCode::new(204)).xok(),
		}
	}
}

impl StoredFile {
	fn url(&self) -> String {
		format!(
			"https://m365x987948-my.sharepoint.com/personal/ann/Documents/{}",
			self.name
		)
	}
}

impl TeamsState {
	/// The most items on a page, fewer than are asked for, which `$top` lets
	/// be.
	const PAGE: usize = 2;

	fn name(user: &str) -> &'static str {
		match user {
			TeamsMock::ME => "Ann Ash",
			TeamsMock::BILLY => "Billy Birch",
			TeamsMock::ROBIN => "Robin Kline",
			_ => "Casey Cedar",
		}
	}

	/// The next instant, so no two messages share an id and none that of when
	/// a feed began.
	fn now(&self) -> Timestamp {
		let last = self
			.messages
			.iter()
			.filter_map(|(_, message)| message["createdDateTime"].as_str())
			.filter_map(Timestamp::parse_rfc3339)
			.max()
			.unwrap_or(Timestamp::UNIX_EPOCH);
		Timestamp::from_millis(Timestamp::now().max(last).millis() + 1)
	}

	/// A message as `resources/chatmessage` has it, its id its time, as every
	/// example has.
	fn say(
		&mut self,
		place: &str,
		said: Timestamp,
		user: &str,
		content: &str,
		parent: Option<&str>,
	) -> &mut Json {
		let time = said.format_iso8601();
		self.messages.push((
			place.into(),
			json!({
				"id": said.millis().to_string(),
				"replyToId": parent,
				"etag": said.millis().to_string(),
				"messageType": "message",
				"createdDateTime": time,
				"lastModifiedDateTime": time,
				"lastEditedDateTime": null,
				"deletedDateTime": null,
				"subject": null,
				"summary": null,
				"importance": "normal",
				"locale": "en-us",
				"policyViolation": null,
				"eventDetail": null,
				"from": {
					"application": null,
					"device": null,
					"user": {
						"@odata.type": "#microsoft.graph.teamworkUserIdentity",
						"id": user,
						"displayName": Self::name(user),
						"userIdentityType": "aadUser",
						"tenantId": TeamsMock::TENANT,
					},
				},
				"body": { "contentType": "html", "content": content },
				"attachments": [],
				"mentions": [],
				"reactions": [],
			}),
		));
		&mut self.messages.last_mut().unwrap().1
	}

	fn chat(&self, id: &str) -> Result<usize, GraphRefusal> {
		self.chats
			.iter()
			.position(|chat| chat.id == id)
			.ok_or(GraphRefusal::NOT_FOUND)
	}

	/// The place of the message `id` of `place`, a reply being found only
	/// beneath its parent.
	fn message(
		&self,
		place: &str,
		id: &str,
		parent: Option<&str>,
	) -> Result<usize, GraphRefusal> {
		self.messages
			.iter()
			.position(|(said, message)| {
				said == place
					&& message["id"] == id
					&& message["replyToId"].as_str() == parent
			})
			.ok_or(GraphRefusal::NOT_FOUND)
	}

	fn members(users: &[&str]) -> Vec<Json> {
		users
			.iter()
			.map(|user| {
				json!({
					"@odata.type": "#microsoft.graph.aadUserConversationMember",
					"id": BASE64_STANDARD.encode(user),
					"roles": ["owner"],
					"displayName": Self::name(user),
					"userId": user,
					"email": null,
					"tenantId": TeamsMock::TENANT,
				})
			})
			.collect()
	}

	/// `api/chat-list`, a property expanded only where it is asked for.
	fn chat_json(&self, chat: &StoredChat, expand: Option<&str>) -> Json {
		let mut json = json!({
			"id": chat.id,
			"topic": chat.topic,
			"createdDateTime": "2020-12-03T19:41:07.054Z",
			"lastUpdatedDateTime": "2020-12-08T23:53:11.012Z",
			"chatType": chat.kind,
			"viewpoint": {
				"isHidden": false,
				"lastMessageReadDateTime": chat.read,
			},
		});
		match expand {
			Some("members") => {
				// a page tells of 25 members among them all, so of some none
				json["members"] = match chat.topic {
					Some(_) => json!([]),
					None => Self::members(&chat.members).into(),
				};
			}
			Some("lastMessagePreview") => {
				json["lastMessagePreview"] = self
					.last(&format!("chats/{}", chat.id))
					.map(|message| {
						json!({
							"id": message["id"],
							"createdDateTime": message["createdDateTime"],
							"isDeleted": !message["deletedDateTime"].is_null(),
							"messageType": message["messageType"],
							"body": message["body"],
							"from": message["from"],
						})
					})
					.unwrap_or(Json::Null);
			}
			_ => {}
		}
		json
	}

	fn last(&self, place: &str) -> Option<&Json> {
		self.messages
			.iter()
			.filter(|(said, _)| said == place)
			.map(|(_, message)| message)
			.max_by_key(|message| message["createdDateTime"].to_string())
	}

	/// What was posted, as it is then listed: each picture under its url
	/// (`api/chatmessage-post`, "Send inline images along with the message").
	fn post(
		&mut self,
		place: &str,
		parent: Option<&str>,
		sent: &Json,
	) -> Result<Json, GraphRefusal> {
		let content = sent["body"]["content"]
			.as_str()
			.ok_or(GraphRefusal::INVALID)?;
		// "The size of a chat message is limited", about 100 KB
		if content.len() > 102_400 {
			return Err(GraphRefusal::new(
				413,
				"RequestEntityTooLarge",
				"Request Entity Too Large",
			));
		}
		let said = self.now();
		let id = said.millis().to_string();
		let mut content = content.to_string();
		// 1. each picture where it says it is
		for hosted in sent["hostedContents"].as_array().into_iter().flatten() {
			let named = hosted["@microsoft.graph.temporaryId"]
				.as_str()
				.ok_or(GraphRefusal::INVALID)?;
			let bytes = hosted["contentBytes"]
				.as_str()
				.and_then(|bytes| BASE64_STANDARD.decode(bytes).ok())
				.ok_or(GraphRefusal::INVALID)?;
			hosted["contentType"]
				.as_str()
				.filter(|kind| kind.starts_with("image/"))
				.ok_or(GraphRefusal::INVALID)?;
			let marker = format!("../hostedContents/{named}/$value");
			if !content.contains(&marker) {
				return Err(GraphRefusal::INVALID);
			}
			let path = match parent {
				Some(parent) => {
					format!("{place}/messages/{parent}/replies/{id}")
				}
				None => format!("{place}/messages/{id}"),
			};
			let path = format!("{path}/hostedContents/aWQ9{named}/$value");
			content = content.replace(
				&marker,
				&format!("{}{path}", MicrosoftAccount::GRAPH),
			);
			self.hosted.insert(path, bytes);
		}
		// 2. each file and mention, which the body must name
		for file in sent["attachments"].as_array().into_iter().flatten() {
			let named = file["id"].as_str().ok_or(GraphRefusal::INVALID)?;
			if !content.contains(&format!("<attachment id=\"{named}\">")) {
				return Err(GraphRefusal::INVALID);
			}
		}
		for mention in sent["mentions"].as_array().into_iter().flatten() {
			if !content.contains(&format!("<at id=\"{}\">", mention["id"])) {
				return Err(GraphRefusal::INVALID);
			}
		}
		// 3. the message
		let message = self.say(place, said, TeamsMock::ME, &content, parent);
		for held in ["attachments", "mentions"] {
			if sent[held].is_array() {
				message[held] = sent[held].clone();
			}
		}
		message.clone().xok()
	}

	fn upload(&mut self, name: &str, bytes: &[u8]) -> Json {
		self.files.push(StoredFile {
			name: name.into(),
			bytes: bytes.to_vec(),
			readers: Vec::new(),
		});
		json!({
			"id": format!("01FILE{}", self.files.len() - 1),
			"name": name,
			"size": bytes.len(),
			"file": {},
		})
	}

	fn file(&self, id: &str) -> Result<usize, GraphRefusal> {
		id.strip_prefix("01FILE")
			.and_then(|index| index.parse::<usize>().ok())
			.filter(|index| *index < self.files.len())
			.ok_or(GraphRefusal::NOT_FOUND)
	}
}

impl TeamsMock {
	const TENANT: &'static str = "2432b57b-0abd-43db-aa7b-16eadd115d34";
	const ME: &'static str = "87d349ed-44d7-43e1-9a83-5f2406dee5bd";
	const BILLY: &'static str = "8ea0e38b-efb3-4757-924a-5f94061cf8c2";
	/// Whom there is no chat with yet.
	const ROBIN: &'static str = "28c10244-4bad-4fda-993c-f332faef94f0";
	const CASEY: &'static str = "82fe7758-5bb3-4f0d-a43f-e555fd399c6f";
	const GROUP: &'static str = "19:2da4c29f6d7041eca70b638b43d45437@thread.v2";
	const UNNAMED: &'static str =
		"19:561082c0f3f847a58069deb8eb300807@thread.v2";
	const DIRECT: &'static str = "19:82fe7758-5bb3-4f0d-a43f-e555fd399c6f_87d349ed-44d7-43e1-9a83-5f2406dee5bd@unq.gbl.spaces";
	const TEAM: &'static str = "fbe2bf47-16c8-47cf-b4a5-4b9b187c508b";
	const CHANNEL: &'static str =
		"19:4a95f7d8db4c4e7fae857bcebe0623e6@thread.tacv2";
	/// The drive of the channel's files.
	const DRIVE: &'static str = "b!CbtYWrofwUGBJWnaJkNwoNrBLp";
	const PICTURE: &'static [u8] = b"\x89PNG\r\n\x1a\nseedlings";

	/// The time of the message made `index` seconds in, long ago.
	fn time(index: i64) -> Timestamp {
		Timestamp::from_millis(1_616_964_509_832 + index * 1_000)
	}

	fn id(index: i64) -> VendorPostId {
		VendorPostId::parse(&Self::time(index).millis().to_string()).unwrap()
	}

	fn group() -> String { format!("chats/{}", Self::GROUP) }
	fn direct() -> String { format!("chats/{}", Self::DIRECT) }
	fn channel() -> String {
		format!("teams/{}/channels/{}", Self::TEAM, Self::CHANNEL)
	}

	/// The channel, or beneath one of its posts, as a thread.
	fn channel_thread(beneath: Option<&str>) -> VendorThreadId {
		TeamsPlace::Channel {
			team: Self::TEAM.into(),
			channel: Self::CHANNEL.into(),
			beneath: beneath.map(SmolStr::new),
		}
		.thread()
		.unwrap()
	}

	fn chat_thread(id: &str) -> VendorThreadId {
		VendorThreadId::from_parts(&[id]).unwrap()
	}

	fn new() -> Self {
		let chat = |id: &str,
		            kind: &'static str,
		            topic: Option<&'static str>,
		            members: &[&'static str]| StoredChat {
			id: id.into(),
			kind,
			topic,
			members: members.to_vec(),
			read: "0001-01-01T00:00:00Z".into(),
		};
		let mut state = TeamsState {
			chats: vec![
				chat(Self::GROUP, "group", Some("Garden"), &[
					Self::ME,
					Self::BILLY,
					Self::CASEY,
				]),
				chat(Self::DIRECT, "oneOnOne", None, &[Self::ME, Self::CASEY]),
				chat(Self::UNNAMED, "meeting", None, &[
					Self::ME,
					Self::BILLY,
					Self::CASEY,
				]),
			],
			messages: Vec::new(),
			hosted: default(),
			files: Vec::new(),
			subscriptions: default(),
			marks: Vec::new(),
		};
		let group = Self::group();
		// 1. seven of the group, the second and third of which nobody said
		for index in 1..=7 {
			let content = match index {
				4 => {
					let path = format!(
						"{group}/messages/{}/hostedContents/aWQ9eF8/$value",
						Self::id(4)
					);
					let content = format!(
						"<div><p>it grew</p><img height=\"63\" src=\"{}{path}\" \
						 width=\"67\" style=\"vertical-align:bottom\"></div>",
						MicrosoftAccount::GRAPH
					);
					state.hosted.insert(path, Self::PICTURE.to_vec());
					content
				}
				index => format!("<p>said {index}</p>"),
			};
			let said = state.say(
				&group,
				Self::time(index),
				Self::BILLY,
				&content,
				None,
			);
			match index {
				// api/chat-list-messages, "List chat messages including system
				// event messages"
				2 => {
					said["messageType"] = "systemEventMessage".into();
					said["from"] = Json::Null;
					said["body"]["content"] = "<systemEventMessage/>".into();
				}
				// resources/chatmessage, `deletedDateTime`
				3 => {
					said["deletedDateTime"] = said["createdDateTime"].clone();
					said["body"]["content"] = "".into();
				}
				_ => {}
			}
		}
		state.say(
			&Self::direct(),
			Self::time(20),
			Self::CASEY,
			"<p>morning</p>",
			None,
		);
		// 2. two posts of the channel, the older one answered last
		let channel = Self::channel();
		let post = state.say(
			&channel,
			Self::time(30),
			Self::BILLY,
			"<div>Who waters it?</div>",
			None,
		);
		post["subject"] = "Watering".into();
		state.say(
			&channel,
			Self::time(31),
			Self::CASEY,
			"<div>Second</div>",
			None,
		);
		let parent = Self::id(30);
		for (index, user) in [(32, Self::CASEY), (33, Self::BILLY)] {
			state.say(
				&channel,
				Self::time(index),
				user,
				&format!("reply {index}"),
				Some(parent.as_str()),
			);
		}
		Self(Arc::new(Mutex::new(state)))
	}

	fn ids() -> VendorThreadMockIds {
		VendorThreadMockIds {
			thread: Self::chat_thread(Self::GROUP),
			posts: [1, 4, 5, 6, 7].into_iter().map(Self::id).collect(),
			file: Some((Self::id(4), Self::PICTURE.to_vec())),
			threads: [Self::GROUP, Self::DIRECT, Self::UNNAMED]
				.into_iter()
				.map(Self::chat_thread)
				.chain([Self::channel_thread(None)])
				.collect(),
			actors: [Self::ME, Self::BILLY, Self::CASEY]
				.into_iter()
				.map(|user| TeamsIds::actor(user).unwrap())
				.collect(),
			person: TeamsIds::actor(Self::ROBIN).unwrap(),
		}
	}

	/// Somebody says something now, answering its id.
	fn says(
		&self,
		place: &str,
		user: &str,
		content: &str,
		parent: Option<&str>,
	) -> String {
		let mut state = self.0.lock().unwrap();
		let now = state.now();
		state.say(place, now, user, content, parent)["id"]
			.as_str()
			.unwrap()
			.into()
	}

	/// The feed of every chat and of the channel.
	fn posts(&self) -> TeamsPosts {
		let api = ApiClient::new(
			MicrosoftTeams::ID,
			Url::parse(MicrosoftAccount::GRAPH).unwrap(),
			Arc::new(NoAuth),
			MicrosoftReader,
		)
		.with_transport(MockTransport::new(self.clone()).transport())
		.with_header("authorization", MockTransport::CREDENTIAL)
		.with_header("Prefer", "include-unknown-enum-members");
		TeamsPosts {
			link: TeamsLink::new(GraphApi { api }, "office"),
			channels: vec![
				TeamsPlace::parse(&Self::channel_thread(None)).unwrap(),
			],
		}
	}

	/// What is told of whatever `happens`.
	async fn told(&self, happens: impl FnOnce(&Self)) -> Vec<PostArrival> {
		let feed = self.posts();
		let start = feed.start().await.unwrap();
		happens(self);
		let ChangePoll::Changes { changes, .. } =
			feed.poll(start).await.unwrap()
		else {
			panic!("a time never lapses");
		};
		changes
			.iter()
			.map(|change| PostArrival::from_change(change).unwrap())
			.collect()
	}

	/// `change` a message now, which moves when it was last modified.
	fn revise(
		&self,
		place: &str,
		id: &str,
		change: impl FnOnce(&mut Json, &str),
	) {
		let mut state = self.0.lock().unwrap();
		let now = state.now().format_iso8601();
		let index = state.message(place, id, None).unwrap();
		let message = &mut state.messages[index].1;
		message["lastModifiedDateTime"] = now.clone().into();
		change(message, &now);
	}

	/// A page of `items`, the next's whole url holding what this one was asked
	/// (`paging`).
	fn page(parts: &RequestParts, items: Vec<Json>) -> Json {
		let start = parts
			.get_param("$skiptoken")
			.map(|token| token.parse::<usize>().unwrap())
			.unwrap_or_default();
		let end = (start + TeamsState::PAGE).min(items.len());
		let mut page = json!({
			"@odata.count": end - start,
			"value": items[start..end],
		});
		if end < items.len() {
			let next =
				parts.url().clone().set_param("$skiptoken", end.to_string());
			page["@odata.nextLink"] = next.to_string().into();
		}
		page
	}

	/// Refuse what a list does not take (`api/chat-list-messages`, "Optional
	/// query parameters").
	fn check_top(parts: &RequestParts) -> Result<(), GraphRefusal> {
		match parts.get_param("$top").map(str::parse::<usize>) {
			None => Ok(()),
			Some(Ok(1..=50)) => Ok(()),
			Some(_) => Err(GraphRefusal::INVALID),
		}
	}

	/// The messages of a chat, by the two orders there are, `$filter` being on
	/// the one asked for.
	fn chat_messages(
		state: &TeamsState,
		parts: &RequestParts,
		place: &str,
	) -> Result<Vec<Json>, GraphRefusal> {
		let order = parts
			.get_param("$orderby")
			.unwrap_or("lastModifiedDateTime desc");
		let by = match order {
			"lastModifiedDateTime desc" => "lastModifiedDateTime",
			"createdDateTime desc" => "createdDateTime",
			_ => return Err(GraphRefusal::INVALID),
		};
		let since = parts
			.get_param("$filter")
			.map(|filter| {
				filter
					.strip_prefix("lastModifiedDateTime gt ")
					.filter(|_| by == "lastModifiedDateTime")
					.and_then(Timestamp::parse_rfc3339)
					.ok_or(GraphRefusal::INVALID)
			})
			.transpose()?;
		let time = |message: &Json| {
			message[by].as_str().and_then(Timestamp::parse_rfc3339)
		};
		let mut said = state
			.messages
			.iter()
			.filter(|(said, _)| said == place)
			.map(|(_, message)| message.clone())
			.filter(|message| since.is_none() || time(message) > since)
			.collect::<Vec<_>>();
		said.sort_by_key(|message| core::cmp::Reverse(time(message)));
		said.xok()
	}

	/// The posts of the channel, by when each or what is beneath it last
	/// changed (`api/channel-list-messages`).
	fn channel_messages(
		state: &TeamsState,
		parts: &RequestParts,
		place: &str,
	) -> Vec<Json> {
		let mut chains = state
			.messages
			.iter()
			.filter(|(said, message)| {
				said == place && message["replyToId"].is_null()
			})
			.map(|(_, message)| {
				let replies = Self::replies(state, place, &message["id"]);
				let changed = replies
					.iter()
					.chain([message])
					.map(|message| message["lastModifiedDateTime"].to_string())
					.max();
				let mut message = message.clone();
				if parts.get_param("$expand") == Some("replies") {
					message["replies"] = replies.into();
				}
				(changed, message)
			})
			.collect::<Vec<_>>();
		chains.sort_by(|(one, _), (other, _)| other.cmp(one));
		chains.into_iter().map(|(_, message)| message).collect()
	}

	/// The newest first, as the example of `api/chatmessage-list-replies`.
	fn replies(state: &TeamsState, place: &str, parent: &Json) -> Vec<Json> {
		state
			.messages
			.iter()
			.rev()
			.filter(|(said, message)| {
				said == place && message["replyToId"] == *parent
			})
			.map(|(_, message)| message.clone())
			.collect()
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Answered, GraphRefusal> {
		let mut state = self.0.lock().unwrap();
		let state = &mut *state;
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| GraphRefusal::INVALID)
		};
		let path = parts.url().path();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let ["v1.0", path @ ..] = path.as_slice() else {
			return Err(GraphRefusal::NOT_FOUND);
		};
		let method = *parts.method();
		Self::check_top(parts)?;
		// what is asked of one message, wherever it was said
		let place = match path {
			["chats", id, ..] => format!("chats/{id}"),
			["teams", team, "channels", channel, ..] => {
				format!("teams/{team}/channels/{channel}")
			}
			["users", Self::ME, "chats", id, ..] => format!("chats/{id}"),
			_ => String::new(),
		};
		let within = match path {
			["chats", id, rest @ ..] => {
				state.chat(id)?;
				rest
			}
			["teams", Self::TEAM, "channels", Self::CHANNEL, rest @ ..] => rest,
			// api/chatmessage-softdelete, a chat's under the person
			["users", Self::ME, "chats", id, rest @ ..]
				if rest.last() == Some(&"softDelete") =>
			{
				state.chat(id)?;
				rest
			}
			_ => return self.reply_elsewhere(state, parts, path, body),
		};
		let is_chat = place.starts_with("chats/");
		Ok(match (method, within) {
			// api/chat-get
			(HttpMethod::Get, []) if is_chat => {
				let chat = state.chats[state.chat(path[1])?].clone();
				Answered::Json(
					200,
					state.chat_json(&chat, parts.get_param("$expand")),
				)
			}
			// api/chat-list-members, api/channel-list-members
			(HttpMethod::Get, ["members"]) => {
				let members = match is_chat {
					true => state.chats[state.chat(path[1])?].members.clone(),
					false => vec![Self::ME, Self::BILLY],
				};
				let members = TeamsState::members(&members);
				Answered::Json(200, match is_chat {
					true => json!({ "value": members }),
					false => Self::page(parts, members),
				})
			}
			(HttpMethod::Get, ["messages"]) => {
				let mut said = match is_chat {
					true => Self::chat_messages(state, parts, &place)?,
					// neither is a parameter of a channel's
					false
						if parts.get_param("$filter").is_some()
							|| parts.get_param("$orderby").is_some() =>
					{
						return Err(GraphRefusal::INVALID);
					}
					false => Self::channel_messages(state, parts, &place),
				};
				// best-practices-concept, "Handling future members in evolvable
				// enumerations"
				if parts.headers.first_raw("prefer")
					!= Some("include-unknown-enum-members")
				{
					for message in &mut said {
						if message["messageType"] == "systemEventMessage" {
							message["messageType"] =
								"unknownFutureValue".into();
						}
					}
				}
				Answered::Json(200, Self::page(parts, said))
			}
			// api/chatmessage-list-replies
			(HttpMethod::Get, ["messages", id, "replies"]) if !is_chat => {
				state.message(&place, id, None)?;
				let said = Self::replies(state, &place, &json!(id));
				Answered::Json(200, Self::page(parts, said))
			}
			// api/chatmessage-get
			(HttpMethod::Get, ["messages", id]) => {
				let index = state.message(&place, id, None)?;
				Answered::Json(200, state.messages[index].1.clone())
			}
			(HttpMethod::Get, ["messages", parent, "replies", id])
				if !is_chat =>
			{
				let index = state.message(&place, id, Some(*parent))?;
				Answered::Json(200, state.messages[index].1.clone())
			}
			// api/chatmessagehostedcontent-get
			(HttpMethod::Get, [.., "hostedContents", _, "$value"]) => state
				.hosted
				.get(&path.join("/"))
				.cloned()
				.map(Answered::Bytes)
				.ok_or(GraphRefusal::NOT_FOUND)?,
			// api/chatmessage-post
			(HttpMethod::Post, ["messages"]) => {
				Answered::Json(201, state.post(&place, None, &json()?)?)
			}
			(HttpMethod::Post, ["messages", parent, "replies"]) if !is_chat => {
				state.message(&place, parent, None)?;
				Answered::Json(
					201,
					state.post(&place, Some(*parent), &json()?)?,
				)
			}
			// api/chatmessage-replywithquote
			(HttpMethod::Post, ["messages", "replyWithQuote"]) if is_chat => {
				let mut asked = json()?;
				let Some([quoted]) =
					asked["messageIds"].as_array().map(Vec::as_slice)
				else {
					return Err(GraphRefusal::INVALID);
				};
				let quoted = quoted.as_str().unwrap().to_string();
				let index = state.message(&place, &quoted, None)?;
				let sender = state.messages[index].1["from"].clone();
				let sent = &mut asked["replyMessage"];
				sent["body"]["content"] = format!(
					"<attachment id=\"{quoted}\"></attachment>\n{}",
					sent["body"]["content"].as_str().unwrap()
				)
				.into();
				let mut attached = vec![json!({
					"id": quoted,
					"contentType": "messageReference",
					"contentUrl": null,
					"content": json!({
						"messageId": quoted,
						"messagePreview": "said",
						"messageSender": sender,
					})
					.to_string(),
					"name": null,
				})];
				attached.extend(
					sent["attachments"]
						.as_array()
						.into_iter()
						.flatten()
						.cloned(),
				);
				sent["attachments"] = attached.into();
				let sent = asked["replyMessage"].take();
				Answered::Json(201, state.post(&place, None, &sent)?)
			}
			// api/chatmessage-update, api/chatmessage-softdelete
			(HttpMethod::Patch, ["messages", rest @ ..])
			| (HttpMethod::Post, ["messages", rest @ .., "softDelete"]) => {
				let index = match rest {
					[id] => state.message(&place, id, None)?,
					[parent, "replies", id] if !is_chat => {
						state.message(&place, id, Some(*parent))?
					}
					_ => return Err(GraphRefusal::NOT_FOUND),
				};
				let now = state.now().format_iso8601();
				let message = &mut state.messages[index].1;
				if message["from"]["user"]["id"] != Self::ME {
					return Err(GraphRefusal::FORBIDDEN);
				}
				message["lastModifiedDateTime"] = now.clone().into();
				match method {
					HttpMethod::Patch => {
						let change = json()?;
						for held in ["body", "attachments", "mentions"] {
							if !change[held].is_null() {
								message[held] = change[held].clone();
							}
						}
						message["lastEditedDateTime"] = now.into();
					}
					// a chat's only under the person who said it
					_ if is_chat && path[0] != "users" => {
						return Err(GraphRefusal::NOT_FOUND);
					}
					_ => {
						message["deletedDateTime"] = now.into();
						message["body"]["content"] = "".into();
						message["attachments"] = json!([]);
					}
				}
				Answered::Empty
			}
			// api/chat-markchatreadforuser, api/chat-markchatunreadforuser
			(
				HttpMethod::Post,
				[action @ ("markChatReadForUser" | "markChatUnreadForUser")],
			) if is_chat => {
				let asked = json()?;
				if asked["user"]
					!= json!({"id": Self::ME, "tenantId": Self::TENANT})
				{
					return Err(GraphRefusal::INVALID);
				}
				let read = match asked["lastMessageReadDateTime"].as_str() {
					Some(read) => read.to_string(),
					None => state.now().format_iso8601(),
				};
				let index = state.chat(path[1])?;
				state.chats[index].read = read;
				state.marks.push(((*action).into(), asked));
				Answered::Empty
			}
			// api/channel-get-filesfolder
			(HttpMethod::Get, ["filesFolder"]) if !is_chat => Answered::Json(
				200,
				json!({
					"id": "01FOLDER",
					"name": "General",
					"webUrl": "https://microsoft.sharepoint.com/General",
					"parentReference": {
						"driveId": Self::DRIVE,
						"driveType": "documentLibrary",
					},
					"folder": { "childCount": 0 },
				}),
			),
			_ => return Err(GraphRefusal::NOT_FOUND),
		})
	}

	/// What is asked of no chat and no channel.
	fn reply_elsewhere(
		&self,
		state: &mut TeamsState,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Result<Answered, GraphRefusal> {
		let json = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| GraphRefusal::INVALID)
		};
		if let Some(answered) =
			state.subscriptions.reply(*parts.method(), path, body)
		{
			return answered.map(Answered::from);
		}
		Ok(match (*parts.method(), path) {
			// api/user-get
			(HttpMethod::Get, ["me"]) => Answered::Json(
				200,
				json!({
					"id": Self::ME,
					"displayName": TeamsState::name(Self::ME),
				}),
			),
			// api/chat-list
			(HttpMethod::Get, ["me", "chats"]) => {
				let expand = parts.get_param("$expand");
				let mut chats = state
					.chats
					.iter()
					.map(|chat| state.chat_json(chat, expand))
					.collect::<Vec<_>>();
				match parts.get_param("$orderby") {
					None => {}
					Some("lastMessagePreview/createdDateTime desc") => {
						chats.sort_by_key(|chat| {
							core::cmp::Reverse(
								chat["lastMessagePreview"]["createdDateTime"]
									.as_str()
									.map(str::to_string),
							)
						});
					}
					Some(_) => return Err(GraphRefusal::INVALID),
				}
				Answered::Json(200, Self::page(parts, chats))
			}
			// api/chat-post, "If a one-on-one chat already exists"
			(HttpMethod::Post, ["chats"]) => {
				let asked = json()?;
				let members = asked["members"]
					.as_array()
					.into_iter()
					.flatten()
					.filter_map(|member| member["user@odata.bind"].as_str())
					.filter_map(|user| {
						[Self::ME, Self::BILLY, Self::ROBIN, Self::CASEY]
							.into_iter()
							.find(|known| {
								user == format!(
									"https://graph.microsoft.com/v1.0/users('{known}')"
								)
							})
					})
					.collect::<Vec<_>>();
				if members.len() != 2 || asked["chatType"] != "oneOnOne" {
					return Err(GraphRefusal::INVALID);
				}
				let known = state.chats.iter().position(|chat| {
					chat.kind == "oneOnOne"
						&& members
							.iter()
							.all(|member| chat.members.contains(member))
				});
				let index = known.unwrap_or_else(|| {
					state.chats.push(StoredChat {
						id: format!(
							"19:{}_{}@unq.gbl.spaces",
							members[1], members[0]
						),
						kind: "oneOnOne",
						topic: None,
						members,
						read: "0001-01-01T00:00:00Z".into(),
					});
					state.chats.len() - 1
				});
				let chat = state.chats[index].clone();
				Answered::Json(201, state.chat_json(&chat, None))
			}
			// api/user-list-joinedteams
			(HttpMethod::Get, ["me", "joinedTeams"]) => Answered::Json(
				200,
				json!({"value": [{
					"id": Self::TEAM,
					"displayName": "Growers",
					"isArchived": false,
				}]}),
			),
			// api/channel-list
			(HttpMethod::Get, ["teams", Self::TEAM, "channels"]) => {
				Answered::Json(
					200,
					json!({"value": [{
						"id": Self::CHANNEL,
						"displayName": "General",
					}]}),
				)
			}
			// api/driveitem-put-content, by onedrive-addressing-driveitems
			(
				HttpMethod::Put,
				[
					"me",
					"drive",
					"root:",
					"Microsoft Teams Chat Files",
					name,
					"content",
				]
				| ["drives", Self::DRIVE, "items", "01FOLDER:", name, "content"],
			) => {
				let name =
					name.strip_suffix(':').ok_or(GraphRefusal::INVALID)?;
				Answered::Json(201, state.upload(name, body))
			}
			// api/driveitem-get, `webDavUrl` only where it is selected
			(
				HttpMethod::Get,
				["me", "drive", "items", id]
				| ["drives", Self::DRIVE, "items", id],
			) => {
				let index = state.file(id)?;
				let file = &state.files[index];
				let mut json = json!({
					"id": id,
					"name": file.name,
					"eTag": format!(
						"\"{{153FA47D-18C9-4179-BE08-{index:012X}}},1\""
					),
				});
				if parts
					.get_param("$select")
					.is_some_and(|select| select.contains("webDavUrl"))
				{
					json["webDavUrl"] = file.url().into();
				}
				Answered::Json(200, json)
			}
			// api/driveitem-invite
			(HttpMethod::Post, ["me", "drive", "items", id, "invite"]) => {
				let index = state.file(id)?;
				let asked = json()?;
				if asked["roles"] != json!(["read"])
					|| asked["requireSignIn"] != true
				{
					return Err(GraphRefusal::INVALID);
				}
				state.files[index].readers = asked["recipients"]
					.as_array()
					.into_iter()
					.flatten()
					.filter_map(|reader| reader["objectId"].as_str())
					.map(str::to_string)
					.collect();
				Answered::Json(200, json!({ "value": [] }))
			}
			// api/shares-get, "Encoding sharing URLs"
			(HttpMethod::Get, ["shares", token, "driveItem", "content"]) => {
				let url = token
					.strip_prefix("u!")
					.and_then(|url| BASE64_URL_SAFE_NO_PAD.decode(url).ok())
					.and_then(|url| String::from_utf8(url).ok())
					.ok_or(GraphRefusal::INVALID)?;
				state
					.files
					.iter()
					.find(|file| file.url() == url)
					.map(|file| Answered::Bytes(file.bytes.clone()))
					.ok_or(GraphRefusal::NOT_FOUND)?
			}
			_ => return Err(GraphRefusal::NOT_FOUND),
		})
	}
}

impl VendorMock for TeamsMock {
	fn install(&self, app: &mut App) { app.add_plugins(MicrosoftPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_known = parts
				.headers
				.first_raw("authorization")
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
			match this.reply(&parts, &body) {
				Ok(answered) => answered.respond(),
				Err(refused) => refused.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			// a message counts against no quota, and a time never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => None,
			refusal => GraphRefusal::answer(request, refusal),
		}
	}

	fn happen(&self, event: MockEvent) {
		let group = Self::group();
		let newest = || {
			self.0.lock().unwrap().last(&group).unwrap()["id"]
				.as_str()
				.unwrap()
				.to_string()
		};
		match event {
			MockEvent::Arrives { .. } => {
				self.says(&Self::direct(), Self::CASEY, "<p>psst</p>", None);
			}
			MockEvent::Changes { .. } => {
				self.revise(&group, &newest(), |message, now| {
					message["lastEditedDateTime"] = now.into();
				});
			}
			MockEvent::Vanishes { .. } => {
				self.revise(&group, &newest(), |message, now| {
					message["deletedDateTime"] = now.into();
				});
			}
		}
	}
}

/// Run `test` with a person signed in, their tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: TeamsMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	with_scopes(mock, "", tag, test).await;
}

/// [`with_scene`], the account naming `scopes` of its own.
async fn with_scopes<Fut>(
	mock: TeamsMock,
	scopes: &str,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT" scopes=[{scopes}]/>
<Router>
	<MicrosoftTeams account=$entity:office {tag} {{PostArrivals{{hourly: 1000}}}}/>
</Router>
"#
	);
	MockTransport::new(mock).run(&scene, test).await.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	with_scene(TeamsMock::new(), "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), TeamsMock::ids()).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_posts_conform() {
	with_scene(TeamsMock::new(), r#"watch=["posts"]"#, |scene| async move {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// Each thread goes by what Teams shows for it.
#[beet::test]
async fn a_thread_goes_by_its_people() {
	with_scene(TeamsMock::new(), "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let mut named = Vec::new();
		let mut page = None;
		loop {
			let held = threads.list(page).await?;
			named.extend(
				held.items
					.into_iter()
					.map(|thread| (thread.name.unwrap(), thread.kind)),
			);
			page = held.next;
			if page.is_none() {
				break;
			}
		}
		named.xpect_eq(vec![
			("Garden".into(), VendorThreadKind::Group),
			("Casey Cedar".into(), VendorThreadKind::Direct),
			("Billy Birch, Casey Cedar".into(), VendorThreadKind::Group),
			("Growers / General".into(), VendorThreadKind::Channel),
		]);
		OK
	})
	.await;
}

/// A channel is its posts, each a thread of its own ending with that post.
#[beet::test]
async fn a_post_of_a_channel_is_a_thread() {
	let mock = TeamsMock::new();
	let state = mock.0.clone();
	with_scene(mock, "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let channel = TeamsMock::channel_thread(None);
		// 1. in the order they were said, though the first was answered last
		let posts = threads.history(channel.clone(), None).await?.items;
		let parent = TeamsMock::id(30);
		posts
			.iter()
			.map(|post| post.id.clone())
			.collect::<Vec<_>>()
			.xpect_eq(vec![parent.clone(), TeamsMock::id(31)]);
		posts[0]
			.text
			.as_str()
			.xpect_eq("**Watering**\n\nWho waters it?");
		let beneath = posts[0].thread.clone().unwrap();
		beneath
			.clone()
			.xpect_eq(TeamsMock::channel_thread(Some(parent.as_str())));
		// 2. what is beneath the first, that one first
		let mut told = Vec::new();
		let mut page = None;
		loop {
			let held = threads.history(beneath.clone(), page).await?;
			told.splice(0..0, held.items.into_iter().map(|post| post.id));
			page = held.next;
			if page.is_none() {
				break;
			}
		}
		told.xpect_eq(vec![
			parent.clone(),
			TeamsMock::id(32),
			TeamsMock::id(33),
		]);
		// 3. answered from the channel and from beneath, both beneath it
		let answer = threads
			.send(
				channel.clone(),
				vec!["I do".into()],
				Some(parent.clone()),
				CallToken::mint(),
			)
			.await?;
		threads
			.send(
				beneath.clone(),
				vec!["and I".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		let below = async || {
			state
				.lock()
				.unwrap()
				.messages
				.iter()
				.filter(|(_, message)| message["replyToId"] == parent.as_str())
				.filter(|(_, message)| message["deletedDateTime"].is_null())
				.filter_map(|(_, message)| message["body"]["content"].as_str())
				.map(str::to_string)
				.collect::<Vec<_>>()
		};
		below().await[2..].to_vec().xpect_eq(vec!["I do", "and I"]);
		// 4. each changed by the id it was sent under
		threads
			.edit(channel.clone(), answer[0].clone(), "I did".into())
			.await?;
		below().await[2].as_str().xpect_eq("I did");
		threads.delete(channel.clone(), answer[0].clone()).await?;
		below().await.len().xpect_eq(3);
		// 5. and nothing says how far a channel is read
		threads
			.mark_read(channel, parent)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("no call for a channel");
		OK
	})
	.await;
}

/// What is no picture is kept where Teams keeps it, for those in the chat.
#[beet::test]
async fn a_file_is_shared_with_the_chat() {
	let mock = TeamsMock::new();
	let state = mock.0.clone();
	with_scopes(mock, r#""Files.ReadWrite""#, "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let file = || IntoPost::Bytes {
			media_type: MediaType::Pdf,
			bytes: b"%PDF-1.7 plan".to_vec(),
			file_stem: Some("bed: plan".into()),
		};
		for thread in [
			TeamsMock::chat_thread(TeamsMock::GROUP),
			TeamsMock::channel_thread(None),
		] {
			let sent = threads
				.send(
					thread.clone(),
					vec!["the plan".into(), file()],
					None,
					CallToken::mint(),
				)
				.await?;
			let posts = threads.history(thread, None).await?.items;
			let post = posts.iter().find(|post| post.id == sent[0]).unwrap();
			post.text.as_str().xpect_eq("the plan");
			let [held] = post.files.as_slice() else {
				bevybail!("one file was sent and {} read", post.files.len())
			};
			held.name.as_deref().unwrap().xpect_eq("bed_ plan.pdf");
			let read = threads.read_file(held.clone()).await?;
			read.media_type().clone().xpect_eq(MediaType::Pdf);
			read.bytes().to_vec().xpect_eq(b"%PDF-1.7 plan".to_vec());
		}
		let files = state.lock().unwrap().files.clone();
		files[0]
			.readers
			.clone()
			.xpect_eq(vec![TeamsMock::BILLY, TeamsMock::CASEY]);
		// a channel's folder is its team's already
		files[1].readers.is_empty().xpect_true();
		OK
	})
	.await;
}

/// A sign in asks for nobody's whole drive, so what would be kept in one is
/// refused before anything is sent, a picture beside it too.
#[beet::test]
async fn a_file_needs_a_scope_named() {
	MicrosoftTeams::scopes()
		.iter()
		.flat_map(|need| need.any_of.iter())
		.flat_map(ScopeSet::iter)
		.any(|scope| scope.contains("Files.") || scope.contains("Sites."))
		.xpect_false();
	with_scene(TeamsMock::new(), "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let asked = scene.mock.calls().len();
		let held = |media_type: MediaType, bytes: Vec<u8>| IntoPost::Bytes {
			media_type,
			bytes,
			file_stem: Some("plan".into()),
		};
		let refusals = [
			threads
				.send(
					TeamsMock::chat_thread(TeamsMock::GROUP),
					vec![
						held(MediaType::Png, TeamsMock::PICTURE.to_vec()),
						held(MediaType::Pdf, b"%PDF-1.7 plan".to_vec()),
					],
					None,
					CallToken::mint(),
				)
				.await
				.unwrap_err(),
			threads
				.read_file(VendorFile {
					reference: "https://contoso.sharepoint.com/plan.pdf".into(),
					name: Some("plan.pdf".into()),
					media_type: None,
					size: None,
				})
				.await
				.unwrap_err(),
		];
		for refusal in refusals {
			refusal
				.to_string()
				.xpect_contains("`plan.pdf`")
				.xpect_contains(
					"<MicrosoftAccount scopes=[\"Files.ReadWrite\"]/>",
				);
		}
		scene.mock.calls().len().xpect_eq(asked);
		OK
	})
	.await;
}

/// Writing chats does not do for replying in one, as the permissions of
/// <https://learn.microsoft.com/en-us/graph/api/chatmessage-replywithquote>
/// have it.
#[beet::test]
fn a_reply_takes_the_send_scope() {
	let send = MicrosoftTeams::scopes()
		.into_iter()
		.find(|need| need.used_by == "vendor-threads/send")
		.unwrap();
	for (granted, is_met) in [
		("Chat.ReadWrite ChannelMessage.Send", false),
		("Chat.ReadWrite ChannelMessage.Send ChatMessage.Send", true),
	] {
		send.is_met(&ScopeSet::parse(granted)).xpect_eq(is_met);
	}
}

/// An edit leaves a post answering what it did, its picture still on it.
#[beet::test]
async fn an_edit_changes_only_the_words() {
	with_scene(TeamsMock::new(), "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let thread = TeamsMock::chat_thread(TeamsMock::GROUP);
		let quoted = TeamsMock::id(7);
		let sent = threads
			.send(
				thread.clone(),
				vec!["look".into(), IntoPost::Bytes {
					media_type: MediaType::Png,
					bytes: TeamsMock::PICTURE.to_vec(),
					file_stem: None,
				}],
				Some(quoted.clone()),
				CallToken::mint(),
			)
			.await?;
		threads
			.edit(thread.clone(), sent[0].clone(), "see".into())
			.await?;
		let posts = threads.history(thread, None).await?.items;
		let post = posts.last().unwrap();
		post.text.as_str().xpect_eq("see");
		post.reply_to.clone().xpect_eq(Some(quoted));
		post.files.len().xpect_eq(1);
		OK
	})
	.await;
}

/// How far a chat is read only ever goes on.
#[beet::test]
async fn a_chat_is_read_so_far() {
	let mock = TeamsMock::new();
	let state = mock.0.clone();
	with_scene(mock, "", |scene| async move {
		let threads = scene.handle::<VendorThreads>().await?;
		let thread = TeamsMock::chat_thread(TeamsMock::GROUP);
		for index in [5, 4, 7] {
			threads
				.mark_read(thread.clone(), TeamsMock::id(index))
				.await?;
		}
		let marks = state.lock().unwrap().marks.clone();
		marks
			.iter()
			.map(|(action, _)| action.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["markChatUnreadForUser", "markChatReadForUser"]);
		marks[0].1["lastMessageReadDateTime"]
			.as_str()
			.unwrap()
			.xpect_eq(TeamsMock::time(5).format_iso8601());
		OK
	})
	.await;
}

/// What is said by others anywhere watched, and whom it speaks to.
#[beet::test]
async fn tells_what_is_said_and_to_whom() {
	let mock = TeamsMock::new();
	let parent = TeamsMock::id(31);
	let told = mock
		.told(|mock| {
			let (group, direct) = (TeamsMock::group(), TeamsMock::direct());
			// 1. in a group, unless it names the person, and in a chat of two
			mock.says(&group, TeamsMock::BILLY, "to all", None);
			let hi = "<at id=\"0\">Ann</at> hi";
			let named = mock.says(&group, TeamsMock::BILLY, hi, None);
			mock.revise(&group, &named, |message, _| {
				message["mentions"] = json!([{
					"id": 0,
					"mentionText": "Ann",
					"mentioned": {"user": {"id": TeamsMock::ME}},
				}]);
			});
			mock.says(&direct, TeamsMock::CASEY, "psst", None);
			mock.says(&direct, TeamsMock::ME, "what?", None);
			// 2. beneath a post of a channel, and one the person said
			let channel = TeamsMock::channel();
			let beneath = Some(parent.as_str());
			mock.says(&channel, TeamsMock::BILLY, "a reply", beneath);
			let own = mock.says(&channel, TeamsMock::ME, "my post", None);
			mock.says(&channel, TeamsMock::BILLY, "to you", Some(&own));
		})
		.await;
	told.iter()
		.map(|arrival| match &arrival.event {
			PostEvent::Posted(post) => (post.text.as_str(), arrival.addressed),
			_ => ("", false),
		})
		.collect::<Vec<_>>()
		.xpect_eq(vec![
			("to all", false),
			("hi", true),
			("psst", true),
			("a reply", false),
			("to you", true),
		]);
	told[2].thread.name.as_deref().xpect_eq(Some("Casey Cedar"));
	told[3]
		.thread
		.id
		.clone()
		.xpect_eq(TeamsMock::channel_thread(Some(parent.as_str())));
}

/// An edit and a deletion are told of where the chat was spoken in lately, no
/// matter that neither moves it, and no older message with them.
#[beet::test]
async fn tells_what_becomes_of_a_message() {
	let mock = TeamsMock::new();
	let group = TeamsMock::group();
	// said before the feed began, and lately
	let ago = Timestamp::from_millis(Timestamp::now().millis() - 300_000);
	let said = ago.millis().to_string();
	mock.0
		.lock()
		.unwrap()
		.say(&group, ago, TeamsMock::BILLY, "hi", None);
	let told = mock
		.told(|mock| {
			mock.revise(&group, &said, |message, now| {
				message["body"]["content"] = "bye".into();
				message["lastEditedDateTime"] = now.into();
			});
		})
		.await;
	let [
		PostArrival {
			event: PostEvent::Edited(post),
			..
		},
	] = told.as_slice()
	else {
		panic!("an edit was told as {told:?}");
	};
	post.text.as_str().xpect_eq("bye");
	let told = mock
		.told(|mock| {
			mock.revise(&group, &said, |message, now| {
				message["deletedDateTime"] = now.into();
			});
		})
		.await;
	matches!(told.as_slice(), [PostArrival {
		event: PostEvent::Deleted { .. },
		..
	}])
	.xpect_true();
}

/// A subscription for every chat and one a channel, each told of what becomes
/// of itself too.
#[beet::test]
async fn its_hook_conforms() {
	let mock = TeamsMock::new();
	let state = mock.0.clone();
	let watched = format!(
		r#"watch=["posts"] channels=["{}"]"#,
		TeamsMock::channel_thread(None)
	);
	with_scene(mock, &watched, |scene| async move {
		let hook = scene.hook().await?;
		hook.register(Url::parse("https://us.example.com")?)
			.await?
			.lapses
			.is_some()
			.xpect_true();
		let subscriptions = state.lock().unwrap().subscriptions.open.clone();
		subscriptions
			.iter()
			.filter_map(|held| held["resource"].as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				format!("/users/{}/chats/getAllMessages", TeamsMock::ME),
				format!("/{}/messages", TeamsMock::channel()),
			]);
		let url = subscriptions[0]["notificationUrl"].as_str().unwrap();
		url.xpect_eq("https://us.example.com/changes/hook/microsoft_teams");
		// 1. a message, as `teams-changenotifications-chatmessage` has it
		let message = json!({"value": [{
			"subscriptionId": subscriptions[0]["id"],
			"clientState": subscriptions[0]["clientState"],
			"changeType": "created",
			"resource": "chats('19:a@thread.v2')/messages('1616965872395')",
			"resourceData": {"id": "1616965872395"},
		}]});
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: Request::post(url).with_json_body(&message)?,
				old: None,
			})
			.await?;
		// 2. its authority asked for again, as
		// `change-notifications-lifecycle-events` has it
		let asked = json!({"value": [{
			"subscriptionId": subscriptions[1]["id"],
			"clientState": subscriptions[1]["clientState"],
			"lifecycleEvent": "reauthorizationRequired",
		}]});
		let (parts, body) =
			Request::post(url).with_json_body(&asked)?.into_parts();
		hook.deliver(&parts, &body.into_bytes().await?, Timestamp::now())
			.await?;
		state
			.lock()
			.unwrap()
			.subscriptions
			.reauthorized
			.clone()
			.xpect_eq(vec!["sub-2"]);
		// 3. ended
		hook.unregister().await?.xpect_true();
		state.lock().unwrap().subscriptions.open.len().xpect_eq(0);
		OK
	})
	.await;
}
