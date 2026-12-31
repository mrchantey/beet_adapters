//! [`WhatsAppMock`], one number in memory, and the suites run over it.
//!
//! Each reply and each message is the sample of its page. What no page says is
//! marked `assumed`.
use super::product::*;
use crate::mock::*;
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
struct WhatsAppMock {
	app: MetaAppMock,
	state: Arc<Mutex<NumberState>>,
}

#[derive(Default)]
struct NumberState {
	/// Each message made, as it was asked for.
	sent: Vec<Json>,
	/// Each message marked read, and whether typing was shown beside it.
	seen: Vec<(String, bool)>,
	/// By id, each with its type.
	files: HashMap<String, (String, Bytes)>,
	/// The accounts the app is told of.
	subscribed: Vec<String>,
	/// Where the number's webhooks go in place of the app's address.
	told_at: Option<String>,
	/// Where the account's go in place of it.
	account_told_at: Option<String>,
	/// Whether a day has gone since anybody wrote.
	is_closed: bool,
}

impl WhatsAppMock {
	const NUMBER: &'static str = "106540352242922";
	const ACCOUNT: &'static str = "102290129340398";
	const SHEENA: &'static str = "US.13491208655302741918";
	/// What each page's sample is sent as.
	const HEARD: &'static str =
		"wamid.HBgLMTY1MDM4Nzk0MzkVAgASGBQzQTRBNjU5OUFFRTAzODEwMTQ0RgA=";
	/// Where a file of an id is, by the
	/// [image sample](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/image).
	const FILES: &'static str =
		"https://lookaside.fbsbx.com/whatsapp_business/attachments/";

