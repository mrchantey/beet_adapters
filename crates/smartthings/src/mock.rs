//! [`SmartThingsMock`], answering as
//! [SmartThings' documentation](https://developer.smartthings.com/docs/service-integrations/api-overview)
//! and its own
//! [`@smartthings/core-sdk` 9.0.1](https://www.npmjs.com/package/@smartthings/core-sdk/v/9.0.1)
//! have it, the page or the file named above each reply.
use crate::events::*;
use crate::feed::*;
use crate::prelude::*;
use beet::exports::futures_lite::stream;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// Two homes of one owner, the first with things in it.
#[derive(Clone)]
pub(crate) struct SmartThingsMock(Arc<Mutex<SmartState>>);

struct SmartState {
	devices: Vec<Json>,
	/// Each command sent, with its thing.
	told: Vec<(String, Json)>,
	/// The scenes run, by id.
	ran: Vec<String>,
	/// What becomes of the commands of a request, in order.
	fate: Vec<&'static str>,
	/// The latest time anything was told, in milliseconds.
	latest: i64,
	/// The subscriptions that stand.
	subscriptions: Vec<Json>,
	/// Where a stream is said to be.
	stream: String,
}

type Answered = Result<Json, (u16, &'static str)>;

impl SmartThingsMock {
	pub const HOME: &'static str = "95efee9b-6073-4871-b5ba-de6642187293";
	pub const CABIN: &'static str = "0f3c1a52-7a43-4f0e-9d3a-6b1f2f4c9a01";
	pub const LAMP: &'static str = "e16098f0-08bd-4ecb-aecb-9f30902bb618";
	pub const DOOR: &'static str = "b9af18af-55c8-4441-83e2-bfe6021235c4";
	pub const LOCK: &'static str = "80e26532-1c1f-4d27-a7a5-3c0c6a1de001";
	pub const HEATER: &'static str = "af8a2a04-6a7b-4a11-8a9b-3c0c6a1de002";
	pub const INSTALLED: &'static str = "11b9ea69-1399-43c4-bd4b-3166449ff8fb";
	const KITCHEN: &'static str = "3f1f0f0e-2b0a-4e53-9f07-3c0c6a1de003";
	const EVENING: &'static str = "7c9b6b5e-9d30-4f26-8c53-3c0c6a1de004";
	const NIGHT: &'static str = "7c9b6b5e-9d30-4f26-8c53-3c0c6a1de005";
	const NIGHT_TOO: &'static str = "7c9b6b5e-9d30-4f26-8c53-3c0c6a1de006";
	const SUBSCRIPTION: &'static str = "33c78a39-9145-4cd9-9b9e-4ae538111e94";
	/// `2026-04-28T18:48:24.934Z`.
	pub const THEN: i64 = 1_777_402_104_934;

	pub fn new() -> Self {
		let told = |value: Json| json!({"value": value, "timestamp": Self::iso(Self::THEN)});
		let device = |id: &str,
		              label: &str,
		              home: &str,
		              kind: &str,
		              state: &str,
		              capabilities: Json| {
			json!({
				"deviceId": id, "name": "acme-device", "label": label,
				"locationId": home, "type": "VIPER",
				"components": [{
					"id": "main", "label": "main",
					"capabilities": capabilities,
					"categories": [
						{"name": kind, "categoryType": "manufacturer"},
					],
				}],
				"healthState": {
					"state": state,
					"lastUpdatedDate": Self::iso(Self::THEN),
				},
			})
		};
		let mut lamp = device(
			Self::LAMP,
			"Kitchen lamp",
			Self::HOME,
			"Light",
			"ONLINE",
			json!([
				{"id": "switch", "version": 1,
					"status": {"switch": told(json!("on"))}},
				{"id": "switchLevel", "version": 1, "status": {
					"level": {"value": 50, "unit": "%",
						"timestamp": Self::iso(Self::THEN)},
					"levelRange": {"value": null},
				}},
				{"id": "acme.mood", "version": 1,
					"status": {"mood": told(json!("calm"))}},
			]),
		);
		lamp["roomId"] = Self::KITCHEN.into();
		lamp["components"].as_array_mut().unwrap().push(json!({
			"id": "nightlight",
			"capabilities": [{"id": "switch", "version": 1,
				"status": {"switch": told(json!("off"))}}],
		}));
		let door = device(
			Self::DOOR,
			"Back door",
			Self::HOME,
			"ContactSensor",
			// Check Your Device's Health
			"UNHEALTHY",
			json!([
				{"id": "contactSensor", "version": 1,
					"status": {"contact": told(json!("closed"))}},
				{"id": "button", "version": 1,
					"status": {"button": told(json!("pushed"))}},
				{"id": "battery", "version": 1, "status": {"battery": {
					"value": 80, "unit": "%",
					"timestamp": Self::iso(Self::THEN),
				}}},
				{"id": "webrtc", "version": 1,
					"status": {"turnInfo": told(json!("turn-password"))}},
			]),
		);
		let lock = device(
			Self::LOCK,
			"Front door",
			Self::HOME,
			"SmartLock",
			"OFFLINE",
			json!([
				{"id": "lock", "version": 1,
					"status": {"lock": told(json!("locked"))}},
				{"id": "lockCodes", "version": 1,
					"status": {"lockCodes": told(json!("{\"1\":\"Sam\"}"))}},
			]),
		);
		let heater = device(
			Self::HEATER,
			"Cabin heater",
			Self::CABIN,
			"Thermostat",
			"ONLINE",
			json!([{"id": "switch", "version": 1,
				"status": {"switch": told(json!("off"))}}]),
		);
		Self(Arc::new(Mutex::new(SmartState {
			devices: vec![lamp, door, lock, heater],
			told: default(),
			ran: default(),
			fate: default(),
			latest: Self::THEN,
			subscriptions: default(),
			stream: format!(
				"https://api.smartthings.com/filters/{}/activate?integration=true",
				Self::SUBSCRIPTION
			),
		})))
	}

	fn iso(millis: i64) -> String {
		Timestamp::from_millis(millis).format_iso8601()
	}

	fn state(&self) -> MutexGuard<'_, SmartState> { self.0.lock().unwrap() }

	/// The back door says that it is `value` now.
	fn door_tells(&self, capability: &str, attribute: &str, value: Json) {
		let mut state = self.state();
		state.latest = Timestamp::now().millis().max(state.latest + 1);
		let time = Self::iso(state.latest);
		let door = state
			.devices
			.iter_mut()
			.find(|device| device["deviceId"] == Self::DOOR)
			.unwrap();
		let held = door["components"][0]["capabilities"]
			.as_array_mut()
			.unwrap()
			.iter_mut()
			.find(|held| held["id"] == capability)
			.unwrap();
		held["status"][attribute]["value"] = value;
		held["status"][attribute]["timestamp"] = time.into();
	}

	/// The door opens, or closes where it is open.
	fn use_door(&self) {
		let is_open = {
			let state = self.state();
			state.devices[1]["components"][0]["capabilities"][0]["status"]["contact"]
				["value"] == "open"
		};
		let now = match is_open {
			true => "closed",
			false => "open",
		};
		self.door_tells("contactSensor", "contact", now.into());
	}

	/// `device` as it is asked for: its state and its health are told where
	/// they are wanted alone, by
	/// [Query and List Devices](https://developer.smartthings.com/docs/service-integrations/query-and-list-devices).
	fn told_as(device: &Json, parts: &RequestParts) -> Json {
		let wants = |name: &str| parts.get_param(name) == Some("true");
		let mut device = device.clone();
		if !wants("includeHealth") {
			device.as_object_mut().unwrap().remove("healthState");
		}
		if !wants("includeStatus") {
			for component in device["components"].as_array_mut().unwrap() {
				for held in component["capabilities"].as_array_mut().unwrap() {
					held.as_object_mut().unwrap().remove("status");
				}
			}
		}
		device
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		const NONE: (u16, &str) = (403, "Not authorized for this resource.");
		const MISSING: (u16, &str) = (404, "Not found.");
		let path = parts.path_string();
		let path = path
			.trim_start_matches('/')
			.trim_start_matches("v1/")
			.split('/')
			.collect::<Vec<_>>();
		let sent = || serde_json::from_slice::<Json>(body).unwrap();
		let is_home = |id: Option<&str>| {
			id.is_some_and(|id| [Self::HOME, Self::CABIN].contains(&id))
		};
		let mut state = self.state();
		let find = |state: &SmartState, id: &str| {
			state
				.devices
				.iter()
				.find(|device| device["deviceId"] == id)
				.cloned()
		};
		match (parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["devices"]) => {
				let ids = parts.get_params("deviceId");
				let can = parts.get_param("capability");
				let home = parts.get_param("locationId");
				let found = state
					.devices
					.iter()
					.filter(|device| {
						let held = device["components"]
							.as_array()
							.unwrap()
							.iter()
							.flat_map(|part| {
								part["capabilities"].as_array().unwrap()
							});
						(ids.is_empty()
							|| ids.iter().any(|id| device["deviceId"] == *id))
							&& home
								.is_none_or(|home| device["locationId"] == home)
							&& can.is_none_or(|can| {
								held.clone().any(|held| held["id"] == can)
							})
					})
					.map(|device| Self::told_as(device, parts))
					.collect();
				// pages of two, each named whole by the one before it
				Ok(Self::page(found, parts, 2))
			}
			(HttpMethod::Get, ["devices", id]) => find(&state, id)
				.map(|device| Self::told_as(&device, parts))
				// assumed: no page says what an unknown id answers
				.ok_or(NONE),
			// Control Devices
			(HttpMethod::Post, ["devices", id, "commands"]) => {
				find(&state, id).ok_or(NONE)?;
				let sent = sent();
				let commands = sent["commands"].as_array().unwrap().clone();
				// Rate Limits, its guardrail
				if commands.len() > 10 {
					return Err((422, "Too many commands."));
				}
				let fate = core::mem::take(&mut state.fate);
				let results = (0..commands.len())
					// `NONE` standing for a command no result tells of
					.filter(|index| fate.get(*index) != Some(&"NONE"))
					.map(|index| {
						json!({
							"id": "5eb69bcf-1405-4c4a-8a32-0c3ed42ac357",
							"status": fate.get(index).unwrap_or(&"ACCEPTED"),
						})
					})
					.collect::<Vec<_>>();
				let told =
					commands.into_iter().map(|told| (id.to_string(), told));
				state.told.extend(told);
				Ok(json!({ "results": results }))
			}
			// `endpoint/locations.d.ts`
			(HttpMethod::Get, ["locations"]) => Ok(json!({"items": [
				{"locationId": Self::HOME, "name": "Home"},
				{"locationId": Self::CABIN, "name": "Cabin"},
			]})),
			// `endpoint/rooms.d.ts`
			(HttpMethod::Get, ["locations", home, "rooms"]) => {
				if !is_home(Some(home)) {
					return Err(NONE);
				}
				Ok(json!({"items": [
					{"roomId": Self::KITCHEN, "locationId": home,
						"name": "Kitchen"},
				], "_links": null}))
			}
			// `endpoint/scenes.d.ts`
			(HttpMethod::Get, ["scenes"]) => {
				let home = parts.get_param("locationId");
				if home.is_some() && !is_home(home) {
					return Err(NONE);
				}
				let scene =
					|id: &str, name| json!({"sceneId": id, "sceneName": name});
				let mut scenes = vec![
					scene(Self::EVENING, "Evening"),
					scene(Self::NIGHT, "Good night"),
					scene(Self::NIGHT_TOO, "Good night"),
				];
				// every home's where none is named, by its file
				if home.is_none() {
					scenes.push(scene(Self::CABIN, "Cabin away"));
				}
				Ok(json!({ "items": scenes }))
			}
			(HttpMethod::Post, ["scenes", id, "execute"]) => {
				state.ran.push(id.to_string());
				// assumed: its file types a `status` and names no word
				Ok(json!({"status": "success"}))
			}
			// `endpoint/capabilities.d.ts`, and
			// [Production Capabilities](https://developer.smartthings.com/docs/devices/capabilities/capabilities-reference)
			(HttpMethod::Get, ["capabilities", "switchLevel", "1"]) => {
				Ok(json!({
					"id": "switchLevel", "version": 1, "status": "live",
					"name": "Switch Level",
					"attributes": {"level": {
						"schema": {
							"type": "object",
							"properties": {
								"value": {"type": "integer", "minimum": 0,
									"maximum": 100},
								"unit": {"type": "string", "enum": ["%"]},
							},
							"required": ["value"],
						},
						"setter": "setLevel", "enumCommands": [],
					}},
					"commands": {"setLevel": {
						"name": "setLevel",
						"arguments": [
							{"name": "level", "optional": false,
								"schema": {"type": "integer"}},
							{"name": "rate", "optional": true,
								"schema": {"type": "integer"}},
						],
					}},
				}))
			}
			(HttpMethod::Get, ["capabilities", ..]) => Err(MISSING),
			// Installed App and Location
			(HttpMethod::Get, ["installedapps", Self::INSTALLED]) => {
				Ok(json!({
					"installedAppId": Self::INSTALLED,
					"installedAppType": "API_ONLY",
					"installedAppStatus": "AUTHORIZED",
					"displayName": "beet at home",
					"locationId": Self::HOME,
				}))
			}
			// `endpoint/history.d.ts`
			(HttpMethod::Get, ["history", "devices"]) => {
				if !is_home(parts.get_param("locationId")) {
					return Err(NONE);
				}
				let limit =
					parts.get_param("limit").unwrap().parse::<usize>().unwrap();
				// no page gives the order where none is asked, so the worst
				let oldest_first =
					parts.get_param("oldestFirst") != Some("false");
				let of = parts.get_param("deviceId");
				let before =
					parts.get_param("pagingBeforeEpoch").map(|epoch| {
						let hash = parts.get_param("pagingBeforeHash").unwrap();
						(
							epoch.parse::<i64>().unwrap(),
							hash.parse::<i64>().unwrap(),
						)
					});
				Ok(Self::history(of, limit, before, oldest_first))
			}
			// Subscribe to Server-Sent Events
			(HttpMethod::Post, ["sse", "subscriptions"]) => {
				let sent = sent();
				state.subscriptions.push(sent.clone());
				Ok(json!({
					"subscriptionId": Self::SUBSCRIPTION,
					"registrationUrl": state.stream, "version": 1,
					"name": sent["name"],
					"subscriptionFilters": sent["subscriptionFilters"],
				}))
			}
			(HttpMethod::Delete, ["sse", "subscriptions", _]) => {
				state.subscriptions.clear();
				Ok(json!({}))
			}
			(_, _) => Err(MISSING),
		}
	}

	/// The page of `items` its `page` asks for, `_links` holding the next, by
	/// `pagination.d.ts`.
	fn page(items: Vec<Json>, parts: &RequestParts, size: usize) -> Json {
		let page = parts
			.get_param("page")
			.map_or(0, |page| page.parse::<usize>().unwrap());
		let mut answer = json!({
			"items": items.iter().skip(page * size).take(size)
				.collect::<Vec<_>>(),
			"_links": {},
		});
		if items.len() > (page + 1) * size {
			let next = parts
				.url()
				.clone()
				.set_param("page", (page + 1).to_string());
			answer["_links"]["next"] = json!({"href": next.to_string()});
		}
		answer
	}

	/// Three of the lamp's events, two of them of one time.
	///
	/// `endpoint/history.d.ts` calls the page before an epoch the previous
	/// one, and the page after it the next.
	fn history(
		of: Option<&str>,
		limit: usize,
		before: Option<(i64, i64)>,
		oldest_first: bool,
	) -> Json {
		let event = |ago: i64, hash: i64, attribute: (&str, &str), value| {
			json!({
				"deviceId": Self::LAMP, "deviceName": "Kitchen lamp",
				"locationId": Self::HOME, "locationName": "Home",
				"time": Self::iso(Self::THEN - ago), "text": "told",
				"component": "main", "componentLabel": "main",
				"capability": attribute.0, "attribute": attribute.1,
				"value": value, "epoch": Self::THEN - ago, "hash": hash,
			})
		};
		let events = [
			event(0, 7, ("switchLevel", "level"), json!(50)),
			event(0, -3, ("switch", "switch"), json!("on")),
			event(60_000, 9, ("lockCodes", "lockCodes"), json!("secret")),
		];
		let mut left = events
			.iter()
			.filter(|event| of.is_none_or(|of| event["deviceId"] == of))
			.filter(|event| {
				before.is_none_or(|(epoch, hash)| {
					let own = event["epoch"].as_i64().unwrap();
					own < epoch
						|| (own == epoch
							&& event["hash"].as_i64().unwrap() < hash)
				})
			})
			.collect::<Vec<_>>();
		if oldest_first {
			left.reverse();
		}
		let link = json!({
			"href": "https://api.smartthings.com/v1/history/devices?page",
		});
		let mut answer = json!({
			"items": left.iter().take(limit).collect::<Vec<_>>(),
			"_links": {},
		});
		if left.len() > limit {
			answer["_links"]["previous"] = link.clone();
		}
		if before.is_some() {
			answer["_links"]["next"] = link;
		}
		answer
	}

	/// By [Rate Limits](https://developer.smartthings.com/docs/getting-started/rate-limits),
	/// which shows the body of a refusal.
	fn refusal(status: u16, message: &str) -> Response {
		Response::with_json(&json!({
			"requestId": "7F0D6E2A",
			"error": {"code": "Refused", "message": message, "details": []},
		}))
		.unwrap()
		.with_status(StatusCode::new(status))
	}
}

