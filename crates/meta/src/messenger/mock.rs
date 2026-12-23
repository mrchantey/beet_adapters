//! [`MessengerMock`], a Page's [`InboxMock`] beside the app that hears of it,
//! and the suites run over them.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use super::product::*;
use crate::inbox::mock::*;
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
struct MessengerMock {
	inbox: InboxMock,
	app: Arc<Mutex<AppState>>,
}

/// The app's subscriptions, and what it hears of the Page.
#[derive(Default)]
struct AppState {
	subscriptions: Vec<Json>,
	installed: Vec<String>,
}

impl AppState {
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
	const APP_SECRET: &'static str = "mock-credential-app";

	fn new() -> Self {
		Self {
			inbox: InboxMock::new(
				&Messenger::INBOX,
				(Self::PAGE_ID, "Community Garden"),
			),
			app: default(),
		}
	}

	fn app(&self) -> MutexGuard<'_, AppState> { self.app.lock().unwrap() }

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let ["v27.0", path @ ..] = path.as_slice() else {
			return Err(MetaRefusal::INVALID);
		};
		if let [Self::APP_ID, "subscriptions"] = path {
			let token = format!("Bearer {}|{}", Self::APP_ID, Self::APP_SECRET);
			return match parts.headers.first_raw("authorization")
				== Some(token.as_str())
			{
				true => self.app().subscriptions(parts, body),
				false => Err(MetaRefusal::new(
					400,
					190,
					"Invalid OAuth 2.0 Access Token",
				)),
			};
		}
		MetaRefusal::check_token(parts)?;
		if let Some(reply) = self.inbox.reply(parts, path, body) {
			return reply;
		}
		match (*parts.method(), path) {
			(HttpMethod::Get, ["me"]) => json!({
				"id": Self::PAGE_ID, "name": "Community Garden",
			})
			.xok(),
			// https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps
			(HttpMethod::Get, ["me", "subscribed_apps"]) => {
				let installed = self.app().installed.clone();
				json!({ "data": match installed.is_empty() {
					true => vec![],
					false => vec![json!({
						"category": "Business",
						"name": "My Sample App",
						"id": Self::APP_ID,
						"subscribed_fields": installed,
					})],
				}})
				.xok()
			}
			(HttpMethod::Post, ["me", "subscribed_apps"]) => {
				self.app().installed = parts
					.get_param("subscribed_fields")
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
			if let Some(file) = this.inbox.file(&parts) {
				return file;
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
			self.inbox.writes(json!({ "message": "hello, world!" }));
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
	let ids = mock.inbox.ids();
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
		let quoted = page.inbox.writes(json!({ "message": "a_b *c*" }));
		page.inbox.writes(json!({
			"reply_to": { "mid": quoted, "is_self_reply": true },
			"shares": { "data": [
				{ "name": "A reel", "type": "reel",
					"url": "https://www.facebook.com/reel/1" },
				{ "name": "", "url": "https://example.com/sticker.png" },
			]},
		}));
		let held = threads.history(InboxMock::thread(), None).await?.items;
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
		page.inbox.end_window();
		let err = threads
			.send(
				InboxMock::thread(),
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
		threads.show_typing(InboxMock::thread()).await?;
		page.inbox.shown().xpect_eq(vec![(
			InboxMock::PETER.to_string(),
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
			page.inbox
				.writes(json!({ "message": format!("one of 20: {index}") }));
		}
		feed.pass().await?.landed.xpect_eq(20);
		// four more than the last 20, all of them within the overlap
		for index in 0..24 {
			page.inbox
				.writes(json!({ "message": format!("one of 24: {index}") }));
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
				"sender": { "id": InboxMock::PETER },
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
		page.app().subscriptions = vec![json!({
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
		page.app().subscriptions.len().xpect_eq(1);
		// 2. told here, with what the app heard of the Page before
		page.app().subscriptions.clear();
		page.app().installed = vec!["feed".into()];
		hook.register(base()?).await?;
		page.app()
			.installed
			.clone()
			.xpect_eq(vec!["feed".to_string(), "messages".to_string()]);
		page.app().subscriptions[0]["callback_url"]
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
		page.app().subscriptions.len().xpect_eq(0);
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
			page.inbox
				.writes(json!({ "message": "when are you open?" }));
			router.exchange(poll()).await.into_result().await?;
			for _ in 0..500 {
				if !page.inbox.sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// 3. nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = page.inbox.sent();
			sent.len().xpect_eq(1);
			sent[0].0.as_str().xpect_eq(InboxMock::PETER);
			sent[0].1["message"]
				.as_str()
				.unwrap()
				.xpect_contains("when are you open?");
			OK
		})
		.await
		.unwrap();
}
