//! [`MessengerMock`], a Page's conversations as their documentation has them,
//! and the suites run over them.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use crate::mock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// One Page in memory.
#[derive(Clone)]
struct MessengerMock(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
	/// Each person who wrote, by id and name.
	people: Vec<(String, &'static str)>,
	/// Every message, in the order it was said.
	messages: Vec<Said>,
	/// Each file by its url.
	files: BTreeMap<String, (String, Vec<u8>)>,
	/// Whom the Page may no longer answer.
	past_window: Vec<String>,
	/// What was shown to whom.
	shown: Vec<(String, String)>,
	/// The app's subscriptions, and what it hears of the Page.
	subscriptions: Vec<Json>,
	installed: Vec<String>,
}

/// One message, `person` being whose conversation it is in.
#[derive(Clone)]
struct Said {
	id: String,
	person: String,
	is_page: bool,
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

	fn conversation_id(person: &str) -> String { format!("t_{person}") }

	fn say(
		&mut self,
		person: &str,
		is_page: bool,
		created: i64,
		held: Json,
	) -> String {
		let index = self.messages.len() + 1;
		// as every sample has one, and an old one a `:` too
		let id = match index % 2 {
			0 => format!("m_AG5Hz2U{index}"),
			_ => format!("mid.1457764197618:41d1{index}"),
		};
		self.messages.push(Said {
			id: id.clone(),
			person: person.into(),
			is_page,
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
		let mut json = json!({ "id": Self::conversation_id(person) });
		for field in Field::read(fields) {
			json[field.name] = match field.name {
				"id" => continue,
				"updated_time" => MetaRefusal::time(said[0].created).into(),
				// a list as a message's `to` is, assumed
				"participants" => json!({ "data": [
					self.person(person), MessengerMock::page_json(),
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
				"from" => match said.is_page {
					true => MessengerMock::page_json(),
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
		json!({
			"name": name, "email": format!("{id}@example.com"), "id": id,
		})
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
				subcode: Some(2018278),
				..MetaRefusal::new(
					403,
					10,
					"This message is sent outside of allowed window.",
				)
			});
		}
		if sent["messaging_type"] != "RESPONSE" {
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
				if !text.is_empty() && text.chars().count() <= 2_000 =>
			{
				held["message"] = text.into();
			}
			_ => return Err(MetaRefusal::INVALID),
		}
		let id = self.say(&person, true, Timestamp::now().secs(), held);
		json!({ "recipient_id": person, "message_id": id }).xok()
	}

	/// <https://developers.facebook.com/docs/graph-api/reference/v27.0/app/subscriptions>
	fn subscriptions(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		match *parts.method() {
			HttpMethod::Get => json!({ "data": self.subscriptions }).xok(),
			HttpMethod::Post => {
				let form = MetaForm::read(parts, body)?;
				let text = |name| form.text(name).ok_or(MetaRefusal::INVALID);
				text("verify_token")?;
				let object = text("object")?;
				let fields = text("fields")?
					.split(',')
					.map(|name| json!({ "name": name, "version": "v27.0" }))
					.collect::<Vec<_>>();
				self.subscriptions.retain(|held| held["object"] != object);
				self.subscriptions.push(json!({
					"object": object,
					"callback_url": text("callback_url")?,
					"active": true,
					"fields": fields,
				}));
				json!({ "success": true }).xok()
			}
			HttpMethod::Delete => {
				let object = parts.get_param("object").unwrap();
				self.subscriptions.retain(|held| held["object"] != object);
				json!({ "success": true }).xok()
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}
}

impl MessengerMock {
	const PAGE_ID: &'static str = "1755847768034402";
	const APP_ID: &'static str = "188559381496048";
	/// Two people who wrote, the first with more than is told of.
	const PETER: &'static str = "1254459154682919";
	const ROBIN: &'static str = "1254444444682919";
	const LEE: &'static str = "1254444444682920";
	/// When the first message was said.
	const BEGAN: i64 = 1_600_000_000;
	const PNG: &'static [u8] = b"\x89PNG\r\n\x1a\nmock";
	const APP_SECRET: &'static str = "mock-credential-app";

	fn new() -> Self {
		let mut state = State {
			people: vec![
				(Self::PETER.into(), "Peter Chang"),
				(Self::ROBIN.into(), "Robin"),
				(Self::LEE.into(), "Lee"),
			],
			..default()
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

	fn page_json() -> Json {
		json!({
			"name": "Community Garden",
			"email": "garden@example.com",
			"id": Self::PAGE_ID,
		})
	}

	/// Peter writes, `held` being the fields of it.
	fn writes(&self, held: Json) -> String {
		let now = Timestamp::now().secs();
		self.state().say(Self::PETER, false, now, held)
	}

	/// What the Page said, to whom.
	fn sent(&self) -> Vec<(String, Json)> {
		self.state()
			.messages
			.iter()
			.filter(|said| said.is_page)
			.map(|said| (said.person.clone(), said.held.clone()))
			.collect()
	}

	fn thread() -> VendorThreadId {
		VendorThreadId::parse(Self::PETER).unwrap()
	}

	fn ids(&self) -> VendorThreadMockIds {
		let thread = |id: &str| VendorThreadId::parse(id).unwrap();
		let actor = |id: &str| VendorActor::id("messenger", id).unwrap();
		let state = self.state();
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
			actors: [Self::PETER, Self::PAGE_ID].map(actor).to_vec(),
			person: actor(Self::ROBIN),
		}
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		let mut state = self.state();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let param = |name| parts.get_param(name);
		let limit = param("limit")
			.map(|limit| limit.parse::<usize>().unwrap())
			.unwrap_or(25);
		let ["v27.0", path @ ..] = path.as_slice() else {
			return Err(MetaRefusal::INVALID);
		};
		match (*parts.method(), path) {
			(_, [Self::APP_ID, "subscriptions"]) => {
				let token =
					format!("Bearer {}|{}", Self::APP_ID, Self::APP_SECRET);
				match parts.headers.first_raw("authorization")
					== Some(token.as_str())
				{
					true => state.subscriptions(parts, body),
					false => Err(MetaRefusal::new(
						400,
						190,
						"Invalid OAuth 2.0 Access Token",
					)),
				}
			}
			_ if MetaRefusal::check_token(parts).is_err() => {
				MetaRefusal::check_token(parts).map(|()| Json::Null)
			}
			(HttpMethod::Get, ["me"]) => json!({
				"id": Self::PAGE_ID, "name": "Community Garden",
			})
			.xok(),
			// https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations
			(HttpMethod::Get, ["me", "conversations"]) => {
				if param("platform") != Some("messenger") {
					return Err(MetaRefusal::INVALID);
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
			(HttpMethod::Get, [id]) if id.starts_with("t_") => {
				state.conversation(&id[2..], param("fields").unwrap()).xok()
			}
			(HttpMethod::Get, [id, "messages"]) => {
				let held = state
					.in_conversation(&id[2..])
					.into_iter()
					.map(|said| state.message(said, param("fields").unwrap()))
					.collect();
				State::page(held, param("after"), limit).xok()
			}
			(HttpMethod::Get, [id, "attachments"]) => {
				let said = state
					.messages
					.iter()
					.find(|said| said.id == *id)
					.ok_or(MetaRefusal::NOT_FOUND)?;
				match said.held["attachments"].clone() {
					Json::Null => json!({ "data": [] }),
					attachments => attachments,
				}
				.xok()
			}
			(HttpMethod::Post, ["me", "messages"]) => state.send(parts, body),
			// https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps
			(HttpMethod::Get, ["me", "subscribed_apps"]) => {
				json!({ "data": match state.installed.is_empty() {
					true => vec![],
					false => vec![json!({
						"category": "Business",
						"name": "My Sample App",
						"id": Self::APP_ID,
						"subscribed_fields": state.installed,
					})],
				}})
				.xok()
			}
			(HttpMethod::Post, ["me", "subscribed_apps"]) => {
				state.installed = param("subscribed_fields")
					.unwrap()
					.split(',')
					.map(str::to_string)
					.collect();
				json!({ "success": true }).xok()
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}
}

impl VendorMock for MessengerMock {
	fn install(&self, app: &mut App) { app.add_plugins(MetaPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			if parts.url().host() == Some("scontent.example.com") {
				// signed by its address, and handed no token
				if parts.headers.first_raw("authorization").is_some() {
					bevybail!("a file's own host was handed the token");
				}
				let state = this.state();
				return match state.files.get(&parts.url().to_string()) {
					Some((kind, bytes)) => Response::ok()
						.with_content_type(MediaType::from_content_type(kind))
						.with_body(bytes.clone()),
					None => Response::from_status(StatusCode::NOT_FOUND),
				}
				.xok();
			}
			match this.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		MetaRefusal::answer(refusal, "messenger", 80006, Self::PAGE_ID)
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.writes(json!({ "message": "hello, world!" }));
		}
	}
}

/// A Page whose posts are watched, its app named.
const SCENE: &str = r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_PAGE"
	app_id="188559381496048" app_secret="GARDEN_APP"/>
<Router>
	<Messenger account=$entity:garden watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: MessengerMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.with_secret("GARDEN_APP", MessengerMock::APP_SECRET)
		.run(SCENE, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	let mock = MessengerMock::new();
	let ids = mock.ids();
	run(mock, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_posts_conform() {
	run(MessengerMock::new(), async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A sticker says nothing, a share is a link and a file is asked for by its
/// message, wherever it is kept.
#[beet::test]
async fn reads_what_was_said() {
	let mock = MessengerMock::new();
	let page = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let quoted = page.writes(json!({ "message": "a_b *c*" }));
		page.writes(json!({
			"reply_to": { "mid": quoted, "is_self_reply": true },
			"shares": { "data": [
				{ "name": "A reel", "type": "reel",
					"url": "https://www.facebook.com/reel/1" },
				{ "name": "", "url": "https://example.com/sticker.png" },
			]},
		}));
		let held = threads.history(MessengerMock::thread(), None).await?.items;
		// 30 and these two, of which the last 20 are told of and one is a
		// sticker
		held.len().xpect_eq(19);
		let [.., plain, share] = held.as_slice() else {
			panic!("both were said");
		};
		plain.text.as_str().xpect_eq("a_b *c*");
		plain.author.name().xpect_eq("Peter Chang");
		share
			.text
			.as_str()
			.xpect_eq("[A reel](https://www.facebook.com/reel/1)");
		share.reply_to.clone().xpect_eq(plain.id.clone().xsome());
		// a file that is not of the message it names
		let mut file = held
			.iter()
			.find_map(|post| post.files.first().cloned())
			.unwrap();
		file.reference = format!("{}:1", plain.id).into();
		threads.read_file(file).await.xpect_err();
		OK
	})
	.await;
}

/// Nobody is answered a day after they last wrote.
#[beet::test]
async fn says_when_the_time_to_answer_ran_out() {
	let mock = MessengerMock::new();
	let page = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		page.state().past_window.push(MessengerMock::PETER.into());
		let err = threads
			.send(
				MessengerMock::thread(),
				vec!["hello".into()],
				None,
				CallToken::mint(),
			)
			.await
			.unwrap_err();
		matches!(
			err.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::ReplyPeriodOver)
		)
		.xpect_true();
		threads.show_typing(MessengerMock::thread()).await?;
		page.state().shown.clone().xpect_eq(vec![(
			MessengerMock::PETER.to_string(),
			"typing_on".to_string(),
		)]);
		OK
	})
	.await;
}

/// More than Meta tells of between two polls is never quiet.
#[beet::test]
async fn says_that_some_were_lost() {
	let mock = MessengerMock::new();
	let page = mock.clone();
	run(mock, async move |scene| {
		let feed = scene.feed("posts").await?;
		feed.pass().await?.landed.xpect_eq(0);
		for index in 0..20 {
			page.writes(json!({ "message": format!("one of 20: {index}") }));
		}
		feed.pass().await?.landed.xpect_eq(20);
		// four more than the last 20, all of them within the overlap
		for index in 0..24 {
			page.writes(json!({ "message": format!("one of 24: {index}") }));
		}
		feed.pass().await?.landed.xpect_eq(20 + 20 + 1);
		OK
	})
	.await;
}

/// `body` as Meta posts it, by
/// <https://developers.facebook.com/documentation/business-messaging/messenger-platform/webhooks#validate-payloads>.
fn delivery(page: &str) -> Request {
	let body = json!({
		"object": "page",
		"entry": [{
			"id": page,
			"time": 1458692752478_u64,
			"messaging": [{
				"sender": { "id": MessengerMock::PETER },
				"recipient": { "id": page },
				"timestamp": 1458692752478_u64,
				"message": {
					"mid": "mid.1457764197618:41d102a3e1ae206a38",
					"text": "hello, world!",
				},
			}],
		}],
	})
	.to_string();
	let signature = digest_ext::to_hex(&HmacSha256::sign(
		MessengerMock::APP_SECRET.as_bytes(),
		body.as_bytes(),
	));
	Request::post("https://us.example.com/changes/hook/messenger")
		.with_header_raw("x-hub-signature-256", &format!("sha256={signature}"))
		.with_body(body)
}

/// The app is told at one address, proven as it is given and never taken from
/// whoever has it.
#[beet::test]
async fn is_told_at_one_address() {
	let mock = MessengerMock::new();
	let page = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let base = || Url::parse("https://us.example.com");
		// 1. told elsewhere already
		page.state().subscriptions = vec![json!({
			"object": "page",
			"callback_url": "https://them.example.com/webhooks",
			"active": true,
			"fields": [{ "name": "feed", "version": "v27.0" }],
		})];
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/webhooks");
		hook.unregister().await?;
		page.state().subscriptions.len().xpect_eq(1);
		// 2. told here, with what the app heard of the Page before
		page.state().subscriptions.clear();
		page.state().installed = vec!["feed".into()];
		hook.register(base()?).await?;
		page.state()
			.installed
			.clone()
			.xpect_eq(vec!["feed".to_string(), "messages".to_string()]);
		page.state().subscriptions[0]["callback_url"]
			.as_str()
			.unwrap()
			.xpect_eq("https://us.example.com/changes/hook/messenger");
		// 3. what it is sent
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: delivery(MessengerMock::PAGE_ID),
				old: None,
			})
			.await?;
		let read = async |request: Request| {
			let (parts, body) = request.into_parts();
			hook.hook.read(parts, body.into_bytes().await?).await
		};
		matches!(
			read(delivery(MessengerMock::PAGE_ID)).await?,
			HookDelivery::Wake
		)
		.xpect_true();
		matches!(
			read(delivery("another page")).await?,
			HookDelivery::Changes(changes) if changes.is_empty()
		)
		.xpect_true();
		// 4. the address asked after, by who was given its secret alone
		let known = hook.minted.get().await?.unwrap();
		for (token, is_known) in
			[(known.expose(), true), ("meatyhamhock", false)]
		{
			let (parts, _) =
				Request::get("https://us.example.com/changes/hook/messenger")
					.with_param("hub.mode", "subscribe")
					.with_param("hub.challenge", "1158201444")
					.with_param("hub.verify_token", token)
					.into_parts();
			let answer =
				hook.deliver(&parts, &default(), Timestamp::now()).await?;
			match answer {
				Some(answer) => {
					is_known.xpect_true();
					answer.text().await?.xpect_eq("1158201444");
				}
				None => {
					is_known.xpect_false();
				}
			}
		}
		// 5. told no more
		hook.unregister().await?.xpect_true();
		page.state().subscriptions.len().xpect_eq(0);
		OK
	})
	.await;
}

/// `examples/messenger_chatbot.bsx` with a scripted model: whoever writes is
/// answered, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_person_is_answered() {
	const CHATBOT: &str = r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_PAGE"/>
<Router>
	<ChangeRoutes/>
	<Messenger account=$entity:garden watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = MessengerMock::new();
	let page = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			// 1. the thread the example ships, its model scripted
			let tag = scene.feed("posts").await?.tag().clone();
			let router = tag
				.with_state::<AncestorQuery<Entity, With<Router>>, _>(
					|entity, routers| routers.get(entity).unwrap(),
				)
				.await?;
			let package = scene.world().with(PackageStore::get).await?;
			let thread =
				include_str!("../../examples/templates/VendorThread.bsx")
					.replace(
						"ModelStreamer{provider:OpenAi}",
						"MockPostStreamer",
					);
			package
				.insert(&fwd_path!("templates/VendorThread.bsx"), thread)
				.await?;
			let router = scene.world().entity(router);
			router
				.insert(
					LinkedPackage::compile_documents(&scene.world(), &package)
						.await?,
				)
				.await?;
			// 2. a poll from now, then somebody writes
			let poll = || Request::get("changes/poll");
			router.exchange(poll()).await.into_result().await?;
			page.writes(json!({ "message": "when are you open?" }));
			router.exchange(poll()).await.into_result().await?;
			for _ in 0..500 {
				if !page.sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// 3. nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = page.sent();
			sent.len().xpect_eq(1);
			sent[0].0.as_str().xpect_eq(MessengerMock::PETER);
			sent[0].1["message"]
				.as_str()
				.unwrap()
				.xpect_contains("when are you open?");
			OK
		})
		.await
		.unwrap();
}