impl VendorMock for SmartThingsMock {
	fn install(&self, app: &mut App) { app.add_plugins(SmartThingsPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| {
					sent.starts_with(MockTransport::CREDENTIAL)
				});
			if !is_known {
				return Self::refusal(401, "Unauthorized.").xok();
			}
			// its stream refuses a client that does not say what it is
			if request.headers.first_raw("user-agent")
				!= Some(SmartThings::AGENT)
			{
				return Self::refusal(418, "Say what you are.").xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match mock.reply(&parts, &body) {
				Ok(answer) => Response::with_json(&answer),
				Err((status, message)) => Self::refusal(status, message).xok(),
			}
		})
	}

	/// By [Rate Limits](https://developer.smartthings.com/docs/getting-started/rate-limits)
	/// and [Troubleshoot](https://developer.smartthings.com/docs/service-integrations/troubleshoot).
	/// It says a scope is missing as it says anything else is not allowed, and
	/// has no cursor.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self::refusal(401, "Unauthorized."),
			MockRefusal::Forbidden => Self::refusal(403, "Forbidden."),
			MockRefusal::NotFound => Self::refusal(404, "Not found."),
			MockRefusal::Unavailable => Self::refusal(503, "Try again."),
			MockRefusal::QuotaSpent => Self::refusal(402, "Payment required."),
			MockRefusal::Throttled { wait } => {
				let mut refused = Self::refusal(429, "Too many requests.");
				refused
					.headers
					.set_raw("x-ratelimit-reset", wait.as_secs().to_string());
				refused
			}
			MockRefusal::RefusedScope | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, _event: MockEvent) { self.use_door(); }
}

