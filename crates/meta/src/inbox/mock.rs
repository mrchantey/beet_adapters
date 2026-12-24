//! [`InboxMock`], the conversations of a Page or an Instagram account as
//! their documentation has them.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use super::*;
use crate::mock::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// One inbox in memory.
#[derive(Clone)]
pub(crate) struct InboxMock(Arc<Mutex<State>>);

struct State {
	platform: &'static InboxPlatform,
	/// The Page or the account, by id and name.
	owner: (&'static str, &'static str),
	/// Each person who wrote, by id and name.
	people: Vec<(String, &'static str)>,
	/// Every message, in the order it was said.
	messages: Vec<Said>,
	/// Each file by its url.
	files: BTreeMap<String, (String, Vec<u8>)>,
	/// Whom nobody may answer any longer.
	past_window: Vec<String>,
	/// What was shown to whom.
	shown: Vec<(String, String)>,
	/// What the app hears of it.
	subscribed: Vec<String>,
}

/// One message, `person` being whose conversation it is in.
#[derive(Clone)]
struct Said {
	id: String,
	person: String,
	is_owner: bool,
	created: i64,
	/// The fields that hold something.
	held: Json,
}

/// One field of `fields`, by
/// <https://developers.facebook.com/docs/graph-api/guides/field-expansion>.
struct Field<'a> {
	name: &'a str,
	limit: usize,
	inner: &'a str,
}

impl<'a> Field<'a> {
	fn read(fields: &'a str) -> Vec<Self> {
		let mut depth = 0;
		fields
			.split(|char: char| {
				match char {
					'{' => depth += 1,
					'}' => depth -= 1,
					_ => {}
				}
				char == ',' && depth == 0
			})
			.map(|field| {
				let (head, inner) = match field.split_once('{') {
					Some((head, inner)) => {
						(head, inner.strip_suffix('}').unwrap())
					}
					None => (field, ""),
				};
				let (name, limit) = match head.split_once(".limit(") {
					Some((name, limit)) => (
						name,
						limit.strip_suffix(')').unwrap().parse().unwrap(),
					),
					None => (head, 25),
				};
				Self { name, limit, inner }
			})
			.collect()
	}
}

impl State {
	/// The most a page of conversations holds, fewer than are asked for, as
	/// <https://developers.facebook.com/docs/graph-api/results> allows.
	const PAGE: usize = 2;

	fn conversation_id(&self, person: &str) -> String {
		format!("{}{person}", self.conversation_prefix())
	}

