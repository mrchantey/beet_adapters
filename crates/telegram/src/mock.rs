//! [`TelegramMock`], one bot in memory, and the suites run over it.
//!
//! Each update is a sample of <https://core.telegram.org/bots/webhooks>, or is
//! put together from the fields of <https://core.telegram.org/bots/api>. No page
//! lists the words of a refusal, so they are assumed.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

#[derive(Clone, Default)]
struct TelegramMock(Arc<Mutex<BotState>>);

#[derive(Default)]
struct BotState {
	/// What waits to be told, by its number.
	queue: BTreeMap<i64, Json>,
	/// How many updates there have been.
	told: i64,
	/// The method and the arguments of each message made or changed.
	acts: Vec<(String, Json)>,
	/// By id.
	files: HashMap<String, Bytes>,
	/// What `setWebhook` was called with.
	hook: Option<Json>,
	/// Whether no picture is one it would show.
	refuses_photos: bool,
	/// The chat this one goes on as.
	moved_to: Option<i64>,
}

/// A code and the words beside it.
type Refusal = (u16, &'static str);

impl TelegramMock {
	const ID: i64 = 123_456;
	const TEST: i64 = 1_111_111;
	const GROUP: i64 = -1_001_234_567_890;
	const NOT_FOUND: Refusal = (400, "Bad Request: chat not found");
	const INVALID: Refusal = (400, "Bad Request: wrong parameters");

	fn state(&self) -> MutexGuard<'_, BotState> { self.0.lock().unwrap() }

	fn thread() -> VendorThreadId {
		VendorThreadId::from_parts(&[&Self::TEST.to_string()]).unwrap()
	}

	fn ids() -> VendorThreadMockIds {
		VendorThreadMockIds {
			thread: Self::thread(),
			posts: vec![VendorPostId::parse("1365").unwrap()],
			file: None,
			threads: Vec::new(),
			actors: Vec::new(),
			person: VendorActor::id(Telegram::ID, &Self::TEST.to_string())
				.unwrap(),
		}
	}

	/// Tell the bot of `update` under the next number.
	fn tell(&self, update: Json) {
		let mut state = self.state();
		state.told += 1;
		let number = 10_000 + state.told;
		state.queue.insert(number, numbered(number, update));
	}

	/// The methods called to make or change a message, with their arguments.
	fn acts(&self) -> Vec<(String, Json)> { self.state().acts.clone() }

	fn reply(
		&self,
		method: &str,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, Refusal> {
		let (arguments, file) = Self::arguments(parts, body)?;
		let mut state = self.state();
		match method {
			// https://core.telegram.org/bots/api#getme
			"getMe" => json!({
				"id": Self::ID,
				"is_bot": true,
				"first_name": "Garden",
				"username": "beetmania_bot",
				"can_join_groups": true,
				"can_read_all_group_messages": false,
			})
			.xok(),
			// https://core.telegram.org/bots/api#getupdates
			"getUpdates" => {
				if state.hook.is_some() {
					return Err((
						409,
						"Conflict: can't use getUpdates method while webhook \
						 is active",
					));
				}
				if let Some(offset) = arguments["offset"].as_i64() {
					state.queue.retain(|number, _| *number >= offset);
				}
				let limit = arguments["limit"].as_u64().unwrap_or(100);
				state
					.queue
					.values()
					.take(limit as usize)
					.cloned()
					.collect::<Json>()
					.xok()
			}
			// https://core.telegram.org/bots/api#setwebhook
			"setWebhook" => {
				state.hook = Some(arguments);
				json!(true).xok()
			}
			// https://core.telegram.org/bots/api#deletewebhook
			"deleteWebhook" => {
				state.hook = None;
				json!(true).xok()
			}
			// https://core.telegram.org/bots/api#webhookinfo
			"getWebhookInfo" => json!({
				"url": state.hook.as_ref().map_or("", |hook| {
					hook["url"].as_str().unwrap()
				}),
				"has_custom_certificate": false,
				"pending_update_count": state.queue.len(),
			})
			.xok(),
			// https://core.telegram.org/bots/api#getfile
			"getFile" => {
				let id = arguments["file_id"].as_str().unwrap_or_default();
				let bytes = state
					.files
					.get(id)
					.ok_or((400, "Bad Request: invalid file_id"))?;
				json!({
					"file_id": id,
					"file_unique_id": "AgADbXXXXXXXXXXX",
					"file_size": bytes.len(),
					"file_path": format!("photos/{id}.jpg"),
				})
				.xok()
			}
			_ => {
				let sent = Self::act(&mut state, method, &arguments, file)?;
				state.acts.push((method.into(), arguments));
				sent.xok()
			}
		}
	}

	/// A call that says something, or changes what was said.
	fn act(
		state: &mut BotState,
		method: &str,
		arguments: &Json,
		file: Option<MediaBytes>,
	) -> Result<Json, Refusal> {
		if let Some(field) = [
			("sendMessage", "text"),
			("editMessageText", "text"),
			("editMessageCaption", "caption"),
		]
		.into_iter()
		.find_map(|(held, field)| (held == method).then_some(field))
		{
			let text = arguments[field].as_str().ok_or(Self::INVALID)?;
			if text.is_empty() || text.encode_utf16().count() > 4_096 {
				return Err((400, "Bad Request: message is too long"));
			}
		}
		// "blockquote and expandable_blockquote entities can't be nested", from
		// https://core.telegram.org/bots/api#formatting-options
		if Self::nests_quotes(&arguments["entities"])
			|| Self::nests_quotes(&arguments["caption_entities"])
		{
			return Err((400, "Bad Request: can't parse entities"));
		}
		if arguments["chat_id"].is_null() {
			return Err(Self::NOT_FOUND);
		}
		// an edit to what it says already
		if method.starts_with("edit")
			&& state
				.acts
				.last()
				.is_some_and(|(last, held)| last == method && held == arguments)
		{
			return Err((
				400,
				"Bad Request: message is not modified: specified new message \
				 content and reply markup are exactly the same",
			));
		}
		let mut message = json!({
			"message_id": 2_000 + state.acts.len(),
			"date": 1_441_645_600,
			"chat": { "id": arguments["chat_id"], "type": "private" },
			"from": {
				"id": Self::ID, "is_bot": true, "first_name": "Garden",
			},
		});
		match method {
			"sendMessage" => message["text"] = arguments["text"].clone(),
			"sendPhoto" | "sendAnimation" | "sendDocument" => {
				let file = file.ok_or(Self::INVALID)?;
				if method == "sendPhoto" && state.refuses_photos {
					return Err((400, "Bad Request: PHOTO_INVALID_DIMENSIONS"));
				}
				let id = format!("AwADBAADb{}", state.files.len());
				let size = file.bytes().len();
				state.files.insert(id.clone(), file.bytes().clone());
				let held = json!({
					"file_id": id, "file_unique_id": "u", "file_size": size,
				});
				match method {
					"sendPhoto" => message["photo"] = json!([held]),
					_ => message["document"] = held,
				}
			}
			"editMessageText" | "editMessageCaption" => {}
			"deleteMessage" | "sendChatAction" => return json!(true).xok(),
			_ => return Err((404, "Not Found")),
		}
		message.xok()
	}

	/// Whether any two quotes of `entities` share a character.
	fn nests_quotes(entities: &Json) -> bool {
		let quotes = entities
			.as_array()
			.into_iter()
			.flatten()
			.filter(|entity| entity["type"] == "blockquote")
			.map(|entity| {
				let start = entity["offset"].as_u64().unwrap_or_default();
				start..start + entity["length"].as_u64().unwrap_or_default()
			})
			.collect::<Vec<_>>();
		quotes.iter().enumerate().any(|(i, quote)| {
			quotes
				.iter()
				.skip(i + 1)
				.any(|other| quote.start < other.end && other.start < quote.end)
		})
	}

	/// What a method is called with, by json or by a form, a form's own file
	/// apart.
	fn arguments(
		parts: &RequestParts,
		body: &[u8],
	) -> Result<(Json, Option<MediaBytes>), Refusal> {
		let content = parts.headers.first_raw("content-type").unwrap_or("");
		if !content.starts_with("multipart/form-data") {
			return serde_json::from_slice(body)
				.map(|arguments| (arguments, None))
				.map_err(|_| Self::INVALID);
		}
		let form =
			Multipart::parse(content, body).map_err(|_| Self::INVALID)?;
		let mut arguments = json!({});
		let mut file = None;
		for part in form.into_parts() {
			if part.filename().is_some() {
				file = Some(part.media().clone());
				continue;
			}
			let text = part.media().as_utf8().map_err(|_| Self::INVALID)?;
			// words are themselves, and anything else is json
			let value = match part.name() {
				Some("caption") => text.into(),
				_ => serde_json::from_str(text)
					.unwrap_or_else(|_| Json::from(text)),
			};
			arguments[part.name().unwrap_or_default()] = value;
		}
		(arguments, file).xok()
	}

	/// <https://core.telegram.org/bots/api#making-requests>
	fn refusal((code, description): Refusal, parameters: Json) -> Response {
		let mut body = json!({
			"ok": false, "error_code": code, "description": description,
		});
		if !parameters.is_null() {
			body["parameters"] = parameters;
		}
		Response::from_status(StatusCode::new(code))
			.with_header("content-type", "application/json")
			.with_body(body.to_string())
	}

	/// The path beneath the bot's token, a file's kept apart. `None` for a
	/// token that is no bot's.
	fn path(parts: &RequestParts) -> Option<(bool, String)> {
		let path = parts.url().path();
		let is_file = path.first().is_some_and(|part| part == "file");
		let mut path = path.iter().skip(usize::from(is_file));
		path.next()?
			.strip_prefix("bot")?
			.starts_with(MockTransport::CREDENTIAL)
			.then(|| {
				let rest = path.map(SmolStr::as_str).collect::<Vec<_>>();
				(is_file, rest.join("/"))
			})
	}
}

impl VendorMock for TelegramMock {
	fn install(&self, app: &mut App) { app.add_plugins(TelegramPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let Some((is_file, path)) = Self::path(&parts) else {
				return Self::refusal((401, "Unauthorized"), Json::Null).xok();
			};
			if is_file {
				let id =
					path.trim_start_matches("photos/").trim_end_matches(".jpg");
				return match this.state().files.get(id) {
					Some(bytes) => Response::ok()
						.with_header("content-type", "application/octet-stream")
						.with_body(bytes.clone()),
					None => Self::refusal((404, "Not Found"), Json::Null),
				}
				.xok();
			}
			if let Some(to) = this.state().moved_to
				&& path == "sendMessage"
			{
				return Self::refusal(
					(
						400,
						"Bad Request: group chat was upgraded to a supergroup \
						 chat",
					),
					json!({ "migrate_to_chat_id": to }),
				)
				.xok();
			}
			// held a moment where nothing waits, as a long poll is
			let is_held = path == "getUpdates"
				&& Self::arguments(&parts, &body)
					.is_ok_and(|(held, _)| held["timeout"] != 0);
			if is_held && this.state().queue.is_empty() {
				time_ext::sleep_millis(20).await;
			}
			match this.reply(&path, &parts, &body) {
				Ok(result) => Response::with_json(
					&json!({ "ok": true, "result": result }),
				),
				Err(refusal) => Self::refusal(refusal, Json::Null).xok(),
			}
		})
	}

	/// A token has no scopes, a bot no quota, and an old place in the queue is
	/// answered from its oldest.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_poll = request.url().to_string().contains("getUpdates");
		match refusal {
			MockRefusal::LapsedToken => {
				Self::refusal((401, "Unauthorized"), Json::Null)
			}
			MockRefusal::Forbidden => Self::refusal(
				(403, "Forbidden: bot was blocked by the user"),
				Json::Null,
			),
			MockRefusal::NotFound if is_poll => return None,
			MockRefusal::NotFound => Self::refusal(Self::NOT_FOUND, Json::Null),
			MockRefusal::Throttled { wait } => Self::refusal(
				(429, "Too Many Requests: retry later"),
				json!({ "retry_after": wait.as_secs_f64().ceil() as u32 }),
			),
			MockRefusal::Unavailable => {
				Self::refusal((502, "Bad Gateway"), Json::Null)
			}
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			let id = 1_365 + self.state().told;
			self.tell(json!({ "message": said(json!({
				"message_id": id, "text": "when do I sow?",
			}))}));
		}
	}
}