	fn state(&self) -> MutexGuard<'_, NumberState> {
		self.state.lock().unwrap()
	}

	fn thread() -> VendorThreadId {
		VendorThreadId::from_parts(&[Self::SHEENA]).unwrap()
	}

	fn ids() -> VendorThreadMockIds {
		VendorThreadMockIds {
			thread: Self::thread(),
			posts: vec![VendorPostId::parse(Self::HEARD).unwrap()],
			file: None,
			threads: Vec::new(),
			actors: Vec::new(),
			person: VendorActor::id(WhatsApp::ID, Self::SHEENA).unwrap(),
		}
	}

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
		if let Some(reply) = self.app.reply(parts, path, body) {
			return reply;
		}
		MetaRefusal::check_token(parts)?;
		match (*parts.method(), path) {
			(HttpMethod::Post, [Self::NUMBER, "messages"]) => self.act(
				&serde_json::from_slice(body)
					.map_err(|_| MetaRefusal::INVALID)?,
			),
			// https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#upload-media
			(HttpMethod::Post, [Self::NUMBER, "media"]) => {
				let form = MetaForm::read(parts, body)?;
				let file = form.media("file")?;
				let kind = form.text("type").ok_or(MetaRefusal::INVALID)?;
				if form.text("messaging_product").as_deref() != Some("whatsapp")
					|| kind != file.media_type().to_string()
				{
					return Err(MetaRefusal::INVALID);
				}
				let mut state = self.state();
				let id =
					format!("{}", 1_037_543_291_543_636 + state.files.len());
				state.files.insert(id.clone(), (kind, file.bytes().clone()));
				json!({ "id": id }).xok()
			}
			// https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/override#get-phone-number-alternate-callback
			(HttpMethod::Get, [Self::NUMBER])
				if parts.get_param("fields")
					== Some("webhook_configuration") =>
			{
				let app = self
					.app
					.subscriptions()
					.first()
					.map(|held| held["callback_url"].clone());
				let mut told = json!({ "application": app });
				let state = self.state();
				if let Some(url) = &state.told_at {
					told["phone_number"] = url.as_str().into();
				}
				if let Some(url) = &state.account_told_at {
					told["whatsapp_business_account"] = url.as_str().into();
				}
				json!({ "webhook_configuration": told, "id": Self::NUMBER })
					.xok()
			}
			// https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/phone-numbers
			(HttpMethod::Get, [Self::NUMBER]) => json!({
				"verified_name": "Community Garden",
				"id": Self::NUMBER,
			})
			.xok(),
			// with no body it also removes the account's override
			// https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/override#delete-messaging-account-alternate-callback
			(HttpMethod::Post, [Self::ACCOUNT, "subscribed_apps"]) => {
				let mut state = self.state();
				if body.is_empty() {
					state.account_told_at = None;
				}
				state.subscribed.push(Self::ACCOUNT.into());
				json!({ "success": true }).xok()
			}
			// https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#get-media-url
			(HttpMethod::Get, [file]) => {
				let state = self.state();
				let (kind, bytes) =
					state.files.get(*file).ok_or(MetaRefusal::NOT_FOUND)?;
				if parts.get_param("phone_number_id") != Some(Self::NUMBER) {
					return Err(MetaRefusal::NOT_FOUND);
				}
				json!({
					"messaging_product": "whatsapp",
					"url": format!("{}?mid={file}&hash=ARsSampl3", Self::FILES),
					"mime_type": kind,
					"sha256": "e1a2b3",
					"file_size": bytes.len().to_string(),
					"id": file,
				})
				.xok()
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}

	/// A call that marks a message read, or makes one.
	fn act(&self, body: &Json) -> Result<Json, MetaRefusal> {
		if body["messaging_product"] != "whatsapp" {
			return Err(MetaRefusal::INVALID);
		}
		let mut state = self.state();
		// https://developers.facebook.com/documentation/business-messaging/whatsapp/typing-indicators
		if body["status"] == "read" {
			let Some(id) = body["message_id"].as_str() else {
				return Err(MetaRefusal::new(
					400,
					131009,
					"Parameter value is not valid",
				));
			};
			let is_typing = body["typing_indicator"]["type"] == "text";
			state.seen.push((id.into(), is_typing));
			return json!({ "success": true }).xok();
		}
		// which it answers at once is assumed, a status saying so otherwise
		if state.is_closed {
			return Err(MetaRefusal::new(400, 131047, "Re-engagement message"));
		}
		let kind = body["type"].as_str().ok_or(MetaRefusal::INVALID)?;
		let is_whole = match kind {
			"text" => body["text"]["body"]
				.as_str()
				.is_some_and(|text| text.chars().count() <= 4_096),
			"image" | "video" | "audio" | "document" => body[kind]["id"]
				.as_str()
				.is_some_and(|id| state.files.contains_key(id)),
			_ => false,
		};
		// with no `+` a number gets the business's own country code before it
		// https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages#whatsapp-user-phone-number-formats
		// https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/text-messages#example-response
		let contact = match (&body["recipient"], &body["to"]) {
			(Json::String(user), Json::Null) => {
				json!({ "input": user, "user_id": user })
			}
			(Json::Null, Json::String(group))
				if body["recipient_type"] == "group" =>
			{
				json!({ "input": group })
			}
			(Json::Null, Json::String(phone)) => {
				let Some(digits) = phone.strip_prefix('+') else {
					return Err(MetaRefusal::INVALID);
				};
				json!({ "input": phone, "wa_id": digits })
			}
			_ => return Err(MetaRefusal::INVALID),
		};
		if !is_whole {
			return Err(MetaRefusal::INVALID);
		}
		state.sent.push(body.clone());
		json!({
			"messaging_product": "whatsapp",
			"contacts": [contact],
			"messages": [{ "id": format!(
				"wamid.HBgLMTY0NjcwNDM1OTUVAgARGBI1RjQyNUE3NEYxMzAzMzQ5{:02X}A=",
				state.sent.len(),
			)}],
		})
		.xok()
	}

	/// The bytes at an address, given to the token alone.
	fn file(&self, parts: &RequestParts) -> Option<Result<Response>> {
		if !parts.url().to_string().starts_with(Self::FILES) {
			return None;
		}
		if MetaRefusal::check_token(parts).is_err() {
			return Response::from_status(StatusCode::NOT_FOUND).xok().xsome();
		}
		let state = self.state();
		let (kind, bytes) = state.files.get(parts.get_param("mid")?)?;
		Response::ok()
			.with_header("content-type", kind)
			.with_body(bytes.clone())
			.xok()
			.xsome()
	}
}

