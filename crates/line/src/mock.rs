//! [`LineMock`], one channel in memory, and the suites run over it.
//!
//! Each reply and each event is the example of its page, its ids cut short as
//! they are there. What no page says is marked `assumed`.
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
use std::sync::MutexGuard;

#[derive(Clone, Default)]
struct LineMock(Arc<Mutex<ChannelState>>);

#[derive(Default)]
struct ChannelState {
	/// Each request that sent something, the path it went to beside it.
	sent: Vec<(String, Json)>,
	/// What was answered to each retry key.
	keys: HashMap<String, Json>,
	/// Each reply token used.
	replied: Vec<String>,
	/// The read token of each message marked read.
	read: Vec<String>,
	/// Each chat typing was shown in.
	typing: Vec<String>,
	endpoint: Option<String>,
	/// The address still shown, a change taking up to a minute to take place.
	shown_endpoint: Option<Option<String>>,
	/// Whether "Use webhook" is on.
	is_used: bool,
	/// By message, each with its type and how often it is not ready yet.
	files: HashMap<String, (String, Bytes, usize)>,
	/// Whether nobody is named.
	is_nameless: bool,
	/// Whether a name is slow to come.
	is_slow: bool,
}

/// How LINE says no.
struct LineRefusal {
	status: u16,
	message: &'static str,
	details: Json,
}

impl LineRefusal {
	fn new(status: u16, message: &'static str) -> Self {
		Self {
			status,
			message,
			details: Json::Null,
		}
	}

	/// By <https://developers.line.biz/en/reference/messaging-api/#error-responses>.
	fn body(message: &str, property: &str) -> Self {
		Self {
			details: json!([{ "message": message, "property": property }]),
			..Self::new(400, "The request body has 1 error(s)")
		}
	}

	fn respond(self) -> Response {
		let mut body = json!({ "message": self.message });
		if !self.details.is_null() {
			body["details"] = self.details;
		}
		LineMock::answer_as(self.status, &body)
			.with_header("x-line-request-id", LineMock::REQUEST)
	}
}