const VERBS: &str = r#"verbs=[
	"smartthings/things", "smartthings/thing", "smartthings/rooms",
	"smartthings/scenes", "smartthings/capability", "smartthings/history",
	"smartthings/act", "smartthings/run"
]"#;

/// What follows the back door.
const FOLLOWS: &str =
	r#"watch=["things"] follow=["b9af18af-55c8-4441-83e2-bfe6021235c4"]"#;

/// Run `test` with the home reached by a token, every verb mounted and `more`
/// in its tag.
async fn with_scene<Fut>(
	mock: &SmartThingsMock,
	more: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<SmartThingsAccount bx:ref="samsung" name="samsung" secret="TOKEN"/>
<Router>
	<SmartThings account=$entity:samsung home="Home" {VERBS} {more}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// The same reached by an app that was let into it.
async fn with_app<Fut>(
	mock: &SmartThingsMock,
	more: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<SmartThingsAccount bx:ref="samsung" name="samsung" secret="SESSION"
	client_id="app" client_secret="CLIENT" redirect="https://home.example.org/callback"/>
<Router>
	<SmartThings account=$entity:samsung {VERBS} {more}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.with_fact(SmartThingsAccount::INSTALLED, SmartThingsMock::INSTALLED)
		.run(&scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<Json> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	let answer = scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.into_media_bytes()
		.await?;
	serde_json::from_slice::<Json>(answer.bytes())?.xok()
}

async fn get(scene: &MockScene, path: &str) -> Result<Json> {
	ask(
		scene,
		Request::get(Url::parse(format!("smartthings/{path}"))?),
	)
	.await
}

fn input<T: serde::de::DeserializeOwned>(body: Json) -> T {
	serde_json::from_value(body).unwrap()
}

/// The failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailure {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of SmartThings': {err}"))
		.failure
		.clone()
}

async fn receipts(scene: &MockScene) -> Result<CallReceipts> {
	CallReceipts::new(scene.tables().await?, SmartThings::ID, "samsung").xok()
}

#[beet::test(timeout_ms = 30_000)]
async fn reads_conform() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		let checks = ContractChecks::new(&scene.mock);
		macro_rules! reads {
			($check:ident, $what:literal, $home:ident => $ask:expr) => {
				checks
					.$check($what, || {
						let $home = home.clone();
						Box::pin(async move { $ask.await })
					})
					.await?;
			};
		}
		let lamp = SmartThingsMock::LAMP;
		reads!(read, "things", home => home.things(Some("switch"), None, None));
		reads!(read, "thing", home => home.thing(lamp));
		reads!(missing_parent, "thing", home => home.thing(lamp));
		reads!(read, "rooms", home => home.rooms());
		reads!(read, "scenes", home => home.runnable());
		reads!(read, "capability", home => home.capability("switchLevel"));
		reads!(missing_parent, "capability", home => {
			home.capability("switchLevel")
		});
		reads!(read, "history", home => home.history(lamp, None, None));
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn acts_conform() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		let receipts = receipts(&scene).await?;
		ContractChecks::new(&scene.mock)
			.act(
				"smartthings/act",
				false,
				|act, token| {
					let input = input(json!({
						"thing": SmartThingsMock::LAMP,
						"commands": [{"command": "switchLevel.setLevel",
							"arguments": [act]}],
					}));
					home.act(&receipts, input, token)
				},
				|act| {
					let done = mock
						.state()
						.told
						.iter()
						.filter(|(_, told)| told["arguments"] == json!([act]))
						.count();
					Box::pin(async move { done.xok() })
				},
			)
			.await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	with_scene(&SmartThingsMock::new(), FOLLOWS, |scene| async move {
		let feed = scene.feed("things").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A plan that ran out ends the watch, and a home out of reach does not.
#[beet::test(timeout_ms = 30_000)]
async fn its_feed_ends_with_the_plan() {
	with_scene(&SmartThingsMock::new(), FOLLOWS, |scene| async move {
		let feed = scene.feed("things").await?;
		feed.pass().await?;
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::QuotaSpent));
		let err = feed.pass().await.unwrap_err();
		WatchEnded::is(&err).xpect_true();
		err.to_string().xpect_contains("Payment required");
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::LapsedToken));
		let err = feed.pass().await.unwrap_err();
		WatchEnded::is(&err).xpect_false();
		OK
	})
	.await;
}