fn numbered(number: i64, mut update: Json) -> Json {
	update["update_id"] = number.into();
	update
}

/// `message` from Test in a chat with the bot, with what every sample has beside
/// its own.
fn said(message: Json) -> Json {
	let mut whole = json!({
		"date": 1441645532,
		"chat": {
			"last_name": "Test Lastname",
			"id": TelegramMock::TEST,
			"type": "private",
			"first_name": "Test Firstname",
			"username": "Testusername",
		},
		"message_id": 1365,
		"from": {
			"last_name": "Test Lastname",
			"id": TelegramMock::TEST,
			"first_name": "Test Firstname",
			"username": "Testusername",
		},
	});
	for (key, held) in message.as_object().unwrap() {
		whole[key] = held.clone();
	}
	whole
}

/// `message` in a group the bot is in.
fn grouped(message: Json) -> Json {
	let mut whole = said(message);
	whole["chat"] = json!({
		"id": TelegramMock::GROUP, "type": "supergroup", "title": "Allotment",
	});
	whole
}

/// `update` as Telegram posts it, by <https://core.telegram.org/bots/api#setwebhook>.
fn delivery(secret: &str, update: Json) -> Request {
	Request::post("https://us.example.com/changes/hook/telegram")
		.with_header_raw("content-type", "application/json")
		.with_header_raw("x-telegram-bot-api-secret-token", secret)
		.with_body(numbered(10_000, update).to_string())
}