impl LineMock {
	/// The channel secret of the example of
	/// <https://developers.line.biz/en/docs/messaging-api/verify-webhook-signature/>.
	const SECRET: &'static str = "8c570fa6dd201bb328f1c1eac23a96d8";
	const ACCOUNT: &'static str = "Ub9952f8";
	const TARO: &'static str = "U4af4980629";
	const GROUP: &'static str = "Ca56f94637c";
	const MEMBERS: [&'static str; 3] =
		[Self::TARO, "U0c229f96c4", "U95afb1d4df"];
	const REQUEST: &'static str = "8e36bade-26bc-4a81-bba3-2ec2b84c9a4b";
	/// The message of the text example, and what comes with it.
	const HEARD: &'static str = "444573844083572737";
	const QUOTE: &'static str = "q3Plxr4AgKd";
	const READ: &'static str = "30yhdy232";
	const REPLY: &'static str = "nHuyWiB7yP5Zw52FIkcQobQuGDXCTA";
	/// Ends the reply token of what was said in the group.
	const IN_GROUP: &'static str = "-group";
	const HOOK: &'static str = "https://us.example.com/changes/hook/line";

	fn state(&self) -> MutexGuard<'_, ChannelState> { self.0.lock().unwrap() }

	fn thread() -> VendorThreadId {
		VendorThreadId::from_parts(&[Self::TARO]).unwrap()
	}
	fn group() -> VendorThreadId {
		VendorThreadId::from_parts(&[Self::GROUP]).unwrap()
	}
	fn heard() -> VendorPostId { VendorPostId::parse(Self::HEARD).unwrap() }

	fn ids() -> VendorThreadMockIds {
		VendorThreadMockIds {
			thread: Self::thread(),
			posts: vec![Self::heard()],
			file: None,
			threads: Vec::new(),
			actors: vec![VendorActor::id(Line::ID, Self::TARO).unwrap()],
			person: VendorActor::id(Line::ID, Self::TARO).unwrap(),
		}
	}

	fn answer_as(status: u16, body: &Json) -> Response {
		Response::from_status_body(
			StatusCode::new(status),
			body.to_string(),
			MediaType::Json,
		)
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response, LineRefusal> {
		// 1. a server that is not LINE's, which must never be told the token
		if parts.url().to_string() == "https://example.com/original.jpg" {
			let is_told = parts.headers.first_raw("authorization").is_some();
			return match is_told {
				true => Err(LineRefusal::new(400, "Bad Request")),
				false => Response::ok()
					.with_header("content-type", "image/jpeg")
					.with_body(Bytes::from_static(b"original"))
					.xok(),
			};
		}
		// 2. what every call has
		let is_signed_in = parts
			.headers
			.first_raw("authorization")
			.is_some_and(|held| held.starts_with("Bearer mock-credential-"));
		if !is_signed_in {
			return Err(LineRefusal::new(
				401,
				"Authentication failed due to the following reason: invalid \
				 token. Confirm that the access token in the authorization \
				 header is valid.",
			));
		}
		let url = parts.url().to_string();
		let is_content = url.starts_with("https://api-data.line.me/");
		if !is_content && !url.starts_with("https://api.line.me/") {
			return Err(LineRefusal::new(404, "Not found"));
		}
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let ["v2", "bot", path @ ..] = path.as_slice() else {
			return Err(LineRefusal::new(404, "Not found"));
		};
		let read = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| LineRefusal::new(400, "Bad Request"))
		};
		// 3. what each answers
		let ok = |body: Json| Self::answer_as(200, &body);
		match (*parts.method(), path) {
			// https://developers.line.biz/en/reference/messaging-api/#get-content
			(HttpMethod::Get, ["message", id, "content"]) if is_content => {
				let mut state = self.state();
				let (kind, bytes, waits) = state
					.files
					.get_mut(*id)
					.ok_or(LineRefusal::new(404, "not found"))?;
				if *waits > 0 {
					*waits -= 1;
					return Response::from_status(StatusCode::new(202)).xok();
				}
				Response::ok()
					.with_header("content-type", kind)
					.with_body(bytes.clone())
					.xok()
			}
			// https://developers.line.biz/en/reference/messaging-api/#get-bot-info
			(HttpMethod::Get, ["info"]) => ok(json!({
				"userId": Self::ACCOUNT,
				"basicId": "@216ru",
				"displayName": "Example name",
				"pictureUrl": "https://profile.line-scdn.net/0hbGgpkVAb",
				"chatMode": "chat",
				"markAsReadMode": "manual",
			}))
			.xok(),
			// https://developers.line.biz/en/reference/messaging-api/#send-push-message
			(HttpMethod::Post, ["message", "push"]) => {
				let body = read()?;
				Self::check_messages(&body, &body["to"])?;
				let key = parts.headers.first_raw("x-line-retry-key");
				if let Some(key) = key {
					Uuid::parse_str(key)
						.map_err(|_| LineRefusal::new(400, "Bad Request"))?;
					if let Some(sent) = self.state().keys.get(key) {
						// https://developers.line.biz/en/docs/messaging-api/retrying-api-request/
						let mut again = sent.clone();
						again["message"] =
							"The retry key is already accepted".into();
						return Self::answer_as(409, &again)
							.with_header(
								"x-line-accepted-request-id",
								Self::REQUEST,
							)
							.xok();
					}
				}
				let sent = self.sent("push", body);
				if let Some(key) = key {
					self.state().keys.insert(key.into(), sent.clone());
				}
				ok(sent).xok()
			}
			// https://developers.line.biz/en/reference/messaging-api/#send-reply-message
			(HttpMethod::Post, ["message", "reply"]) => {
				let body = read()?;
				let token = body["replyToken"].as_str().unwrap_or_default();
				// a token answers the chat it came from
				let chat = match token.ends_with(Self::IN_GROUP) {
					true => Self::GROUP,
					false => Self::TARO,
				};
				Self::check_messages(&body, &chat.into())?;
				if parts.headers.first_raw("x-line-retry-key").is_some() {
					return Err(LineRefusal::new(400, "Bad Request"));
				}
				let mut state = self.state();
				if !token.starts_with(Self::REPLY)
					|| state.replied.iter().any(|used| used == token)
				{
					return Err(LineRefusal::new(400, "Invalid reply token"));
				}
				state.replied.push(token.into());
				drop(state);
				ok(self.sent("reply", body)).xok()
			}
			// https://developers.line.biz/en/reference/messaging-api/#mark-as-read
			(HttpMethod::Post, ["chat", "markAsRead"]) => {
				match read()?["markAsReadToken"].as_str() {
					Some(token) if token == Self::READ => {
						self.state().read.push(token.into());
						ok(json!({})).xok()
					}
					_ => Err(LineRefusal::new(
						400,
						"Invalid markAsReadToken. Tokens must be used by the \
						 bot that received them via Webhook.",
					)),
				}
			}
			// https://developers.line.biz/en/reference/messaging-api/#display-a-loading-indicator
			(HttpMethod::Post, ["chat", "loading", "start"]) => {
				let body = read()?;
				let chat = body["chatId"].as_str().unwrap_or_default();
				if !chat.starts_with('U') {
					return Err(LineRefusal::body(
						"Only user id is acceptable, please confirm if there \
						 are any group/room ids or illegal ids.",
						"chatId",
					));
				}
				let seconds = body["loadingSeconds"].as_u64().unwrap_or(20);
				if seconds % 5 != 0 || !(5..=60).contains(&seconds) {
					return Err(LineRefusal::body(
						"must be a multiple of five",
						"loadingSeconds",
					));
				}
				self.state().typing.push(chat.into());
				Self::answer_as(202, &json!({})).xok()
			}
			// https://developers.line.biz/en/reference/messaging-api/#get-quota
			(HttpMethod::Get, ["message", "quota"]) => {
				ok(json!({ "type": "limited", "value": 1000 })).xok()
			}
			// https://developers.line.biz/en/reference/messaging-api/#get-consumption
			(HttpMethod::Get, ["message", "quota", "consumption"]) => {
				ok(json!({ "totalUsage": 500 })).xok()
			}
			(_, ["channel", "webhook", "endpoint"]) => {
				self.endpoint(parts, body).map(ok)
			}
			// https://developers.line.biz/en/reference/messaging-api/#get-group-summary
			(HttpMethod::Get, ["group", Self::GROUP, "summary"]) => ok(json!({
				"groupId": Self::GROUP,
				"groupName": "Group name",
				"pictureUrl": "https://profile.line-scdn.net/abcdefghijklmn",
			}))
			.xok(),
			// https://developers.line.biz/en/reference/messaging-api/#get-group-member-user-ids
			(HttpMethod::Get, ["group", Self::GROUP, "members", "ids"]) => {
				match parts.get_param("start") {
					None => ok(json!({
						"memberIds": Self::MEMBERS[..2],
						"next": "jxEWCEEP",
					}))
					.xok(),
					Some("jxEWCEEP") => {
						ok(json!({ "memberIds": Self::MEMBERS[2..] })).xok()
					}
					Some(_) => {
						Err(LineRefusal::new(400, "Invalid start param"))
					}
				}
			}
			// https://developers.line.biz/en/reference/messaging-api/#get-profile
			// https://developers.line.biz/en/reference/messaging-api/#get-group-member-profile
			(HttpMethod::Get, ["profile", user])
			| (HttpMethod::Get, ["group", Self::GROUP, "member", user])
				if Self::MEMBERS.contains(user)
					&& !self.state().is_nameless =>
			{
				ok(json!({
					"displayName": "LINE taro",
					"userId": user,
					"pictureUrl": "https://profile.line-scdn.net/ch/v2/p/uf9da5ee2b",
				}))
				.xok()
			}
			_ => Err(LineRefusal::new(404, "Not found")),
		}
	}