/// The home's things alone, from every page of them.
#[beet::test]
async fn lists_what_is_there() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		let ids = |things: Json| {
			things
				.as_array()
				.unwrap()
				.iter()
				.map(|thing| thing["id"].as_str().unwrap().to_string())
				.collect::<Vec<_>>()
		};
		ids(get(&scene, "things").await?).xpect_eq(vec![
			SmartThingsMock::LAMP,
			SmartThingsMock::DOOR,
			SmartThingsMock::LOCK,
		]);
		get(&scene, "things?can=switch").await?.xpect_eq(json!([{
			"id": SmartThingsMock::LAMP, "name": "Kitchen lamp",
			"kind": "Light", "room": SmartThingsMock::KITCHEN,
			"health": "ONLINE",
			"state": {
				"main": {"switch": {"value": "on",
					"since": "2026-04-28T18:48:24.934Z"}},
				"nightlight": {"switch": {"value": "off",
					"since": "2026-04-28T18:48:24.934Z"}},
			},
		}]));
		ids(get(&scene, "things?name=DOOR").await?)
			.xpect_eq(vec![SmartThingsMock::DOOR, SmartThingsMock::LOCK]);
		// a room by its name or its id
		for room in ["kitchen", SmartThingsMock::KITCHEN] {
			ids(get(&scene, &format!("things?room={room}")).await?)
				.xpect_eq(vec![SmartThingsMock::LAMP]);
		}
		let home = scene.own::<SmartThingsHome>().await?;
		failed(home.things(None, None, Some("Cellar")).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		get(&scene, "rooms").await?.xpect_eq(json!([
			{"id": SmartThingsMock::KITCHEN, "name": "Kitchen"},
		]));
		OK
	})
	.await;
}