impl VendorMock for WhatsAppMock {
	fn install(&self, app: &mut App) { app.add_plugins(MetaPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			if let Some(file) = this.file(&parts) {
				return file;
			}
			match this.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		MetaRefusal::answer(refusal, "whatsapp", 80007, Self::ACCOUNT)
	}

	/// Nothing is asked for, so what happens is only ever delivered.
	fn happen(&self, _: MockEvent) {}
}

/// `value` of one number, as Meta posts it.
fn delivery_of(number: &str, value: Json) -> Request {
	let mut whole = json!({
		"messaging_product": "whatsapp",
		"metadata": {
			"display_phone_number": "15550783881",
			"phone_number_id": number,
		},
	});
	for (key, held) in value.as_object().unwrap() {
		whole[key] = held.clone();
	}
	let body = json!({
		"object": "whatsapp_business_account",
		"entry": [{
			"id": WhatsAppMock::ACCOUNT,
			"changes": [{ "value": whole, "field": "messages" }],
		}],
	});
	MetaAppMock::delivery(WhatsApp::ID, body.to_string())
}

/// `message` from Sheena Nelson, with what every sample has beside its own.
fn said(message: Json) -> Json {
	let mut whole = json!({
		"from": "16505551234",
		"from_user_id": WhatsAppMock::SHEENA,
		"id": WhatsAppMock::HEARD,
		"timestamp": "1744344496",
	});
	for (key, held) in message.as_object().unwrap() {
		whole[key] = held.clone();
	}
	whole
}

fn delivery(messages: Vec<Json>) -> Request {
	delivery_of(
		WhatsAppMock::NUMBER,
		json!({
			"contacts": [{
				"profile": { "name": "Sheena Nelson" },
				"wa_id": "16505551234",
				"user_id": WhatsAppMock::SHEENA,
			}],
			"messages": messages,
		}),
	)
}

/// <https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview>
fn question() -> Json {
	said(json!({
		"type": "text",
		"text": { "body": "Does it come in another color?" },
	}))
}

const SCENE: &str = r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_SYSTEM"
	app_id="188559381496048" app_secret="GARDEN_APP"/>
<Router>
	<WhatsApp account=$entity:garden phone_number_id="106540352242922"
		business_account_id="102290129340398" watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

async fn run(
	mock: WhatsAppMock,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	MockTransport::new(mock)
		.with_secret("GARDEN_APP", MetaAppMock::SECRET)
		.run(SCENE, |scene| async move { test(scene).await })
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

/// What was said in the one message of `delivery`.
async fn heard(hook: &ProductHook, delivery: Request) -> Result<PostArrival> {
	let changes = read(hook, delivery).await?;
	let [change] = changes.as_slice() else {
		bevybail!("one message was one change, not {}", changes.len());
	};
	PostArrival::from_change(change)
}

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	run(WhatsAppMock::default(), async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		// typing is shown beside what was heard, so nothing heard is an error
		threads
			.show_typing(WhatsAppMock::thread())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("none has come");
		heard(&scene.hook().await?, delivery(vec![question()])).await?;
		VendorThreads::run(threads, scene.mock.clone(), WhatsAppMock::ids())
			.await
	})
	.await;
}

/// The app is told at one address, of each account it is subscribed to.
#[beet::test]
async fn is_told_at_one_address() {
	let mock = WhatsAppMock::default();
	let number = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let base = || Url::parse("https://us.example.com");
		// 1. told elsewhere already, by the number's own override
		number.state().told_at = Some("https://them.example.com/".into());
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/");
		number.app.subscriptions().len().xpect_eq(0);
		// the account's, which subscribing removes, beside the number's own
		number.state().told_at =
			Some("https://us.example.com/changes/hook/whatsapp".into());
		number.state().account_told_at =
			Some("https://them.example.com/".into());
		hook.register(base()?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("https://them.example.com/");
		number.state().account_told_at.is_some().xpect_true();
		number.state().told_at = None;
		number.state().account_told_at = None;
		// 2. told here, twice being the same as once
		hook.register(base()?).await?;
		hook.register(base()?).await?;
		number.app.subscriptions().len().xpect_eq(1);
		number.app.subscriptions()[0]["object"]
			.as_str()
			.unwrap()
			.xpect_eq("whatsapp_business_account");
		number.state().subscribed[0]
			.as_str()
			.xpect_eq(WhatsAppMock::ACCOUNT);
		// 3. what it is sent
		ChangeChecks::new(&scene.mock)
			.hook(&hook, MockDeliveries {
				good: delivery(vec![question()]),
				old: None,
			})
			.await?;
		MetaAppMock::check_handshake(&hook).await?;
		// 4. told no more
		hook.unregister().await?.xpect_true();
		number.app.subscriptions().len().xpect_eq(0);
		OK
	})
	.await;
}