	/// Where it is told, by
	/// <https://developers.line.biz/en/reference/messaging-api/#webhook-settings>.
	fn endpoint(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, LineRefusal> {
		let mut state = self.state();
		match *parts.method() {
			HttpMethod::Get => {
				match state.shown_endpoint.as_ref().unwrap_or(&state.endpoint) {
					Some(endpoint) => {
						json!({ "endpoint": endpoint, "active": state.is_used })
							.xok()
					}
					None => {
						Err(LineRefusal::new(404, "Webhook endpoint not found"))
					}
				}
			}
			HttpMethod::Put => {
				let body = serde_json::from_slice::<Json>(body)
					.map_err(|_| LineRefusal::new(400, "Bad Request"))?;
				match body["endpoint"].as_str() {
					Some(url)
						if url.starts_with("https://") && url.len() <= 500 =>
					{
						state.endpoint = Some(url.into());
						json!({}).xok()
					}
					_ => Err(LineRefusal::new(
						400,
						"Invalid webhook endpoint URL",
					)),
				}
			}
			_ => Err(LineRefusal::new(404, "Not found")),
		}
	}

	/// Refuse what the reference says a message may not be, sent to `chat`.
	fn check_messages(body: &Json, chat: &Json) -> Result<(), LineRefusal> {
		let chat = chat.as_str().unwrap_or_default();
		let is_there = Self::MEMBERS.contains(&chat) || chat == Self::GROUP;
		if !is_there {
			return Err(LineRefusal::new(400, "Failed to send messages"));
		}
		let messages = body["messages"].as_array().cloned().unwrap_or_default();
		if !(1..=5).contains(&messages.len()) {
			return Err(LineRefusal::body(
				"Size must be between 1 and 5",
				"messages",
			));
		}
		for (index, message) in messages.iter().enumerate() {
			let text = message["text"].as_str().unwrap_or_default();
			let property = format!("messages[{index}].text");
			if text.is_empty() {
				return Err(LineRefusal::body("May not be empty", &property));
			}
			if text.encode_utf16().count() > 5_000 {
				return Err(LineRefusal::body(
					"Length must be between 0 and 5000",
					&property,
				));
			}
			let is_known = match message["type"].as_str() {
				Some("text") => true,
				// https://developers.line.biz/en/reference/messaging-api/#text-message-v2
				// a mention names a member, and never a bot
				Some("textV2") => {
					let named = message["substitution"].as_object().unwrap();
					chat == Self::GROUP
						&& named.len() <= 20
						&& named.iter().all(|(key, part)| {
							text.contains(&format!("{{{key}}}"))
								&& part["mentionee"]["userId"]
									.as_str()
									.is_some_and(|user| {
										Self::MEMBERS.contains(&user)
									})
						})
				}
				_ => false,
			};
			if !is_known {
				return Err(LineRefusal::new(400, "Failed to send messages"));
			}
			// which words refuse one unknown is assumed
			if let Some(quote) = message["quoteToken"].as_str()
				&& !quote.starts_with(Self::QUOTE)
				&& !quote.starts_with("IStG5h1Tz7b")
			{
				return Err(LineRefusal::new(400, "Failed to send messages"));
			}
		}
		Ok(())
	}

	/// Send `body`, answering the example's ids, each its own.
	fn sent(&self, how: &str, body: Json) -> Json {
		let mut state = self.state();
		let messages = body["messages"].as_array().unwrap().len();
		state.sent.push((how.into(), body));
		let count = state.sent.len();
		json!({ "sentMessages": (0..messages)
			.map(|index| json!({
				"id": format!("4612309668420{count:04}{index}"),
				"quoteToken": format!("IStG5h1Tz7b{count}"),
			}))
			.collect::<Vec<_>>() })
	}

	/// The words of each message sent, and how.
	fn words(&self) -> Vec<(String, String)> {
		self.state()
			.sent
			.iter()
			.map(|(how, body)| {
				let text = body["messages"][0]["text"].as_str().unwrap();
				(how.clone(), text.into())
			})
			.collect()
	}
}

impl VendorMock for LineMock {
	fn install(&self, app: &mut App) { app.add_plugins(LinePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_name = parts.url().path().iter().any(|part| {
				matches!(part.as_str(), "profile" | "member" | "summary")
			});
			if is_name && this.state().is_slow {
				time_ext::sleep_millis(5_000).await;
			}
			this.reply(&parts, &body)
				.unwrap_or_else(LineRefusal::respond)
				.xok()
		})
	}