#[beet::test]
async fn tells_all_of_a_thing() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		let path = |id: &str| format!("thing/{id}");
		let lock = get(&scene, &path(SmartThingsMock::LOCK)).await?;
		lock["health"].xpect_eq(json!("OFFLINE"));
		// what opens it is told to nobody
		lock["parts"].xpect_eq(json!({"main": {
			"lock": {"lock": {"value": "locked",
				"since": "2026-04-28T18:48:24.934Z"}},
			"lockCodes": {},
		}}));
		// one in another home of its owner's, and what is no id
		let home = scene.own::<SmartThingsHome>().await?;
		failed(home.thing(SmartThingsMock::HEATER).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		failed(home.thing("../locations").await)
			.kind
			.xpect_eq(ApiFailureKind::Invalid);
		OK
	})
	.await;
}

#[beet::test]
async fn tells_what_can_be_told() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		get(&scene, "capability/switchLevel")
			.await?
			.xpect_eq(json!({
				"id": "switchLevel", "status": "live",
				"commands": [{
					"command": "switchLevel.setLevel",
					"arguments": [
						{"name": "level", "is_required": true,
							"schema": {"type": "integer"}},
						{"name": "rate", "is_required": false,
							"schema": {"type": "integer"}},
					],
				}],
				"attributes": {"level": {"type": "integer", "minimum": 0,
					"maximum": 100}},
			}));
		OK
	})
	.await;
}