	/// As every sample has one: a word, then whatever.
	fn conversation_prefix(&self) -> &'static str {
		match self.is_instagram() {
			true => "aWdfZAG06",
			false => "t_",
		}
	}

	fn is_instagram(&self) -> bool { self.platform.product == "instagram" }

	/// What its edges are beneath: "Always use the Instagram account ID", by
	/// <https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login/get-started>.
	fn root(&self) -> &'static str {
		match self.is_instagram() {
			true => self.owner.0,
			false => "me",
		}
	}

	fn say(
		&mut self,
		person: &str,
		is_owner: bool,
		created: i64,
		held: Json,
	) -> String {
		let index = self.messages.len() + 1;
		// as every sample has one, and an old one a `:` too
		let id = match index % 2 {
			_ if self.is_instagram() => format!("aWdGGiblWZ{index}"),
			0 => format!("m_AG5Hz2U{index}"),
			_ => format!("mid.1457764197618:41d1{index}"),
		};
		self.messages.push(Said {
			id: id.clone(),
			person: person.into(),
			is_owner,
			created,
			held,
		});
		id
	}

	fn in_conversation(&self, person: &str) -> Vec<&Said> {
		self.messages
			.iter()
			.rev()
			.filter(|said| said.person == person)
			.collect()
	}

	/// `items` from the cursor `after`, by
	/// <https://developers.facebook.com/docs/graph-api/results>.
	fn page(items: Vec<Json>, after: Option<&str>, limit: usize) -> Json {
		let start = after.map_or(0, |after| {
			after
				.strip_prefix("QVFI")
				.unwrap()
				.parse::<usize>()
				.unwrap()
		});
		let end = (start + limit).min(items.len());
		let mut paging = json!({ "cursors": {
			"before": format!("QVFI{start}"), "after": format!("QVFI{end}"),
		}});
		if end < items.len() {
			paging["next"] =
				json!("https://graph.facebook.com/v27.0/next?access_token=no");
		}
		json!({ "data": items[start..end], "paging": paging })
	}

	/// <https://developers.facebook.com/docs/graph-api/reference/conversation>
	fn conversation(&self, person: &str, fields: &str) -> Json {
		let said = self.in_conversation(person);
		let mut json = json!({ "id": self.conversation_id(person) });
		for field in Field::read(fields) {
			json[field.name] = match field.name {
				"id" => continue,
				"updated_time" => MetaRefusal::time(said[0].created).into(),
				// a list as a message's `to` is, assumed
				"participants" => json!({ "data": [
					self.person(person), self.owner(),
				]}),
				"messages" => {
					// one before them would answer that it was deleted
					assert!(field.limit <= 20 || field.inner.is_empty());
					let messages = said
						.iter()
						.map(|said| self.message(said, field.inner))
						.collect();
					Self::page(messages, None, field.limit)
				}
				name => panic!("a conversation has no field `{name}`"),
			};
		}
		json
	}

	/// <https://developers.facebook.com/docs/graph-api/reference/message>
	fn message(&self, said: &Said, fields: &str) -> Json {
		let mut json = json!({ "id": said.id });
		for field in Field::read(fields) {
			let value = match field.name {
				"id" => continue,
				"created_time" => MetaRefusal::time(said.created).into(),
				"from" => match said.is_owner {
					true => self.owner(),
					false => self.person(&said.person),
				},
				// "you need to request the sub-fields also in order to
				// retrieve the data"
				"shares" if field.inner.is_empty() => continue,
				"message" | "reply_to" | "attachments" | "shares" => {
					said.held[field.name].clone()
				}
				name => panic!("a message has no field `{name}`"),
			};
			// "Empty fields are omitted"
			if !value.is_null() {
				json[field.name] = value;
			}
		}
		json
	}

	fn person(&self, id: &str) -> Json {
		let (_, name) =
			self.people.iter().find(|(held, _)| held == id).unwrap();
		self.named(id, name)
	}

	fn owner(&self) -> Json { self.named(&self.owner.0, self.owner.1) }

	/// A username for Instagram alone, and an email for Messenger alone.
	fn named(&self, id: &str, name: &str) -> Json {
		match self.is_instagram() {
			true => json!({ "username": name, "id": id }),
			false => json!({
				"name": name, "email": format!("{id}@example.com"), "id": id,
			}),
		}
	}

	/// Keep a file at an address of its own, answering the attachment it is,
	/// by <https://developers.facebook.com/docs/graph-api/reference/message>.
	fn keep(&mut self, name: &str, kind: &str, bytes: Vec<u8>) -> Json {
		let id = 1_000 + self.files.len();
		// one of whichever host keeps it, assumed
		let url = format!(
			"https://scontent.example.com/v/t1/{id}_n.png?oh=00_Af%2B&oe=57AF5C03"
		);
		self.files.insert(url.clone(), (kind.into(), bytes));
		let mut json = json!({ "id": id.to_string(), "name": name });
		match kind.starts_with("image/") {
			true => {
				json["image_data"] = json!({
					"width": 100, "height": 100, "url": url,
					"render_as_sticker": false,
				})
			}
			false => json["file_url"] = json!(url),
		}
		json
	}

	/// <https://developers.facebook.com/documentation/business-messaging/messenger-platform/send-messages>
	fn send(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		// 1. as json, or a form holding a file
		let content_type =
			parts.headers.first_raw("content-type").unwrap_or_default();
		let (sent, file) = match content_type.starts_with("application/json") {
			true => (
				serde_json::from_slice::<Json>(body)
					.map_err(|_| MetaRefusal::INVALID)?,
				None,
			),
			false => {
				let form = MetaForm::read(parts, body)?;
				let mut sent = json!({});
				for name in ["recipient", "message", "reply_to"] {
					if let Some(text) = form.text(name) {
						sent[name] = serde_json::from_str(&text)
							.map_err(|_| MetaRefusal::INVALID)?;
					}
				}
				sent["messaging_type"] = form.text("messaging_type").into();
				(sent, form.media("filedata")?.xsome())
			}
		};
		// Instagram takes a file by its public address alone
		assert!(file.is_none() || !self.is_instagram());
		// 2. to whom
		let person = sent["recipient"]["id"].as_str().unwrap_or_default();
		if !self.people.iter().any(|(id, _)| id == person) {
			return Err(MetaRefusal {
				subcode: Some(2018001),
				..MetaRefusal::new(400, 100, "No matching user found")
			});
		}
		let person = person.to_string();
		if let Some(action) = sent["sender_action"].as_str() {
			// "should only include the `sender_action` parameter and the
			// `recipient` object"
			assert_eq!(sent.as_object().unwrap().len(), 2);
			self.shown.push((person.clone(), action.into()));
			return json!({ "recipient_id": person }).xok();
		}
		if self.past_window.contains(&person) {
			return Err(MetaRefusal {
				subcode: Some(match self.is_instagram() {
					true => 2534022,
					false => 2018278,
				}),
				..MetaRefusal::new(
					403,
					10,
					"This message is sent outside of allowed window.",
				)
			});
		}
		if !self.is_instagram() && sent["messaging_type"] != "RESPONSE" {
			return Err(MetaRefusal::INVALID);
		}
		// 3. what
		let mut held = json!({ "reply_to": sent["reply_to"] });
		match (file, sent["message"]["text"].as_str()) {
			(Some(media), None) => {
				assert!(
					sent["message"]["attachment"]["type"].as_str().is_some()
				);
				let kind = media.media_type().to_string();
				let file = self.keep("sent.png", &kind, media.bytes().to_vec());
				held["attachments"] = json!({ "data": [file] });
			}
			(None, Some(text))
				if !text.is_empty()
					&& match self.is_instagram() {
						true => text.len() <= 1_000,
						false => text.chars().count() <= 2_000,
					} =>
			{
				held["message"] = text.into();
			}
			_ => return Err(MetaRefusal::INVALID),
		}
		let id = self.say(&person, true, Timestamp::now().secs(), held);
		json!({ "recipient_id": person, "message_id": id }).xok()
	}
}