	/// By <https://developers.line.biz/en/reference/messaging-api/#error-responses>
	/// and each endpoint's own.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_push = request.parts().url().path().last().map(SmolStr::as_str)
			== Some("push");
		match refusal {
			MockRefusal::LapsedToken => LineRefusal::new(
				401,
				"Authentication failed due to the following reason: XXX",
			),
			MockRefusal::Forbidden => LineRefusal::new(
				403,
				"Access to this API is not available for your account",
			),
			// it says no time
			MockRefusal::Throttled { .. } => LineRefusal::new(
				429,
				"The API rate limit has been exceeded. Try again later.",
			),
			MockRefusal::QuotaSpent => {
				LineRefusal::new(429, "You have reached your monthly limit.")
			}
			MockRefusal::NotFound if is_push => {
				LineRefusal::new(400, "Failed to send messages")
			}
			MockRefusal::NotFound => LineRefusal::new(404, "Not found"),
			MockRefusal::CursorExpired => {
				LineRefusal::new(400, "Invalid start param")
			}
			// the words are assumed
			MockRefusal::Unavailable => {
				LineRefusal::new(500, "Internal Server Error")
			}
			// a token has no scope
			MockRefusal::RefusedScope => return None,
		}
		.respond()
		.xsome()
	}

	/// Nothing is asked for, so what happens is only ever delivered.
	fn happen(&self, _: MockEvent) {}
}

/// `events` as LINE posts them, signed by
/// <https://developers.line.biz/en/docs/messaging-api/verify-webhook-signature/>.
fn delivery(events: Vec<Json>) -> Request {
	let body = json!({ "destination": LineMock::ACCOUNT, "events": events })
		.to_string();
	let signature =
		HmacSha256::sign(LineMock::SECRET.as_bytes(), body.as_bytes());
	Request::post(LineMock::HOOK)
		.with_header_raw("x-line-signature", &BASE64_STANDARD.encode(signature))
		.with_body(body)
}

/// `own` with what every event has beside it, by
/// <https://developers.line.biz/en/reference/messaging-api/#common-properties>.
fn event(own: Json) -> Json {
	let mut whole = json!({
		"mode": "active",
		"timestamp": 1_462_629_479_859_i64,
		"source": { "type": "user", "userId": LineMock::TARO },
		"webhookEventId": "01FZ74A0TDDPYRVKNK77XKC3ZR",
		"deliveryContext": { "isRedelivery": false },
	});
	for (key, held) in own.as_object().unwrap() {
		whole[key] = held.clone();
	}
	// an unsend event has none to answer it with
	if whole["type"] != "unsend" {
		whole["replyToken"] = LineMock::REPLY.into();
	}
	whole
}

/// `message` said by LINE taro.
fn said(message: Json) -> Json {
	event(json!({ "type": "message", "message": message }))
}

fn text(words: &str) -> Json {
	json!({
		"id": LineMock::HEARD,
		"type": "text",
		"quoteToken": LineMock::QUOTE,
		"markAsReadToken": LineMock::READ,
		"text": words,
	})
}

fn question() -> Json { said(text("Hello, world")) }

/// `event` said in the group in place of the person's own chat.
fn grouped(mut event: Json) -> Json {
	event["source"] = json!({
		"type": "group",
		"groupId": LineMock::GROUP,
		"userId": LineMock::TARO,
	});
	if let Some(token) = event["replyToken"].as_str() {
		event["replyToken"] = format!("{token}{}", LineMock::IN_GROUP).into();
	}
	event
}

const SCENE: &str = r#"
<LineAccount bx:ref="garden" name="garden" channel_id="1234567890" secret="GARDEN_LINE"/>
<Router>
	<Line account=$entity:garden verbs=["line/quota"] watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: LineMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	run_scene(mock, SCENE, test).await;
}

/// [`run`], every answer that can be one sent as a reply.
async fn run_free(
	mock: LineMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	let scene = SCENE.replace("watch=", "free_replies=true watch=");
	run_scene(mock, &scene, test).await;
}