/// Two told at one time are told apart, so none is passed over between pages.
#[beet::test]
async fn tells_what_was() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		let path = format!("history/{}?limit=1", SmartThingsMock::LAMP);
		let mut told = Vec::new();
		let mut next = Json::Null;
		// a page more than there are events, so one that never ends shows
		for _ in 0..5 {
			let more = match next.as_str() {
				Some(next) => format!("{path}&before={next}"),
				None => path.clone(),
			};
			let page = get(&scene, &more).await?;
			for event in page["events"].as_array().unwrap() {
				told.push(event["attribute"].as_str().unwrap().to_string());
			}
			next = page["next"].clone();
			if next.is_null() {
				break;
			}
		}
		next.xpect_eq(Json::Null);
		// the third is a lock's codes, and left out
		told.xpect_eq(vec!["switchLevel.level", "switch.switch"]);
		get(&scene, &format!("{path}&before=yesterday"))
			.await
			.xpect_err();
		// one in another home has no history here, rather than an empty one
		let home = scene.own::<SmartThingsHome>().await?;
		failed(home.history(SmartThingsMock::HEATER, None, None).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// A token reaches every home of its owner, so which is meant must be said.
#[beet::test]
async fn asks_which_home() {
	let scene = r#"
<SmartThingsAccount bx:ref="samsung" name="samsung" secret="TOKEN"/>
<Router>
	<SmartThings account=$entity:samsung verbs=["smartthings/rooms"]/>
</Router>
"#;
	MockTransport::new(SmartThingsMock::new())
		.run(scene, |scene| async move {
			scene
				.own::<SmartThingsHome>()
				.await?
				.rooms()
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("Cabin");
			OK
		})
		.await
		.unwrap();
}

/// An app is in one home, found without the scope to read them all.
#[beet::test]
async fn an_app_knows_its_home() {
	with_app(&SmartThingsMock::new(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		home.runnable().await?.len().xpect_eq(3);
		scene
			.mock
			.calls()
			.iter()
			.any(|call| call.path.ends_with("/locations"))
			.xpect_false();
		home.called().await?.xpect_eq("the home of `samsung`");
		OK
	})
	.await;
}

#[beet::test]
async fn acts() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let request =
			Request::post("smartthings/act").with_json_body(&json!({
				"thing": SmartThingsMock::LAMP,
				"commands": [
					{"command": "switch.on", "part": "nightlight"},
					{"command": "acme.mood.setMood", "arguments": ["bright"]},
				],
			}))?;
		let acted = ask(&scene, request).await?;
		acted["commands"].xpect_eq(json!(["ACCEPTED", "ACCEPTED"]));
		acted["thing"]["name"].xpect_eq(json!("Kitchen lamp"));
		let lamp = SmartThingsMock::LAMP.to_string();
		mock.state().told.clone().xpect_eq(vec![
			(
				lamp.clone(),
				json!({"component": "nightlight", "capability": "switch",
					"command": "on", "arguments": []}),
			),
			// a maker's own capability holds dots of its own
			(
				lamp,
				json!({"component": "main", "capability": "acme.mood",
					"command": "setMood", "arguments": ["bright"]}),
			),
		]);
		OK
	})
	.await;
}

#[beet::test]
async fn sends_nothing_that_cannot_be_done() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		let receipts = receipts(&scene).await?;
		let on = json!({"command": "switch.on"});
		for (thing, commands, kind) in [
			(SmartThingsMock::LAMP, json!([]), ApiFailureKind::Invalid),
			(
				SmartThingsMock::LAMP,
				json!(vec![&on; 11]),
				ApiFailureKind::Invalid,
			),
			(
				SmartThingsMock::LAMP,
				json!([{"command": "on"}]),
				ApiFailureKind::Invalid,
			),
			(
				SmartThingsMock::LAMP,
				json!([{"command": "switch.on", "part": "oven"}]),
				ApiFailureKind::Invalid,
			),
			(
				SmartThingsMock::LAMP,
				json!([&on, {"command": "lock.unlock"}]),
				ApiFailureKind::Invalid,
			),
			("lamp", json!([&on]), ApiFailureKind::Invalid),
			(
				SmartThingsMock::HEATER,
				json!([&on]),
				ApiFailureKind::NotFound,
			),
		] {
			let input = input(json!({"thing": thing, "commands": commands}));
			// asked for by a token, it is refused as plainly
			let token = CallToken::new("again");
			failed(home.act(&receipts, input, token).await)
				.kind
				.xpect_eq(kind);
		}
		mock.state().told.is_empty().xpect_true();
		OK
	})
	.await;
}

/// SmartThings answers what failed as it answers what did not.
#[beet::test]
async fn owns_what_failed() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		let receipts = receipts(&scene).await?;
		for (fate, kind) in [
			(vec!["FAILED", "FAILED"], ApiFailureKind::Unknown),
			(vec!["ACCEPTED", "FAILED"], ApiFailureKind::OutcomeUnknown),
			// a word nobody documented, and a command left unanswered
			(vec!["ACCEPTED", "REJECTED"], ApiFailureKind::OutcomeUnknown),
			(vec!["ACCEPTED", "NONE"], ApiFailureKind::OutcomeUnknown),
			(vec!["NONE", "NONE"], ApiFailureKind::OutcomeUnknown),
		] {
			mock.state().fate = fate;
			let input = input(json!({
				"thing": SmartThingsMock::LAMP,
				"commands": [{"command": "switch.on"},
					{"command": "switch.off"}],
			}));
			failed(home.act(&receipts, input, CallToken::mint()).await)
				.kind
				.xpect_eq(kind);
		}
		OK
	})
	.await;
}