/// A message is landed as it was said, once however often it is told, and one
/// that will not read leaves those beside it.
#[beet::test]
async fn lands_what_is_said() {
	run(WhatsAppMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let feed = scene.feed("posts").await?;
		// 1. whole
		let arrival = heard(&hook, delivery(vec![question()])).await?;
		arrival.product.as_str().xpect_eq("whatsapp");
		arrival.account.as_str().xpect_eq("garden");
		arrival.addressed.xpect_true();
		arrival.thread.xpect_eq(VendorThread {
			id: WhatsAppMock::thread(),
			name: Some("Sheena Nelson".into()),
			kind: VendorThreadKind::Direct,
		});
		let PostEvent::Posted(post) = arrival.event else {
			panic!("it was posted");
		};
		post.id.as_str().xpect_eq(WhatsAppMock::HEARD);
		post.text
			.as_str()
			.xpect_eq("Does it come in another color?");
		post.author.name().xpect_eq("Sheena Nelson");
		post.author.kind().xpect_eq(ThreadActorKind::User);
		post.sent.xpect_eq(Timestamp::from_secs(1_744_344_496));
		// 2. told twice
		for _ in 0..2 {
			let (parts, body) = delivery(vec![question()]).into_parts();
			hook.deliver(&parts, &body.into_bytes().await?, Timestamp::now())
				.await?
				.xpect_some();
		}
		feed.pass().await?.landed.xpect_eq(1);
		// 3. beside one that will not read
		let mut broken = said(json!({ "type": "text", "id": "wamid.broken" }));
		broken["text"] = json!({});
		let changes = read(&hook, delivery(vec![broken, question()])).await?;
		changes.len().xpect_eq(2);
		matches!(changes[0].event, ChangeEvent::Unread { .. }).xpect_true();
		matches!(changes[1].event, ChangeEvent::Changed { .. }).xpect_true();
		// 4. another number of the app, and what became of one sent
		let status = json!({ "statuses": [{
			"id": WhatsAppMock::HEARD,
			"status": "failed",
			"timestamp": "1750107535",
			"recipient_id": "16505551234",
			"errors": [{
				"code": 131047,
				"title": "Re-engagement message",
				"message": "Re-engagement message",
				"error_data": { "details": "Message failed to send because \
					more than 24 hours have passed since the customer last \
					replied to this number." },
				"href": "/docs/whatsapp/cloud-api/support/error-codes/",
			}],
		}]});
		for quiet in [
			delivery_of("1", json!({ "messages": [question()] })),
			delivery_of(WhatsAppMock::NUMBER, status),
		] {
			read(&hook, quiet).await?.len().xpect_eq(0);
		}
		OK
	})
	.await;
}

/// Each kind of message is words, or a file, or nothing said.
#[beet::test]
async fn reads_each_kind() {
	run(WhatsAppMock::default(), async |scene| {
		let hook = scene.hook().await?;
		let words = async |message: Json| -> Result<String> {
			match heard(&hook, delivery(vec![said(message)])).await?.event {
				PostEvent::Posted(post) => post.text.xok(),
				_ => bevybail!("it was posted"),
			}
		};
		for (message, text) in [
			(
				json!({ "type": "text", "text": { "body": "*now* ~then~" } }),
				"**now** ~~then~~",
			),
			(
				json!({ "type": "location", "location": {
					"address": "101 Forest Ave, Palo Alto, CA 94301",
					"latitude": 37.44221496582,
					"longitude": -122.16165924072,
					"name": "Philz Coffee",
					"url": "https://philzcoffee.com/",
				}}),
				"Location: Philz Coffee, 101 Forest Ave, Palo Alto, CA 94301 \
				 (37.44221496582, -122.16165924072)",
			),
			(
				json!({ "type": "contacts", "contacts": [{
					"name": {
						"first_name": "Barbara", "last_name": "Johnson",
						"formatted_name": "Barbara J. Johnson",
					},
					"org": { "company": "Social Tsunami" },
					"phones": [{
						"phone": "+1 (415) 555-0829",
						"wa_id": "14125550829", "type": "MOBILE",
					}],
				}]}),
				"Contact: Barbara J. Johnson, +1 (415) 555-0829",
			),
			(
				json!({ "type": "interactive", "interactive": {
					"type": "list_reply",
					"list_reply": {
						"id": "priority_express",
						"title": "Priority Mail Express",
						"description": "Next Day to 2 Days",
					},
				}}),
				"Priority Mail Express",
			),
			(
				json!({ "type": "button", "button": {
					"payload": "Unsubscribe", "text": "Unsubscribe",
				}}),
				"Unsubscribe",
			),
			(
				json!({ "type": "order", "order": {
					"catalog_id": "194836987003835",
					"text": "Love these!",
					"product_items": [
						{ "product_retailer_id": "di9ozbzfi4", "quantity": 2,
							"item_price": 30, "currency": "USD" },
						{ "product_retailer_id": "nqryix03ez", "quantity": 1,
							"item_price": 25, "currency": "USD" },
					],
				}}),
				"Love these!\n\nOrder: 2 of di9ozbzfi4 at 30 USD, 1 of \
				 nqryix03ez at 25 USD",
			),
			(
				json!({
					"type": "unsupported",
					"errors": [{
						"code": 131051,
						"title": "Message type unknown",
						"message": "Message type unknown",
						"error_data": { "details":
							"Message type is currently not supported." },
					}],
					"unsupported": { "type": "edit" },
				}),
				"[a message WhatsApp did not pass on: Message type is \
				 currently not supported. (131051)]",
			),
		] {
			words(message).await?.as_str().xpect_eq(text);
		}
		// nobody said these
		for quiet in [
			json!({ "type": "reaction", "reaction": {
				"message_id": WhatsAppMock::HEARD, "emoji": "👍",
			}}),
			json!({ "type": "system", "system": {
				"body": "User Sheena Nelson changed from 16505551234 to \
					12195555358",
				"wa_id": "12195555358", "type": "user_changed_number",
			}}),
		] {
			read(&hook, delivery(vec![said(quiet)]))
				.await?
				.len()
				.xpect_eq(0);
		}
		// the notice of a new id names nobody who sent it
		// https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/system
		let renamed = json!({
			"id": WhatsAppMock::HEARD,
			"timestamp": "1750269342",
			"type": "system",
			"system": {
				"body": "User changed from US.10230984751029384756 to \
					US.13491208655302741918",
				"type": "user_changed_user_id",
				"user_id": WhatsAppMock::SHEENA,
				"previous_user_id": "US.10230984751029384756",
			},
		});
		read(&hook, delivery(vec![renamed]))
			.await?
			.len()
			.xpect_eq(0);
		OK
	})
	.await;
}