async fn run_scene(
	mock: LineMock,
	scene: &str,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.with_secret("GARDEN_LINE", LineMock::SECRET)
		.run(scene, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

/// What the hook reads of `delivery`.
async fn read(hook: &ProductHook, delivery: Request) -> Result<Vec<Change>> {
	let (parts, body) = delivery.into_parts();
	match hook.hook.read(parts, body.into_bytes().await?).await? {
		HookDelivery::Changes(changes) => changes.xok(),
		_ => bevybail!("a delivery says what was said"),
	}
}

/// What was said in the one event of a delivery.
async fn heard(hook: &ProductHook, event: Json) -> Result<PostArrival> {
	let changes = read(hook, delivery(vec![event])).await?;
	let [change] = changes.as_slice() else {
		bevybail!("one event was one change, not {}", changes.len());
	};
	PostArrival::from_change(change)
}

async fn posted(hook: &ProductHook, event: Json) -> Result<VendorPost> {
	match heard(hook, event).await?.event {
		PostEvent::Posted(post) => post.xok(),
		_ => bevybail!("it was posted"),
	}
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	run(LineMock::default(), async |scene| {
		heard(&scene.hook().await?, question()).await?;
		VendorThreads::run(
			scene.handle().await?,
			scene.mock.clone(),
			LineMock::ids(),
		)
		.await
	})
	.await;
}

/// A group's people are read a page at a time.
#[beet::test(timeout_ms = 30_000)]
async fn a_group_conforms() {
	run(LineMock::default(), async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		// typing is one person's alone
		threads
			.show_typing(LineMock::group())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("never a group");
		let checks = ContractChecks::new(&scene.mock);
		let actors = |page| threads.actors(LineMock::group(), page);
		let all = checks.listing("actors", actors).await?;
		all.iter()
			.map(|actor| VendorActor::vendor_id(Line::ID, actor.id()))
			.collect::<Result<Vec<_>>>()?
			.xpect_eq(LineMock::MEMBERS.map(SmolStr::new).to_vec());
		all[0].name().xpect_eq("LINE taro");
		OK
	})
	.await;
}

/// The channel is told at one address, which only its own console turns on and
/// off.
#[beet::test]
async fn is_told_at_one_address() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let base = || Url::parse("https://us.example.com");
		// 1. told elsewhere already
		channel.state().endpoint = Some("https://them.example.com/".into());
		channel.state().is_used = true;
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/");
		channel
			.state()
			.endpoint
			.clone()
			.unwrap()
			.xpect_eq("https://them.example.com/");
		// 2. told nowhere, so the address is given, and is none of use yet
		channel.state().is_used = false;
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Use webhook");
		channel
			.state()
			.endpoint
			.clone()
			.unwrap()
			.xpect_eq(LineMock::HOOK);
		// 3. a change not shown yet says nothing of "Use webhook"
		for shown in [None, Some("https://old.example.com/".to_string())] {
			channel.state().shown_endpoint = Some(shown);
			let early = hook.register(base()?).await.unwrap_err().to_string();
			early.as_str().xpect_contains("up to a minute");
			early.contains("Use webhook").xpect_false();
		}
		channel.state().shown_endpoint = None;
		// 4. told here, twice being the same as once
		channel.state().is_used = true;
		hook.register(base()?).await?;
		hook.register(base()?).await?;
		// 5. what it is sent
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: delivery(vec![question()]),
				old: None,
			})
			.await?;
		// 6. told no more once it is turned off
		hook.unregister()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("Use webhook");
		channel.state().is_used = false;
		hook.unregister().await?.xpect_true();
		OK
	})
	.await;
}

/// The example of
/// <https://developers.line.biz/en/docs/messaging-api/verify-webhook-signature/>,
/// which is also how LINE asks whether an address answers.
#[beet::test]
async fn takes_lines_own_signature() {
	run(LineMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let body = Bytes::from_static(
			br#"{"destination":"U8e742f61d673b39c7fff3cecb7536ef0","events":[]}"#,
		);
		let (parts, _) = Request::post(LineMock::HOOK)
			.with_header_raw(
				"x-line-signature",
				"GhRKmvmHys4Pi8DxkF4+EayaH0OqtJtaZxgTD9fMDLs=",
			)
			.into_parts();
		hook.deliver(&parts, &body, Timestamp::now())
			.await?
			.unwrap()
			.status()
			.is_success()
			.xpect_true();
		scene.feed("posts").await?.pass().await?.landed.xpect_eq(0);
		OK
	})
	.await;
}

/// A message is landed as it was said, once however often it is told, and one
/// that will not read leaves those beside it.
#[beet::test]
async fn lands_what_is_said() {
	run(LineMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let feed = scene.feed("posts").await?;
		// 1. whole
		let arrival = heard(&hook, question()).await?;
		arrival.product.as_str().xpect_eq("line");
		arrival.account.as_str().xpect_eq("garden");
		arrival.addressed.xpect_true();
		arrival.thread.kind.xpect_eq(VendorThreadKind::Direct);
		arrival.thread.id.xpect_eq(LineMock::thread());
		arrival.thread.name.unwrap().as_str().xpect_eq("LINE taro");
		let PostEvent::Posted(post) = arrival.event else {
			panic!("it was posted");
		};
		post.id.xpect_eq(LineMock::heard());
		post.text.as_str().xpect_eq("Hello, world");
		post.author.name().xpect_eq("LINE taro");
		post.author.kind().xpect_eq(ThreadActorKind::User);
		post.sent
			.xpect_eq(Timestamp::from_millis(1_462_629_479_859));
		// 2. told twice
		let mut again = question();
		for is_redelivery in [false, true] {
			again["deliveryContext"]["isRedelivery"] = is_redelivery.into();
			let (parts, body) = delivery(vec![again.clone()]).into_parts();
			hook.deliver(&parts, &body.into_bytes().await?, Timestamp::now())
				.await?
				.xpect_some();
		}
		feed.pass().await?.landed.xpect_eq(1);
		// 3. beside one that will not read, one nobody said and one yet to be
		// thought of
		let changes = read(
			&hook,
			delivery(vec![
				said(json!({ "type": "text", "id": "325709" })),
				event(json!({ "type": "follow",
					"follow": { "isUnblocked": false } })),
				json!({ "type": "somethingNew" }),
				question(),
			]),
		)
		.await?;
		changes.len().xpect_eq(2);
		matches!(changes[0].event, ChangeEvent::Unread { .. }).xpect_true();
		matches!(changes[1].event, ChangeEvent::Changed { .. }).xpect_true();
		// 4. while another module answers, nothing is to be
		let mut standby = question();
		standby["mode"] = "standby".into();
		standby.as_object_mut().unwrap().remove("replyToken");
		heard(&hook, standby).await?.addressed.xpect_false();
		OK
	})
	.await;
}