const SCENE: &str = r#"
<TelegramAccount bx:ref="garden" name="garden" secret="GARDEN_TELEGRAM"/>
<Router>
	<Telegram account=$entity:garden watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: TelegramMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.run(SCENE, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

/// What each of `updates` lands as.
async fn heard(
	scene: &MockScene,
	updates: impl IntoIterator<Item = Json>,
) -> Result<Vec<PostArrival>> {
	let hook = scene.hook().await?;
	let mut arrivals = Vec::new();
	for update in updates {
		let (parts, body) = delivery("", update).into_parts();
		let HookDelivery::Changes(changes) =
			hook.hook.read(parts, body.into_bytes().await?).await?
		else {
			bevybail!("a delivery says what was said");
		};
		for change in changes {
			arrivals.push(PostArrival::from_change(&change)?);
		}
	}
	arrivals.xok()
}

/// The one thing said by `message`.
async fn posted(scene: &MockScene, message: Json) -> Result<PostArrival> {
	let mut arrivals = heard(scene, [json!({ "message": message })]).await?;
	match arrivals.len() {
		1 => arrivals.remove(0).xok(),
		count => bevybail!("one message was one arrival, not {count}"),
	}
}

fn post(arrival: PostArrival) -> VendorPost {
	match arrival.event {
		PostEvent::Posted(post) | PostEvent::Edited(post) => post,
		PostEvent::Deleted { .. } => panic!("it was said"),
	}
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	run(TelegramMock::default(), async |scene| {
		VendorThreads::run(
			scene.handle::<VendorThreads>().await?,
			scene.mock.clone(),
			TelegramMock::ids(),
		)
		.await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	run(TelegramMock::default(), async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// What waited before the bot was first watched is told, and what one poll reads
/// is confirmed by the next alone.
#[beet::test]
async fn confirms_what_has_landed() {
	let mock = TelegramMock::default();
	let bot = mock.clone();
	run(mock, async move |scene| {
		let feed = scene.feed("posts").await?;
		let say = |id: i64| {
			bot.tell(json!({ "message": said(json!({
				"message_id": id, "text": "hello",
			}))}))
		};
		say(1);
		feed.pass().await?.landed.xpect_eq(1);
		bot.state().queue.len().xpect_eq(1);
		// one that will not read is shown, and holds up nothing
		bot.tell(json!({ "message": { "text": "from nowhere" } }));
		say(2);
		feed.wait().await?;
		bot.state().queue.len().xpect_eq(2);
		feed.pass().await?.landed.xpect_eq(3);
		feed.parked().await?.len().xpect_eq(1);
		feed.pass().await?.landed.xpect_eq(3);
		bot.state().queue.len().xpect_eq(0);
		OK
	})
	.await;
}

/// A bot is told at one address, and asks for nothing while it is.
#[beet::test]
async fn is_told_at_one_address() {
	let mock = TelegramMock::default();
	let bot = mock.clone();
	run(mock, async move |scene| {
		let (hook, feed) = (scene.hook().await?, scene.feed("posts").await?);
		let base = || Url::parse("https://us.example.com");
		// 1. told elsewhere already, which is left alone
		bot.state().hook = Some(json!({ "url": "https://them.example.com/" }));
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/");
		hook.unregister().await?;
		bot.state().hook.is_some().xpect_true();
		bot.state().hook = None;
		// 2. told here, twice being the same as once
		hook.register(base()?).await?;
		hook.register(base()?).await?;
		let held = bot.state().hook.clone().unwrap();
		held["url"]
			.as_str()
			.unwrap()
			.xpect_eq("https://us.example.com/changes/hook/telegram");
		held["max_connections"].xpect_eq(json!(1));
		let message =
			|| json!({ "message": said(json!({ "text": "/start" })) });
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: delivery(
					held["secret_token"].as_str().unwrap(),
					message(),
				),
				old: None,
			})
			.await?;
		// 3. a poll would be refused, and none is made
		let landed = feed.pass().await?.landed;
		landed.xpect_eq(1);
		// 4. told no more, and asked again
		hook.unregister().await?.xpect_true();
		bot.state().hook.xpect_none();
		bot.tell(message());
		// the same message by the other way is known
		feed.pass().await?.landed.xpect_eq(landed);
		bot.tell(json!({ "message": said(json!({
			"message_id": 1366, "text": "hello",
		}))}));
		feed.pass().await?.landed.xpect_eq(landed + 1);
		OK
	})
	.await;
}

/// The samples of <https://core.telegram.org/bots/webhooks>, and what else is
/// words.
#[beet::test]
async fn reads_each_kind() {
	run(TelegramMock::default(), async |scene| {
		// 1. in a chat with the bot
		let arrival = posted(&scene, said(json!({ "text": "/start" }))).await?;
		arrival.product.as_str().xpect_eq("telegram");
		arrival.account.as_str().xpect_eq("garden");
		arrival.addressed.xpect_true();
		arrival.thread.clone().xpect_eq(VendorThread {
			id: TelegramMock::thread(),
			name: Some("Test Firstname Test Lastname".into()),
			kind: VendorThreadKind::Direct,
		});
		let start = post(arrival);
		start.id.as_str().xpect_eq("1365");
		start.author.name().xpect_eq("Test Firstname Test Lastname");
		start.author.kind().xpect_eq(ThreadActorKind::User);
		start.sent.xpect_eq(Timestamp::from_secs(1_441_645_532));
		// 2. a reply
		let reply = said(json!({
			"text": "/start",
			"reply_to_message": {
				"date": 1441645000,
				"chat": {
					"last_name": "Reply Lastname", "type": "private",
					"id": 1111112, "first_name": "Reply Firstname",
					"username": "Testusername",
				},
				"message_id": 1334,
				"text": "Original",
			},
		}));
		post(posted(&scene, reply).await?)
			.reply_to
			.unwrap()
			.as_str()
			.xpect_eq("1334");
		// 3. an edit
		let edited = json!({ "edited_message": said(json!({
			"text": "Edited text", "edit_date": 1441646600,
		}))});
		let arrivals = heard(&scene, [edited]).await?;
		matches!(arrivals[0].event, PostEvent::Edited(_)).xpect_true();
		post(arrivals[0].clone())
			.text
			.as_str()
			.xpect_eq("Edited text");
		// 4. files
		for (held, name, media_type) in [
			(
				json!({ "audio": {
					"file_id": "AwADBAADbXXXXXXXXXXXGBdhD2l6_XX",
					"duration": 243, "mime_type": "audio/mpeg",
					"file_size": 3897500, "title": "Test music file",
				}}),
				Some("Test music file"),
				MediaType::Mp3,
			),
			(
				json!({ "voice": {
					"file_id": "AwADBAADbXXXXXXXXXXXGBdhD2l6_XX",
					"duration": 5, "mime_type": "audio/ogg",
					"file_size": 23000,
				}}),
				None,
				MediaType::Ogg,
			),
			(
				json!({ "document": {
					"file_id": "AwADBAADbXXXXXXXXXXXGBdhD2l6_XX",
					"file_name": "Testfile.pdf",
					"mime_type": "application/pdf", "file_size": 536392,
				}}),
				Some("Testfile.pdf"),
				MediaType::Pdf,
			),
		] {
			let held = post(posted(&scene, said(held)).await?);
			held.id.as_str().xpect_eq("1365-caption");
			held.files[0].name.as_deref().xpect_eq(name);
			held.files[0]
				.media_type
				.clone()
				.unwrap()
				.xpect_eq(media_type);
		}
		// 5. what is no text
		let place = json!({ "latitude": 37.44, "longitude": -122.16 });
		for (held, words) in [
			(json!({ "location": place }), "Location: 37.44, -122.16"),
			(
				json!({ "location": place, "venue": {
					"location": place, "title": "Allotment",
					"address": "1 Beet St",
				}}),
				"Location: Allotment, 1 Beet St (37.44, -122.16)",
			),
			(
				json!({ "contact": {
					"phone_number": "+16505551234", "first_name": "Test",
				}}),
				"Contact: Test, +16505551234",
			),
			(
				json!({ "poll": {
					"id": "1", "question": "Sow when?",
					"options": [
						{ "text": "now", "voter_count": 0 },
						{ "text": "in May", "voter_count": 0 },
					],
				}}),
				"Poll: Sow when? (now, in May)",
			),
			(
				json!({ "rich_message": { "blocks": [
					{ "type": "paragraph", "text": "beds" },
				]}}),
				"beds",
			),
		] {
			post(posted(&scene, said(held)).await?)
				.text
				.as_str()
				.xpect_eq(words);
		}
		// 6. nobody said these
		let bot = json!({
			"id": 222222, "is_bot": true, "first_name": "Another",
		});
		let own = json!({
			"id": TelegramMock::ID, "is_bot": true, "first_name": "Garden",
		});
		for quiet in [
			said(json!({ "sticker": { "file_id": "s", "emoji": "👍" } })),
			grouped(json!({ "new_chat_members": [bot] })),
			grouped(json!({ "text": "beep", "from": bot })),
			said(json!({ "text": "beep", "via_bot": own })),
		] {
			heard(&scene, [json!({ "message": quiet })])
				.await?
				.len()
				.xpect_eq(0);
		}
		heard(&scene, [json!({ "poll": { "id": "1" } })])
			.await?
			.len()
			.xpect_eq(0);
		OK
	})
	.await;
}

/// In a group the bot hears what is said to it, and a topic is a thread of its
/// own.
#[beet::test]
async fn tells_whom_it_is_said_to() {
	run(TelegramMock::default(), async |scene| {
		// 1. to nobody
		let arrival =
			posted(&scene, grouped(json!({ "text": "hello" }))).await?;
		arrival.addressed.xpect_false();
		arrival
			.thread
			.kind
			.clone()
			.xpect_eq(VendorThreadKind::Group);
		arrival
			.thread
			.name
			.clone()
			.unwrap()
			.as_str()
			.xpect_eq("Allotment");
		let group = arrival.thread.id.clone();
		// 2. by name, by a command and by a reply
		let arrival = posted(
			&scene,
			grouped(json!({
				"text": "@beetmania_bot sow?",
				"entities": [{ "type": "mention", "offset": 0, "length": 14 }],
			})),
		)
		.await?;
		arrival.addressed.xpect_true();
		post(arrival).text.as_str().xpect_eq("sow?");
		let command = grouped(json!({
			"text": "/sow",
			"entities": [{ "type": "bot_command", "offset": 0, "length": 4 }],
		}));
		posted(&scene, command).await?.addressed.xpect_true();
		let mut own = grouped(json!({ "message_id": 1300, "text": "Beets?" }));
		own["from"] = json!({
			"id": TelegramMock::ID, "is_bot": true, "first_name": "Garden",
		});
		let reply = grouped(json!({ "text": "yes", "reply_to_message": own }));
		posted(&scene, reply).await?.addressed.xpect_true();
		// 3. in a topic, which the notice that opened it names
		let mut opening = grouped(json!({ "message_id": 7 }));
		opening["forum_topic_created"] =
			json!({ "name": "Beds", "icon_color": 7322096 });
		let arrival = posted(
			&scene,
			grouped(json!({
				"text": "hello", "message_thread_id": 7,
				"is_topic_message": true, "reply_to_message": opening,
			})),
		)
		.await?;
		arrival
			.thread
			.name
			.clone()
			.unwrap()
			.as_str()
			.xpect_eq("Beds");
		arrival
			.thread
			.kind
			.clone()
			.xpect_eq(VendorThreadKind::Subthread {
				parent: group.clone(),
				beneath: None,
			});
		post(arrival).reply_to.xpect_none();
		// 4. in replies to each other, which are no topic
		let chained = grouped(json!({
			"text": "hello", "message_thread_id": 1300,
		}));
		posted(&scene, chained).await?.thread.id.xpect_eq(group);
		// 5. in a channel, said by the channel
		let channel = json!({
			"id": -10000000000_i64, "type": "channel", "title": "Test channel",
		});
		let arrivals = heard(&scene, [json!({ "channel_post": {
			"message_id": 5, "date": 1441645532, "chat": channel,
			"sender_chat": channel, "text": "news",
		}})])
		.await?;
		arrivals[0]
			.thread
			.kind
			.clone()
			.xpect_eq(VendorThreadKind::Channel);
		post(arrivals[0].clone())
			.author
			.name()
			.xpect_eq("Test channel");
		OK
	})
	.await;
}

/// The pictures of an album are one arrival, and each is read at its largest.
#[beet::test]
async fn an_album_is_one_arrival() {
	let mock = TelegramMock::default();
	let bot = mock.clone();
	run(mock, async move |scene| {
		let feed = scene.feed("posts").await?;
		for (index, caption) in ["", "two beds"].into_iter().enumerate() {
			let id = format!("AgADphoto{index}");
			bot.state()
				.files
				.insert(id.clone(), Bytes::from(vec![index as u8; 4]));
			let mut message = said(json!({
				"message_id": 1400 + index,
				"media_group_id": "13000000000000001",
				"photo": [
					{ "file_id": "small", "file_unique_id": "s", "width": 90,
						"height": 90, "file_size": 2 },
					{ "file_id": id, "file_unique_id": "l", "width": 1280,
						"height": 1280, "file_size": 4 },
				],
			}));
			if !caption.is_empty() {
				message["caption"] = caption.into();
			}
			bot.tell(json!({ "message": message }));
		}
		feed.pass().await?.landed.xpect_eq(1);
		// as the provider reads it
		let threads = scene.handle::<VendorThreads>().await?;
		let file = threads
			.read_file(VendorFile {
				reference: "AgADphoto1".into(),
				name: None,
				media_type: None,
				size: None,
			})
			.await?;
		file.media_type().xpect_eq(MediaType::Jpeg);
		file.bytes().as_ref().xpect_eq([1, 1, 1, 1].as_slice());
		OK
	})
	.await;
}

/// What is sent names whom it answers and where, and a caption is edited as
/// one.
#[beet::test]
async fn answers_and_revises() {
	let mock = TelegramMock::default();
	let bot = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let group = TelegramMock::GROUP.to_string();
		let topic = VendorThreadId::from_parts(&[&group, "7"])?;
		let png = || IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: b"a picture".to_vec(),
			file_stem: Some("beds".into()),
		};
		// 1. a picture Telegram will not show, in a topic, as a reply
		bot.state().refuses_photos = true;
		let sent = threads
			.send(
				topic.clone(),
				vec!["**Yes**".into(), png()],
				Some(VendorPostId::parse("1365")?),
				CallToken::mint(),
			)
			.await?;
		let (method, arguments) = bot.acts().remove(0);
		method.as_str().xpect_eq("sendDocument");
		arguments.xpect_eq(json!({
			"chat_id": TelegramMock::GROUP,
			"message_thread_id": 7,
			"caption": "Yes",
			"caption_entities": [{ "type": "bold", "offset": 0, "length": 3 }],
			"reply_parameters": {
				"message_id": 1365, "allow_sending_without_reply": true,
			},
		}));
		// 2. other words for it, twice being the same as once
		for _ in 0..2 {
			threads
				.edit(topic.clone(), sent[0].clone(), "No".into())
				.await?;
		}
		let acts = bot.acts();
		acts.len().xpect_eq(2);
		acts[1].0.as_str().xpect_eq("editMessageCaption");
		acts[1].1["message_id"].xpect_eq(json!(2000));
		// 3. typing is in the topic too
		threads.show_typing(topic.clone()).await?;
		bot.acts()[2].1.clone().xpect_eq(json!({
			"chat_id": TelegramMock::GROUP, "message_thread_id": 7,
			"action": "typing",
		}));
		// 4. a group that goes on under another id says which
		bot.state().moved_to = Some(-1_009_999);
		let refused = threads
			.send(topic, vec!["hello".into()], None, CallToken::mint())
			.await
			.unwrap_err();
		let Some(VendorThreadError::Moved { to }) =
			refused.downcast_ref::<VendorThreadError>()
		else {
			panic!("it moved: {refused}");
		};
		to.parts()[0].as_str().xpect_eq("-1009999");
		OK
	})
	.await;
}