/// A picture is asked for by its id, and its address with the token.
#[beet::test]
async fn reads_a_file() {
	let mock = WhatsAppMock::default();
	let number = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		number.state().files.insert(
			"1003383421387256".into(),
			("image/jpeg".into(), Bytes::from_static(b"a picture")),
		);
		let arrival = heard(
			&hook,
			delivery(vec![said(json!({
				"type": "image",
				"context": {
					"from": "15550783881", "id": "wamid.asked",
				},
				"image": {
					"caption": "Taro and jade, *both*",
					"mime_type": "image/jpeg",
					"sha256": "SfInY0gGKTsJlUWbwxC1k+FAD0FZHvzwfpvO0zX0GUI=",
					"id": "1003383421387256",
					"url": "https://lookaside.fbsbx.com/whatsapp_business/attachments/?mid=133",
				},
			}))]),
		)
		.await?;
		let PostEvent::Posted(post) = arrival.event else {
			panic!("it was posted");
		};
		post.text.as_str().xpect_eq("Taro and jade, **both**");
		post.reply_to.unwrap().as_str().xpect_eq("wamid.asked");
		let file = post.files[0].clone();
		file.media_type.clone().unwrap().xpect_eq(MediaType::Jpeg);
		let read = threads.read_file(file.clone()).await?;
		read.bytes().as_ref().xpect_eq(b"a picture".as_slice());
		// one that is gone
		number.state().files.clear();
		threads.read_file(file).await.xpect_err();
		OK
	})
	.await;
}