/// A name LINE will not give, or not soon, is no reason to miss what was said.
#[beet::test(timeout_ms = 10_000)]
async fn lands_what_nobody_is_named_for() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		// 1. slow, LINE itself waiting two seconds
		channel.state().is_slow = true;
		let asked = Timestamp::now();
		let post = posted(&hook, question()).await?;
		post.author.name().xpect_eq("");
		(Timestamp::now().millis() - asked.millis() < 1_800).xpect_true();
		// 2. not to be had
		channel.state().is_slow = false;
		channel.state().is_nameless = true;
		let arrival = heard(&hook, question()).await?;
		arrival.thread.name.xpect_none();
		// 3. a chat of their own that names nobody is no thread
		let mut anonymous = question();
		anonymous["source"]
			.as_object_mut()
			.unwrap()
			.remove("userId");
		let changes = read(&hook, delivery(vec![anonymous])).await?;
		matches!(changes[0].event, ChangeEvent::Unread { .. }).xpect_true();
		// 4. not even an id, for somebody on no phone
		let mut unnamed = grouped(question());
		unnamed["source"].as_object_mut().unwrap().remove("userId");
		posted(&hook, unnamed)
			.await?
			.author
			.id()
			.clone()
			.xpect_eq(VendorActor::id(Line::ID, LineMock::GROUP)?);
		OK
	})
	.await;
}

/// Each kind of message is words, or a file, by the examples of
/// <https://developers.line.biz/en/reference/messaging-api/#message-event>.
#[beet::test]
async fn reads_each_kind() {
	run(LineMock::default(), async |scene| {
		let hook = scene.hook().await?;
		for (message, words) in [
			(
				json!({
					"type": "location",
					"title": "my location",
					"address": "1-3 Kioicho, Chiyoda-ku, Tokyo, 102-8282, Japan",
					"latitude": 35.67966,
					"longitude": 139.73669,
				}),
				"Location: my location, 1-3 Kioicho, Chiyoda-ku, Tokyo, \
				 102-8282, Japan (35.67966, 139.73669)",
			),
			(
				json!({ "type": "location", "latitude": 1.5, "longitude": 2.5 }),
				"Location: (1.5, 2.5)",
			),
			(
				json!({
					"type": "sticker",
					"quoteToken": LineMock::QUOTE,
					"stickerId": "52002738",
					"packageId": "11537",
					"stickerResourceType": "ANIMATION",
					"keywords": ["cony", "sally"],
				}),
				"[sticker: cony, sally]",
			),
			(
				json!({ "type": "hologram", "beam": 1 }),
				"[a message of a kind this adapter does not read]",
			),
		] {
			let mut message = message;
			message["id"] = "325708".into();
			message["markAsReadToken"] = LineMock::READ.into();
			posted(&hook, said(message))
				.await?
				.text
				.as_str()
				.xpect_eq(words);
		}
		OK
	})
	.await;
}

/// A file is asked for by its message, and again until it is ready.
#[beet::test(timeout_ms = 20_000)]
async fn reads_a_file() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		channel.state().files.insert(
			"325708".into(),
			("image/jpeg".into(), Bytes::from_static(b"a picture"), 1),
		);
		// 1. one LINE keeps
		let post = posted(
			&hook,
			said(json!({
				"type": "image",
				"id": "325708",
				"quoteToken": LineMock::QUOTE,
				"markAsReadToken": LineMock::READ,
				"contentProvider": { "type": "line" },
				"imageSet": { "id": "E005D41A7288F41B", "index": 1, "total": 2 },
			})),
		)
		.await?;
		post.text.as_str().xpect_eq("");
		let picture = post.files[0].clone();
		let read = threads.read_file(picture.clone()).await?;
		read.bytes().as_ref().xpect_eq(b"a picture".as_slice());
		read.media_type().clone().xpect_eq(MediaType::Jpeg);
		// 2. one with a name of its own
		let post = posted(
			&hook,
			said(json!({
				"type": "file",
				"id": "325710",
				"markAsReadToken": LineMock::READ,
				"fileName": "file.txt",
				"fileSize": 2138,
			})),
		)
		.await?;
		post.files[0].clone().xpect_eq(VendorFile {
			reference: "325710".into(),
			name: Some("file.txt".into()),
			media_type: Some(MediaType::Text),
			size: Some(2138),
		});
		// 3. one that is gone
		channel.state().files.clear();
		threads.read_file(picture).await.xpect_err();
		// 4. one that was never LINE's, whose server is not told who asks
		let post = posted(
			&hook,
			said(json!({
				"type": "image",
				"id": "325711",
				"quoteToken": LineMock::QUOTE,
				"markAsReadToken": LineMock::READ,
				"contentProvider": {
					"type": "external",
					"originalContentUrl": "https://example.com/original.jpg",
					"previewImageUrl": "https://example.com/preview.jpg",
				},
			})),
		)
		.await?;
		let read = threads.read_file(post.files[0].clone()).await?;
		read.bytes().as_ref().xpect_eq(b"original".as_slice());
		OK
	})
	.await;
}