#[beet::test]
async fn does_what_the_scene_lets_it() {
	let mock = SmartThingsMock::new();
	let more = r#"commands=["switchLevel", "switch.on", "acme.mood"]
		scenes=["Evening"]"#;
	with_scene(&mock.clone(), more, |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		for (command, is_let) in [
			("switchLevel.setLevel", true),
			("switch.on", true),
			("switch.off", false),
			("acme.mood.setMood", true),
			("acme.unlock", false),
			("lock.unlock", false),
		] {
			home.allows(command).xpect_eq(is_let);
		}
		let receipts = receipts(&scene).await?;
		let off = input(json!({
			"thing": SmartThingsMock::LAMP,
			"commands": [{"command": "switch.off"}],
		}));
		failed(home.act(&receipts, off, CallToken::mint()).await)
			.message
			.xpect_contains("not among the `commands`");
		get(&scene, "scenes").await?.xpect_eq(json!([
			{"id": SmartThingsMock::EVENING, "name": "Evening"},
		]));
		let run = async |named: &str| {
			let input = input(json!({ "scene": named }));
			home.run(&receipts, input, CallToken::mint()).await
		};
		failed(run(SmartThingsMock::NIGHT).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		run("evening").await?;
		mock.state()
			.ran
			.clone()
			.xpect_eq(vec![SmartThingsMock::EVENING.to_string()]);
		mock.state().told.is_empty().xpect_true();
		OK
	})
	.await;
}

/// Two scenes of one name are never chosen between, and one asked for twice by
/// a token is run once.
#[beet::test]
async fn runs_the_scene_that_is_meant() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let home = scene.own::<SmartThingsHome>().await?;
		let receipts = receipts(&scene).await?;
		let named = |scene: &str| input(json!({ "scene": scene }));
		let failure = failed(
			home.run(&receipts, named("good night"), CallToken::mint())
				.await,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.message.xpect_contains(SmartThingsMock::NIGHT_TOO);
		for _ in 0..2 {
			home.run(
				&receipts,
				named(SmartThingsMock::NIGHT),
				CallToken::new("bedtime"),
			)
			.await?
			.name
			.as_str()
			.xpect_eq("Good night");
		}
		mock.state().ran.len().xpect_eq(1);
		OK
	})
	.await;
}

/// An agent is asked about each act apart, until the scene says which it may
/// do.
#[beet::test]
async fn consent_is_to_what_is_named() {
	for (more, act, run) in [
		("", true, true),
		(r#"commands=["switch"]"#, false, true),
		(r#"scenes=["Evening"]"#, true, false),
	] {
		with_scene(&SmartThingsMock::new(), more, move |scene| async move {
			let verbs = scene
				.world()
				.with_state::<Query<&Verb>, _>(|verbs| {
					verbs.iter().cloned().collect::<Vec<_>>()
				})
				.await;
			for (name, is_each) in
				[("smartthings/act", act), ("smartthings/run", run)]
			{
				let verb =
					verbs.iter().find(|verb| verb.name() == name).unwrap();
				verb.labels()
					.contains(VerbLabel::Permanent)
					.xpect_eq(is_each);
				verb.labels().contains(VerbLabel::Shared).xpect_true();
			}
			OK
		})
		.await;
	}
}

#[beet::test]
async fn shows_what_it_would_do() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<SmartThingsHome>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		tag.call_detached(
			SmartThingsAct::describe.into_action(),
			Request::post("act").with_json_body(&json!({
				"thing": SmartThingsMock::LAMP,
				"commands": [
					{"command": "switch.on", "part": "nightlight"},
					{"command": "switchLevel.setLevel", "arguments": [40]},
				],
			}))?,
		)
		.await?
		.xpect_eq(format!(
			"`switch.on` to its \"nightlight\", then `switchLevel.setLevel` \
			 with [40] on \"Kitchen lamp\" (`{}`), in the home \"Home\" of \
			 `samsung`",
			SmartThingsMock::LAMP
		));
		tag.call_detached(
			SmartThingsAct::describe.into_action(),
			Request::post("act").with_json_body(&json!({
				"thing": SmartThingsMock::LOCK,
				"commands": [{"command": "lock.unlock"}],
			}))?,
		)
		.await?
		.xpect_contains("which SmartThings cannot reach now");
		tag.call_detached(
			SmartThingsAct::describe.into_action(),
			Request::post("act").with_json_body(&json!({
				"thing": SmartThingsMock::DOOR,
				"commands": [{"command": "contactSensor.open"}],
			}))?,
		)
		.await?
		.xpect_contains("which has been silent too long");
		tag.call_detached(
			SmartThingsRun::describe.into_action(),
			Request::post("run")
				.with_json_body(&json!({"scene": "evening"}))?,
		)
		.await?
		.xpect_contains("run the scene \"Evening\"");
		mock.state().told.is_empty().xpect_true();
		mock.state().ran.is_empty().xpect_true();
		OK
	})
	.await;
}

async fn follow(scene: &MockScene, attributes: &[&str]) -> SmartThingsFollow {
	SmartThingsFollow {
		home: scene.own::<SmartThingsHome>().await.unwrap(),
		things: vec![SmartThingsMock::DOOR.into()],
		attributes: attributes.iter().copied().map(SmolStr::new).collect(),
	}
}

async fn told_since(follow: &SmartThingsFollow, since: i64) -> Vec<Change> {
	match follow
		.feed()
		.poll(ChangeCursor::new(since.to_string()))
		.await
		.unwrap()
	{
		ChangePoll::Changes { changes, .. } => changes,
		ChangePoll::Expired => panic!("a listing never expires"),
	}
}