impl InboxMock {
	/// See [`State::page`].
	#[cfg(feature = "instagram")]
	pub fn page(items: Vec<Json>, after: Option<&str>, limit: usize) -> Json {
		State::page(items, after, limit)
	}

	/// Two people who wrote, the first with more than is told of.
	pub const PETER: &'static str = "1254459154682919";
	const ROBIN: &'static str = "1254444444682919";
	const LEE: &'static str = "1254444444682920";
	/// When the first message was said.
	const BEGAN: i64 = 1_600_000_000;
	const PNG: &'static [u8] = b"\x89PNG\r\n\x1a\nmock";

	/// The inbox of `owner`, by its id and name.
	pub fn new(
		platform: &'static InboxPlatform,
		owner: (&'static str, &'static str),
	) -> Self {
		let mut state = State {
			platform,
			owner,
			people: vec![
				(Self::PETER.into(), "Peter Chang"),
				(Self::ROBIN.into(), "Robin"),
				(Self::LEE.into(), "Lee"),
			],
			messages: default(),
			files: default(),
			past_window: default(),
			shown: default(),
			subscribed: default(),
		};
		for person in [Self::LEE, Self::ROBIN] {
			state.say(
				person,
				false,
				Self::BEGAN,
				json!({ "message": "hello, world!" }),
			);
		}
		for index in 1..=30 {
			let mut held = json!({ "message": format!("said {index}") });
			if index == 25 {
				let file = state.keep("cat.png", "image/png", Self::PNG.into());
				held["attachments"] = json!({ "data": [file] });
			}
			// a sticker, which says nothing
			if index == 28 {
				let mut file = state.keep("", "image/png", Self::PNG.into());
				file["image_data"]["render_as_sticker"] = true.into();
				held = json!({ "attachments": { "data": [file] } });
			}
			state.say(Self::PETER, false, Self::BEGAN + index, held);
		}
		Self(Arc::new(Mutex::new(state)))
	}

	fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap() }

	/// Peter writes, `held` being the fields of it.
	pub fn writes(&self, held: Json) -> String {
		let now = Timestamp::now().secs();
		self.state().say(Self::PETER, false, now, held)
	}

	/// What was answered, to whom.
	pub fn sent(&self) -> Vec<(String, Json)> {
		self.state()
			.messages
			.iter()
			.filter(|said| said.is_owner)
			.map(|said| (said.person.clone(), said.held.clone()))
			.collect()
	}

	/// Peter may be answered no longer.
	pub fn end_window(&self) {
		self.state().past_window.push(Self::PETER.into());
	}

	pub fn shown(&self) -> Vec<(String, String)> { self.state().shown.clone() }

	/// What the app hears of it.
	pub fn subscribed(&self) -> Vec<String> { self.state().subscribed.clone() }

	/// The app hears of `field` alone, by another's asking.
	#[cfg(feature = "messenger")]
	pub fn subscribe(&self, field: &str) {
		self.state().subscribed = vec![field.into()];
	}

	/// A message to `id` as Meta posts it, by
	/// <https://developers.facebook.com/documentation/business-messaging/messenger-platform/webhooks#validate-payloads>
	/// and
	/// <https://developers.facebook.com/documentation/instagram-platform/webhooks/examples>.
	fn delivery(&self, id: &str) -> Request {
		let platform = self.state().platform;
		let body = json!({
			"object": platform.object,
			"entry": [{
				"id": id,
				"time": 1458692752478_u64,
				"messaging": [{
					"sender": { "id": Self::PETER },
					"recipient": { "id": id },
					"timestamp": 1458692752478_u64,
					"message": {
						"mid": "mid.1457764197618:41d102a3e1ae206a38",
						"text": "hello, world!",
					},
				}],
			}],
		})
		.to_string();
		MetaAppMock::delivery(platform.product, body)
	}

	/// `hook` wakes for what it is sent of this inbox and of no other, proven
	/// either way, and says whose the address is.
	pub async fn check_hook(
		&self,
		scene: &MockScene,
		hook: &ProductHook,
	) -> Result {
		let owner = self.state().owner.0;
		ChangeChecks::new(&scene.mock)
			.hook(hook, MockDeliveries {
				good: self.delivery(owner),
				old: None,
			})
			.await?;
		let read = async |request: Request| {
			let (parts, body) = request.into_parts();
			hook.hook.read(parts, body.into_bytes().await?).await
		};
		matches!(read(self.delivery(owner)).await?, HookDelivery::Wake)
			.xpect_true();
		matches!(
			read(self.delivery("another")).await?,
			HookDelivery::Changes(changes) if changes.is_empty()
		)
		.xpect_true();
		MetaAppMock::check_handshake(hook).await
	}

	/// The one with Peter.
	pub fn thread() -> VendorThreadId {
		VendorThreadId::parse(Self::PETER).unwrap()
	}

	pub fn ids(&self) -> VendorThreadMockIds {
		let state = self.state();
		let thread = |id: &str| VendorThreadId::parse(id).unwrap();
		let actor =
			|id: &str| VendorActor::id(state.platform.product, id).unwrap();
		let posts = state
			.in_conversation(Self::PETER)
			.into_iter()
			.rev()
			.enumerate()
			.filter(|(index, _)| *index != 27)
			.map(|(_, said)| VendorPostId::parse(&said.id).unwrap())
			.collect::<Vec<_>>();
		VendorThreadMockIds {
			thread: Self::thread(),
			file: Some((posts[24].clone(), Self::PNG.into())),
			posts,
			threads: [Self::PETER, Self::ROBIN, Self::LEE].map(thread).to_vec(),
			actors: [Self::PETER, state.owner.0].map(actor).to_vec(),
			person: actor(Self::ROBIN),
		}
	}

	/// A file at the address it was signed for, `None` where `parts` asks
	/// another host.
	pub fn file(&self, parts: &RequestParts) -> Option<Result<Response>> {
		if parts.url().host() != Some("scontent.example.com") {
			return None;
		}
		if parts.headers.first_raw("authorization").is_some() {
			return Some(Err(bevyhow!(
				"a file's own host was handed the token"
			)));
		}
		match self.state().files.get(&parts.url().to_string()) {
			Some((kind, bytes)) => Response::ok()
				.with_content_type(MediaType::from_content_type(kind))
				.with_body(bytes.clone()),
			None => Response::from_status(StatusCode::NOT_FOUND),
		}
		.xok()
		.xsome()
	}

	/// What `path` under the version of the API answers, `None` for one that is
	/// no conversation's.
	pub fn reply(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Option<Result<Json, MetaRefusal>> {
		let mut state = self.state();
		let param = |name| parts.get_param(name);
		let limit = param("limit")
			.map(|limit| limit.parse::<usize>().unwrap())
			.unwrap_or(25);
		let prefix = state.conversation_prefix();
		let root = state.root();
		match (*parts.method(), path) {
			// https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations
			(HttpMethod::Get, [id, "conversations"]) if *id == root => {
				if param("platform") != Some(state.platform.product) {
					return Some(Err(MetaRefusal::INVALID));
				}
				let mut people = Vec::<&str>::new();
				for said in state.messages.iter().rev() {
					if !people.contains(&said.person.as_str()) {
						people.push(&said.person);
					}
				}
				let fields = param("fields").unwrap_or("id,updated_time");
				let held = people
					.into_iter()
					.filter(|person| {
						param("user_id").is_none_or(|id| id == *person)
					})
					.map(|person| state.conversation(person, fields))
					.collect();
				State::page(held, param("after"), limit.min(State::PAGE)).xok()
			}
			(HttpMethod::Get, [id]) if id.starts_with(prefix) => state
				.conversation(&id[prefix.len()..], param("fields").unwrap())
				.xok(),
			(HttpMethod::Get, [id, "messages"]) => {
				let held = state
					.in_conversation(&id[prefix.len()..])
					.into_iter()
					.map(|said| state.message(said, param("fields").unwrap()))
					.collect();
				State::page(held, param("after"), limit).xok()
			}
			// https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations#get-information-about-a-message
			// its `attachments` edge is a Page's alone, and not answered:
			// https://developers.facebook.com/docs/graph-api/reference/message/attachments
			(HttpMethod::Get, [id]) => {
				let said = state.messages.iter().find(|said| said.id == *id)?;
				Ok(state.message(said, param("fields").unwrap()))
			}
			(HttpMethod::Post, [id, "messages"]) if *id == root => {
				state.send(parts, body)
			}
			// https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps
			// and https://developers.facebook.com/docs/graph-api/reference/shadow-ig-user/subscribed_apps,
			// which does not say what it lists, assumed to be an id
			(HttpMethod::Get, [id, "subscribed_apps"]) if *id == root => {
				let app = match state.is_instagram() {
					true => json!({ "id": MetaAppMock::ID }),
					false => json!({
						"category": "Business",
						"name": "My Sample App",
						"id": MetaAppMock::ID,
						"subscribed_fields": state.subscribed,
					}),
				};
				json!({ "data": match state.subscribed.is_empty() {
					true => vec![],
					false => vec![app],
				}})
				.xok()
			}
			(HttpMethod::Post, [id, "subscribed_apps"]) if *id == root => {
				state.subscribed = param("subscribed_fields")
					.unwrap()
					.split(',')
					.map(str::to_string)
					.collect();
				json!({ "success": true }).xok()
			}
			_ => return None,
		}
		.xsome()
	}
}