/// A group is a thread of its own, where only what mentions or quotes the
/// account is said to it.
#[beet::test]
async fn hears_a_group_say_its_name() {
	run(LineMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		// 1. among themselves
		let arrival = heard(&hook, grouped(question())).await?;
		arrival.addressed.xpect_false();
		arrival.thread.xpect_eq(VendorThread {
			id: LineMock::group(),
			name: Some("Group name".into()),
			kind: VendorThreadKind::Group,
		});
		// 2. by the example, the account mentioned beside everybody
		let mut message = text("@All @example Good Morning!! (love)");
		message["mention"] = json!({ "mentionees": [
			{ "index": 0, "length": 4, "type": "all" },
			{ "index": 5, "length": 8, "userId": LineMock::ACCOUNT,
				"type": "user", "isSelf": true },
		]});
		let arrival = heard(&hook, grouped(said(message))).await?;
		arrival.addressed.xpect_true();
		let PostEvent::Posted(post) = arrival.event else {
			panic!("it was posted");
		};
		post.text.as_str().xpect_eq(&format!(
			"@All [@example](actor:line:{}) Good Morning!! (love)",
			LineMock::ACCOUNT
		));
		// 3. quoting what the account said, and what somebody else did
		let sent = threads
			.send(
				LineMock::group(),
				vec!["we open at nine".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		for (quoted, is_own) in [(sent[0].as_str(), true), ("325708", false)] {
			let mut message = text("on Sunday too?");
			message["quotedMessageId"] = quoted.into();
			heard(&hook, grouped(said(message)))
				.await?
				.addressed
				.xpect_eq(is_own);
		}
		OK
	})
	.await;
}

/// An edit is of the message it changes, and one taken back is never quoted or
/// told of again.
#[beet::test]
async fn follows_a_change_of_mind() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		let answer = || {
			threads.send(
				LineMock::group(),
				vec!["yes".into()],
				Some(LineMock::heard()),
				CallToken::mint(),
			)
		};
		heard(&hook, grouped(question())).await?;
		// 1. other words, by another quote token and the same read one
		let edit = grouped(event(json!({
			"type": "messageEdited",
			"timestamp": 1_776_914_799_524_i64,
			"webhookEventId": "01KPVZ6XQ5",
			"message": {
				"type": "text",
				"id": LineMock::HEARD,
				"quoteToken": "q3Plxr4AgKdEdited",
				"text": "Edited message",
			},
		})));
		let PostEvent::Edited(post) = heard(&hook, edit).await?.event else {
			panic!("it was edited");
		};
		post.id.xpect_eq(LineMock::heard());
		post.text.as_str().xpect_eq("Edited message");
		answer().await?;
		channel.state().sent[0].1["messages"][0]["quoteToken"]
			.as_str()
			.unwrap()
			.xpect_eq("q3Plxr4AgKdEdited");
		threads
			.mark_read(LineMock::group(), LineMock::heard())
			.await?;
		channel
			.state()
			.read
			.clone()
			.xpect_eq(vec![LineMock::READ.to_string()]);
		// 2. taken back
		let unsend = grouped(event(json!({
			"type": "unsend",
			"webhookEventId": "01FZ74A0TD",
			"unsend": { "messageId": LineMock::HEARD },
		})));
		let PostEvent::Deleted { post, .. } = heard(&hook, unsend).await?.event
		else {
			panic!("it was deleted");
		};
		post.xpect_eq(LineMock::heard());
		// 3. told of again late, as LINE may
		read(&hook, delivery(vec![grouped(question())]))
			.await?
			.len()
			.xpect_eq(0);
		answer()
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("taken back");
		channel.state().sent.len().xpect_eq(1);
		OK
	})
	.await;
}

/// A message quotes and mentions as LINE has it, and what cannot be quoted is
/// sent without, or refused where nothing is known of it.
#[beet::test]
async fn says_whom_it_answers() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		let send = |words: &str, post: &str| {
			threads.send(
				LineMock::group(),
				vec![words.into()],
				VendorPostId::parse(post).unwrap().xsome(),
				CallToken::mint(),
			)
		};
		// 1. in words LINE has
		heard(&hook, grouped(question())).await?;
		send(
			&format!("**Yes**, [@LINE taro](actor:line:{})", LineMock::TARO),
			LineMock::HEARD,
		)
		.await?;
		channel.state().sent[0].1.clone().xpect_eq(json!({
			"to": LineMock::GROUP,
			"messages": [{
				"type": "textV2",
				"text": "Yes, {m0}",
				"substitution": { "m0": {
					"type": "mention",
					"mentionee": { "type": "user", "userId": LineMock::TARO },
				}},
				"quoteToken": LineMock::QUOTE,
			}],
		}));
		// 2. a kind LINE lets nobody quote
		let file = json!({ "type": "file", "id": "325710",
			"markAsReadToken": LineMock::READ,
			"fileName": "file.txt", "fileSize": 2138 });
		heard(&hook, grouped(said(file))).await?;
		send("thanks", "325710").await?;
		channel.state().sent[1].1["messages"][0]
			.get("quoteToken")
			.xpect_none();
		// 3. one never heard of
		send("thanks", "999")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("none is kept of `999`");
		channel.state().sent.len().xpect_eq(2);
		OK
	})
	.await;
}