/// A group is a thread of its own, where only a reply to the number addresses
/// it, and an edit or a deletion is of the message it names.
#[beet::test]
async fn tells_a_group_and_a_change_of_mind_apart() {
	const GROUP: &str =
		"Y2FwaV9ncm91cDoxNzA1NTU1MDEzOToxMjAzNjM0MDQ2OTQyMzM4MjAZD";
	let mock = WhatsAppMock::default();
	let number = mock.clone();
	run(mock, async move |scene| {
		let hook = scene.hook().await?;
		let threads = scene.handle::<VendorThreads>().await?;
		// 1. a group
		let mut grouped = question();
		grouped["group_id"] = GROUP.into();
		let arrival = heard(&hook, delivery(vec![grouped.clone()])).await?;
		arrival.addressed.xpect_false();
		arrival.thread.kind.xpect_eq(VendorThreadKind::Group);
		grouped["context"] = json!({ "from": "15550783881", "id": "wamid.a" });
		let arrival = heard(&hook, delivery(vec![grouped])).await?;
		arrival.addressed.xpect_true();
		threads
			.send(
				arrival.thread.id,
				vec!["it does".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		let sent = number.state().sent[0].clone();
		sent["recipient_type"].as_str().unwrap().xpect_eq("group");
		sent["to"].as_str().unwrap().xpect_eq(GROUP);
		// 2. other words
		let edit = said(json!({
			"id": "wamid.edit",
			"type": "edit",
			"edit": {
				"original_message_id": "wamid.first",
				"message": {
					"type": "text", "text": { "body": "In blue?" },
				},
			},
		}));
		let PostEvent::Edited(post) =
			heard(&hook, delivery(vec![edit])).await?.event
		else {
			panic!("it was edited");
		};
		post.id.as_str().xpect_eq("wamid.first");
		post.text.as_str().xpect_eq("In blue?");
		// 3. taken back
		let revoke = said(json!({
			"id": "wamid.revoke",
			"type": "revoke",
			"revoke": { "original_message_id": "wamid.first" },
		}));
		let PostEvent::Deleted { post, .. } =
			heard(&hook, delivery(vec![revoke])).await?.event
		else {
			panic!("it was deleted");
		};
		post.as_str().xpect_eq("wamid.first");
		OK
	})
	.await;
}

/// What is sent names who it answers, and nobody is answered a day after they
/// last wrote.
#[beet::test]
async fn answers_and_says_when_it_may_not() {
	let mock = WhatsAppMock::default();
	let number = mock.clone();
	run(mock, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let send = |posts, reply_to| {
			threads.send(
				WhatsAppMock::thread(),
				posts,
				reply_to,
				CallToken::mint(),
			)
		};
		// 1. a reply, the file after its words having none of its own
		let png = || IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: b"a picture".to_vec(),
			file_stem: Some("beds".into()),
		};
		send(
			vec!["**Yes**".into(), png(), png()],
			VendorPostId::parse(WhatsAppMock::HEARD)?.xsome(),
		)
		.await?
		.len()
		.xpect_eq(2);
		let [first, second] = number.state().sent.clone().try_into().unwrap();
		first.xpect_eq(json!({
			"messaging_product": "whatsapp",
			"recipient_type": "individual",
			"recipient": WhatsAppMock::SHEENA,
			"context": { "message_id": WhatsAppMock::HEARD },
			"type": "image",
			"image": { "id": "1037543291543636", "caption": "*Yes*" },
		}));
		second["context"].is_null().xpect_true();
		// a phone number goes with its `+`
		threads
			.send(
				VendorThreadId::from_parts(&["16505551234"])?,
				vec!["hello".into()],
				None,
				CallToken::mint(),
			)
			.await?;
		number.state().sent[2]["to"]
			.as_str()
			.unwrap()
			.xpect_eq("+16505551234");
		// 2. typing marks what it answers read
		heard(&scene.hook().await?, delivery(vec![question()])).await?;
		threads.show_typing(WhatsAppMock::thread()).await?;
		number
			.state()
			.seen
			.clone()
			.xpect_eq(vec![(WhatsAppMock::HEARD.to_string(), true)]);
		// 3. too late
		number.state().is_closed = true;
		matches!(
			send(vec!["hello".into()], None)
				.await
				.unwrap_err()
				.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::ReplyPeriodOver)
		)
		.xpect_true();
		OK
	})
	.await;
}

/// `examples/whatsapp_chatbot.bsx` with a scripted model: whoever writes is
/// answered, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_person_is_answered() {
	const CHATBOT: &str = r#"
<MetaAccount bx:ref="garden" name="garden" secret="GARDEN_SYSTEM"
	app_id="188559381496048" app_secret="GARDEN_APP"/>
<Router>
	<ChangeRoutes/>
	<WhatsApp account=$entity:garden phone_number_id="106540352242922"
		business_account_id="102290129340398" watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = WhatsAppMock::default();
	let number = mock.clone();
	MockTransport::new(mock)
		.with_secret("GARDEN_APP", MetaAppMock::SECRET)
		.run(CHATBOT, |scene| async move {
			let router = scene
				.scripted_thread(include_str!(
					"../../examples/templates/VendorThread.bsx"
				))
				.await?;
			// told twice, as Meta does where an answer was slow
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
				if !number.state().sent.is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			let sent = number.state().sent.clone();
			sent.len().xpect_eq(1);
			sent[0]["recipient"]
				.as_str()
				.unwrap()
				.xpect_eq(WhatsAppMock::SHEENA);
			sent[0]["text"]["body"]
				.as_str()
				.unwrap()
				.xpect_contains("Does it come in another color?");
			OK
		})
		.await
		.unwrap();
}