/// Telegram nests no quotes, so one within another is sent as one.
#[beet::test]
async fn a_quote_in_a_quote_is_sent() {
	let mock = TelegramMock::default();
	let bot = mock.clone();
	run(mock, async move |scene| {
		scene
			.handle::<VendorThreads>()
			.await?
			.send(
				TelegramMock::thread(),
				vec![">> sow in May\n> they said".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		bot.acts()[0].1["entities"].xpect_eq(json!([
			{ "type": "blockquote", "offset": 0, "length": 20 },
		]));
		OK
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: whoever writes is answered,
/// once.
#[beet::test(timeout_ms = 10_000)]
async fn a_person_is_answered() {
	const CHATBOT: &str = r#"
<TelegramAccount bx:ref="garden" name="garden" secret="GARDEN_TELEGRAM"/>
<Router>
	<ChangeRoutes/>
	<Telegram account=$entity:garden watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = TelegramMock::default();
	let bot = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			let poll = || Request::get("changes/poll");
			scene.mock.happen(MockEvent::Arrives {
				resource: "posts".into(),
			});
			router.exchange(poll()).await.into_result().await?;
			let sent = || {
				bot.acts()
					.into_iter()
					.filter(|(method, _)| method == "sendMessage")
					.collect::<Vec<_>>()
			};
			for _ in 0..500 {
				if !sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = sent();
			sent.len().xpect_eq(1);
			sent[0].1["chat_id"].xpect_eq(json!(TelegramMock::TEST));
			sent[0].1["text"]
				.as_str()
				.unwrap()
				.xpect_contains("when do I sow?");
			OK
		})
		.await
		.unwrap();
}