/// No bot can be mentioned, nor anybody by a chat's id, so each is words.
#[beet::test]
async fn mentions_only_people() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		threads
			.send(
				LineMock::group(),
				vec![
					format!(
						"[@Example name](actor:line:{}) of [@Group](actor:line:{}), \
						 ask [@LINE taro](actor:line:{})",
						LineMock::ACCOUNT,
						LineMock::GROUP,
						LineMock::TARO
					)
					.into(),
				],
				None,
				CallToken::mint(),
			)
			.await?;
		channel.words()[0]
			.1
			.as_str()
			.xpect_eq("@Example name of @Group, ask {m0}");
		OK
	})
	.await;
}

/// A reply into a group mentions as a push does.
#[beet::test]
async fn replies_to_a_group_by_name() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run_free(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		heard(&hook, grouped(question())).await?;
		threads
			.send(
				LineMock::group(),
				vec![
					format!("[@LINE taro](actor:line:{})", LineMock::TARO)
						.into(),
				],
				None,
				CallToken::mint(),
			)
			.await?;
		channel.words()[0].0.as_str().xpect_eq("reply");
		OK
	})
	.await;
}

/// Not every message comes with a read token, which says nothing of whose it
/// is.
#[beet::test]
async fn says_why_nothing_is_marked_read() {
	run(LineMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		let mut message = text("Hello");
		message.as_object_mut().unwrap().remove("markAsReadToken");
		heard(&hook, said(message)).await?;
		threads
			.mark_read(LineMock::thread(), LineMock::heard())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("gave no read token");
		OK
	})
	.await;
}

/// A push whose answer is lost is asked for again, and arrives once.
#[beet::test]
async fn pushes_once() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		scene.mock.fail_next(MockFault::LoseReply);
		threads
			.send(
				LineMock::thread(),
				vec!["we open at nine".into()],
				None,
				CallToken::mint(),
			)
			.await?
			.len()
			.xpect_eq(1);
		scene.mock.calls().len().xpect_eq(3);
		channel.words().len().xpect_eq(1);
		OK
	})
	.await;
}

/// Whatever follows something said goes as LINE's reply, once for each, and as
/// a push where none is free.
#[beet::test]
async fn replies_while_it_is_free() {
	let mock = LineMock::default();
	let channel = mock.clone();
	run_free(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		threads.supports(VendorThreadAbility::Keyed).xpect_false();
		let send = |words: &str| {
			threads.send(
				LineMock::thread(),
				vec![words.into()],
				None,
				CallToken::mint(),
			)
		};
		// 1. the first alone
		heard(&hook, question()).await?;
		send("one").await?;
		send("two").await?;
		// 2. one LINE holds no longer
		heard(&hook, question()).await?;
		send("three").await?;
		channel
			.words()
			.iter()
			.map(|(how, words)| (how.as_str(), words.as_str()))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("reply", "one"),
				("push", "two"),
				("push", "three"),
			]);
		// the second had no token to try, and the third one LINE refused
		scene
			.mock
			.calls()
			.iter()
			.filter(|call| call.path.ends_with("message/reply"))
			.count()
			.xpect_eq(2);
		// 3. an answer that is lost is never sent again
		let mut fresh = question();
		fresh["replyToken"] = format!("{}2", LineMock::REPLY).into();
		heard(&hook, fresh).await?;
		scene.mock.fail_next(MockFault::LoseReply);
		send("four")
			.await
			.unwrap_err()
			.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		channel.words().len().xpect_eq(4);
		OK
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: whoever writes is answered,
/// once, for nothing.
#[beet::test(timeout_ms = 10_000)]
async fn a_person_is_answered() {
	const CHATBOT: &str = r#"
<LineAccount bx:ref="garden" name="garden" channel_id="1234567890" secret="GARDEN_LINE"/>
<Router>
	<ChangeRoutes/>
	<Line account=$entity:garden verbs=["line/quota"] watch=["posts"] free_replies=true {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = LineMock::default();
	let channel = mock.clone();
	run_scene(mock, CHATBOT, async move |scene| {
		let router = scene
			.scripted_thread(include_str!(
				"../examples/templates/VendorThread.bsx"
			))
			.await?;
		// told twice, as LINE does where an answer was slow
		for _ in 0..2 {
			router
				.exchange(delivery(vec![question()]))
				.await
				.into_result()
				.await?;
		}
		router
			.exchange(Request::get("changes/poll"))
			.await
			.into_result()
			.await?;
		for _ in 0..500 {
			if !channel.words().is_empty() {
				break;
			}
			time_ext::sleep_millis(10).await;
		}
		let words = channel.words();
		words.len().xpect_eq(1);
		words[0].0.as_str().xpect_eq("reply");
		words[0].1.as_str().xpect_contains("Hello, world");
		// what that left of the month
		router
			.exchange(Request::get("line/quota"))
			.await
			.into_result()
			.await?
			.text()
			.await?
			.xmap(|text| serde_json::from_str::<Json>(&text))?
			.xpect_eq(json!({ "limit": 1000, "used": 500 }));
		OK
	})
	.await;
}