/// What tells the same again, ie a button, is a change, and what opens or shows
/// the home is none.
#[beet::test]
async fn follows_what_it_is_told_to() {
	let mock = SmartThingsMock::new();
	with_scene(&mock.clone(), "", |scene| async move {
		let door = SmartThingsMock::DOOR;
		// a day on, past what the feed looks back over
		let later = SmartThingsMock::THEN + 25 * 60 * 60 * 1000;
		mock.state().latest = later;
		let all = follow(&scene, &[]).await;
		told_since(&all, later).await.len().xpect_eq(0);
		mock.door_tells("button", "button", json!("pushed"));
		mock.door_tells("webrtc", "turnInfo", json!("another-password"));
		let changes = told_since(&all, later).await;
		changes.len().xpect_eq(1);
		changes[0].event.clone().xpect_eq(ChangeEvent::Changed {
			item: format!("{door}/main/button.button").into(),
		});
		changes[0]
			.body
			.clone()
			.xpect_eq(Value::from_serde(json!({"value": "pushed"})).ok());
		// what was not asked after is not told
		let contact = follow(&scene, &["contactSensor.contact"]).await;
		told_since(&contact, later).await.len().xpect_eq(0);
		mock.use_door();
		told_since(&contact, later).await.len().xpect_eq(1);
		OK
	})
	.await;
}

/// One that is not there is never followed in silence, nor does it silence
/// another.
#[beet::test]
async fn misses_what_is_not_there() {
	with_scene(&SmartThingsMock::new(), "", |scene| async move {
		let mut follow = follow(&scene, &[]).await;
		follow.things.push(SmartThingsMock::HEATER.into());
		told_since(&follow, SmartThingsMock::THEN)
			.await
			.len()
			.xpect_eq(3);
		follow.things.remove(0);
		let cursor = ChangeCursor::new("0");
		failed(follow.feed().poll(cursor).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		OK
	})
	.await;
}

/// `event` and `data` as a stream gives them.
fn events(
	events: Vec<(&str, String)>,
) -> impl stream::Stream<Item = Result<(String, String), BevyError>> + use<> {
	let events = events
		.into_iter()
		.map(|(event, data)| Ok((event.to_string(), data)))
		.collect::<Vec<_>>();
	stream::iter(events)
}

/// As its page shows one.
fn device_event(thing: &str, capability: &str, attribute: &str) -> String {
	json!({
		"eventTime": 1_536_708_654_731_i64, "eventType": "DEVICE_EVENT",
		"deviceEvent": {
			"eventId": "ba65aafb-b61a-11e8-9cc3-83b27408aa79",
			"locationId": SmartThingsMock::HOME, "deviceId": thing,
			"componentId": "main", "capability": capability,
			"attribute": attribute, "value": "open", "valueType": "string",
			"stateChange": true, "subscriptionName": "beet",
		},
	})
	.to_string()
}

/// The feed is asked to look at what it tells of, and at nothing else.
#[beet::test(timeout_ms = 30_000)]
async fn an_event_wakes_the_feed() {
	with_app(&SmartThingsMock::new(), FOLLOWS, |scene| async move {
		let feed = scene.feed("things").await?;
		let follow = follow(&scene, &["contactSensor.contact"]).await;
		let door = SmartThingsMock::DOOR;
		for (event, data, is_woken) in [
			("CONTROL_EVENT", "welcome".to_string(), true),
			(
				"DEVICE_EVENT",
				device_event(door, "contactSensor", "contact"),
				true,
			),
			// one that is of no form known may be a change
			("DEVICE_EVENT", "{}".to_string(), true),
			(
				"DEVICE_EVENT",
				device_event(door, "battery", "battery"),
				false,
			),
			(
				"DEVICE_EVENT",
				device_event(SmartThingsMock::LAMP, "contactSensor", "contact"),
				false,
			),
			("MODE_EVENT", "{}".to_string(), false),
		] {
			let goodbye = ("CONTROL_EVENT", "goodbye".to_string());
			SmartThingsEvents::hold(
				events(vec![(event, data), goodbye]),
				&follow,
				&feed,
			)
			.await?;
			async_ext::timeout(Duration::from_millis(50), feed.wait())
				.await
				.is_ok()
				.xpect_eq(is_woken);
		}
		// one that ends with no word is broken, and opened again as such
		SmartThingsEvents::hold(events(vec![]), &follow, &feed)
			.await
			.xpect_err();
		OK
	})
	.await;
}

/// It asks for the things followed alone, ten to a filter, and hands its
/// credential to no other address.
#[beet::test]
async fn subscribes_to_what_it_follows() {
	let mock = SmartThingsMock::new();
	with_app(&mock.clone(), "", |scene| async move {
		let mut follow = follow(&scene, &[]).await;
		follow.things = vec![SmartThingsMock::DOOR.into(); 11];
		let events = SmartThingsEvents {
			follow,
			auth: Arc::new(NoAuth),
		};
		let subscription = events.subscribe().await?;
		let asked = mock.state().subscriptions[0].clone();
		let filters = asked["subscriptionFilters"].as_array().unwrap();
		filters
			.iter()
			.map(|filter| filter["value"].as_array().unwrap().len())
			.collect::<Vec<_>>()
			.xpect_eq(vec![10, 1]);
		filters[0]["type"].xpect_eq(json!("DEVICEIDS"));
		filters[0]["eventType"].xpect_eq(json!(["DEVICE_EVENT"]));
		let request = SmartThingsEvents::activate(&subscription)?;
		request
			.headers()
			.first_raw("accept")
			.unwrap()
			.xpect_contains("text/event-stream");
		request
			.headers()
			.first_raw("user-agent")
			.xpect_eq(Some(SmartThings::AGENT));
		mock.state().stream =
			"https://api.smartthings.com.example.org/filters/1".into();
		let elsewhere = events.subscribe().await?;
		SmartThingsEvents::activate(&elsewhere)
			.unwrap_err()
			.to_string()
			.xpect_contains("not its own");
		OK
	})
	.await;
}
