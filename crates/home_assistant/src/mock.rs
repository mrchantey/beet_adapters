//! [`HomeAssistantMock`], answering as the server's own package
//! [`homeassistant` 2026.12.3](https://pypi.org/project/homeassistant/2026.12.3/)
//! has each view, whose file is named above it. A bare status is answered as
//! `aiohttp` does, its number and reason as text.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// A small house.
#[derive(Clone)]
pub(crate) struct HomeAssistantMock(Arc<Mutex<HomeState>>);

struct HomeState {
	things: Vec<Json>,
	/// Each service called and with what, but those that only answer.
	done: Vec<(String, Json)>,
	/// The latest `last_changed` there is, in milliseconds.
	latest: i64,
	/// Whether the token is of one who may administer it.
	is_admin: bool,
}

/// A status and what is said with it: a `message`, or a bare status.
#[derive(Debug, Clone)]
struct HomeRefusal(u16, Option<String>);

type Answered = Result<Response, HomeRefusal>;

impl HomeRefusal {
	const BAD: Self = Self(400, None);
	const UNAUTHORIZED: Self = Self(401, None);
	const NOT_FOUND: Self = Self(404, None);

	fn said(status: u16, message: &str) -> Self {
		Self(status, Some(message.into()))
	}

	/// By `HomeAssistantView.json_message` of
	/// `homeassistant/helpers/http.py`.
	fn respond(self) -> Response {
		let Self(status, message) = self;
		match message {
			Some(message) => {
				Response::with_json(&json!({"message": message})).unwrap()
			}
			None => {
				let reason = match status {
					400 => "Bad Request",
					401 => "Unauthorized",
					403 => "Forbidden",
					404 => "Not Found",
					503 => "Service Unavailable",
					_ => "Internal Server Error",
				};
				Response::ok_body(
					format!("{status}: {reason}"),
					MediaType::Text,
				)
			}
		}
		.with_status(StatusCode::new(status))
	}
}

/// A time as Python writes one, to the microsecond with its offset.
fn python(millis: i64) -> String {
	Timestamp::from_millis(millis)
		.format_iso8601()
		.replace('Z', "456+00:00")
}

impl HomeAssistantMock {
	pub const DOOR: &'static str = "binary_sensor.front_door";
	/// When everything was last changed, till something is.
	const THEN: i64 = 1_777_604_645_123;

	pub fn new() -> Self {
		// `State.as_dict` of `homeassistant/core.py`
		let thing = |id: &str, state: &str, attributes: Json| {
			json!({
				"entity_id": id, "state": state, "attributes": attributes,
				"last_changed": python(Self::THEN),
				"last_reported": python(Self::THEN + 5_000),
				"last_updated": python(Self::THEN + 1_000),
				"context": {"id": "01KQG0", "parent_id": null, "user_id": null},
			})
		};
		let things = vec![
			thing(
				"light.kitchen",
				"off",
				json!({"friendly_name": "Kitchen \"big\" light",
					"brightness": null, "supported_color_modes": ["brightness"]}),
			),
			thing("light.hall", "on", json!({"brightness": 128})),
			thing("light.attic", "unavailable", json!({})),
			thing(
				"sensor.outdoor_temperature",
				"21.5",
				json!({"friendly_name": "Outdoor temperature",
					"unit_of_measurement": "°C",
					"device_class": "temperature"}),
			),
			thing(
				Self::DOOR,
				"off",
				json!({"friendly_name": "Front door", "device_class": "door"}),
			),
			thing(
				"lock.front_door",
				"locked",
				json!({"friendly_name": "Front door lock"}),
			),
			thing("lock.shed", "locked", json!({"friendly_name": "Shed"})),
			// `code_format` of `homeassistant/components/lock/entity.py`
			thing(
				"lock.safe",
				"locked",
				json!({"friendly_name": "Safe", "code_format": "^\\d{4}$"}),
			),
			thing(
				"group.locks",
				"locked",
				json!({"entity_id": ["lock.front_door", "lock.safe"]}),
			),
			// a signed path (`async_process_play_media_url` of
			// `homeassistant/components/media_player/browse_media.py`) and a
			// picture another server keeps behind its own key
			thing(
				"media_player.tv",
				"playing",
				json!({"friendly_name": "Television",
					"media_content_id":
						"http://homeassistant.local:8123/media/a.mp3?authSig=k3y",
					"entity_picture":
						"http://media.lan/art?X-Plex-Token=k3y",
					"queue": [{"art": "/art?size=1&token=k3y"}, {"title": "A"}]}),
			),
			thing(
				"scene.evening",
				"unknown",
				json!({"friendly_name": "Evening"}),
			),
			thing(
				"camera.garden",
				"idle",
				json!({"access_token": "k3y", "friendly_name": "Garden",
					"entity_picture":
						"/api/camera_proxy/camera.garden?token=k3y"}),
			),
			thing("camera.attic", "off", json!({})),
			thing("image.floor_plan", python(Self::THEN).as_str(), json!({})),
			thing(
				"weather.home",
				"sunny",
				json!({"temperature": 21.5, "temperature_unit": "°C",
					"precipitation_unit": "mm", "wind_speed_unit": "km/h"}),
			),
			thing("calendar.family", "off", json!({})),
			thing("calendar.broken", "off", json!({})),
			thing("todo.shopping_list", "2", json!({})),
		];
		Self(Arc::new(Mutex::new(HomeState {
			things,
			done: Vec::new(),
			latest: Self::THEN,
			is_admin: true,
		})))
	}

	fn state(&self) -> MutexGuard<'_, HomeState> { self.0.lock().unwrap() }

	fn json(body: &Json) -> Answered { Ok(Response::with_json(body).unwrap()) }

	/// `homeassistant/components/api/__init__.py`, but where another is named.
	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let url = parts.url();
		let path = url.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let body = match body.is_empty() {
			true => json!({}),
			false => serde_json::from_slice::<Json>(body).map_err(|_| {
				HomeRefusal::said(400, "Data should be valid JSON.")
			})?,
		};
		let mut state = self.state();
		match (*parts.method(), path.as_slice()) {
			// `APIConfigView`
			(HttpMethod::Get, ["api", "config"]) => Self::json(&json!({
				"location_name": "Casa", "version": "2026.12.3",
				"state": "RUNNING", "time_zone": "Europe/Rome",
				"latitude": 41.89, "longitude": 12.49, "elevation": 37,
				"components": ["light", "lock"],
			})),
			(HttpMethod::Get, ["api", "states"]) => {
				Self::json(&state.things.clone().into())
			}
			(HttpMethod::Get, ["api", "states", id]) => state
				.find(id)
				.cloned()
				.ok_or(HomeRefusal::said(404, "Entity not found."))
				.and_then(|thing| Self::json(&thing)),
			(HttpMethod::Get, ["api", "services"]) => {
				Self::json(&Self::services())
			}
			(HttpMethod::Post, ["api", "services", domain, service]) => {
				let answers = parts.has_param("return_response");
				state.call(domain, service, body, answers)
			}
			// `APITemplateView`, its answer text
			(HttpMethod::Post, ["api", "template"]) => {
				if !state.is_admin {
					return Err(HomeRefusal::UNAUTHORIZED);
				}
				if body["template"] != HomeAssistantClient::ROOMS {
					return Err(HomeRefusal::said(
						400,
						"Error rendering template",
					));
				}
				let rooms = json!([
					{"id": "kitchen", "name": "Kitchen",
						"things": ["light.kitchen", "light.gone"]},
					{"id": "salotto_1", "name": "Living room", "things": []},
				]);
				Ok(Response::ok_body(rooms.to_string(), MediaType::Text))
			}
			(HttpMethod::Get, ["api", "history", "period", since]) => {
				Self::history(parts, since)
			}
			// `CameraImageView` of
			// `homeassistant/components/camera/__init__.py`
			(HttpMethod::Get, ["api", "camera_proxy", id]) => match *id {
				"camera.garden" => {
					Ok(Response::ok_body(b"garden".to_vec(), MediaType::Jpeg))
				}
				"camera.attic" => Err(HomeRefusal(503, None)),
				_ => Err(HomeRefusal::NOT_FOUND),
			},
			// `ImageView` of `homeassistant/components/image/__init__.py`
			(HttpMethod::Get, ["api", "image_proxy", id]) => match *id {
				"image.floor_plan" => {
					Ok(Response::ok_body(b"plan".to_vec(), MediaType::Png))
				}
				_ => Err(HomeRefusal::NOT_FOUND),
			},
			(HttpMethod::Get, ["api", "calendars", id]) => {
				Self::calendar(parts, id)
			}
			_ => Err(HomeRefusal::NOT_FOUND),
		}
	}

	/// `HistoryPeriodView` of `homeassistant/components/history/__init__.py`,
	/// its first state being what the thing was at the beginning.
	fn history(parts: &RequestParts, since: &str) -> Answered {
		let read = |text: &str| Timestamp::parse_rfc3339(text);
		let since = read(since)
			.ok_or(HomeRefusal::said(400, "Invalid datetime"))?
			.millis();
		let id = parts
			.get_param("filter_entity_id")
			.ok_or(HomeRefusal::said(400, "filter_entity_id is missing"))?;
		// a day where none is asked for, whatever the time now
		let until = match parts.get_param("end_time") {
			Some(until) => read(until)
				.ok_or(HomeRefusal::said(400, "Invalid end_time"))?
				.millis(),
			None => since + 24 * 60 * 60 * 1000,
		};
		if id != "sensor.outdoor_temperature" {
			return Self::json(&json!([]));
		}
		let is_whole = !parts.has_param("minimal_response");
		let mut told = vec![json!({
			"entity_id": id, "state": "19.0", "attributes": {},
			"last_changed": python(since), "last_updated": python(since),
		})];
		for (later, state) in
			[(1, "20.0"), (2, "20.0"), (3, "unavailable"), (4, "21.5")]
		{
			let changed = Self::THEN - (5 - later) * 60 * 60 * 1000;
			if (since..until).contains(&changed) {
				let mut state =
					json!({"state": state, "last_changed": python(changed)});
				if is_whole {
					state["entity_id"] = id.into();
				}
				told.push(state);
			}
		}
		Self::json(&json!([told]))
	}

	/// `CalendarEventView` of
	/// `homeassistant/components/calendar/__init__.py`.
	fn calendar(parts: &RequestParts, id: &str) -> Answered {
		let time = |name: &str| {
			parts
				.get_param(name)
				.and_then(Timestamp::parse_rfc3339)
				.ok_or(HomeRefusal(400, None))
		};
		if time("start")? > time("end")? {
			return Err(HomeRefusal::BAD);
		}
		match id {
			"calendar.family" => Self::json(&json!([
				{"start": {"date": "2026-05-01"}, "end": {"date": "2026-05-02"},
					"summary": "Labor day", "description": null,
					"location": null, "uid": null, "recurrence_id": null,
					"rrule": null},
				{"start": {"dateTime": "2026-05-01T19:00:00+02:00"},
					"end": {"dateTime": "2026-05-01T21:00:00+02:00"},
					"summary": "Dinner", "description": "Bring wine",
					"location": "Nonna's", "uid": "ev-1",
					"recurrence_id": null, "rrule": null},
			])),
			"calendar.broken" => Err(HomeRefusal::said(
				500,
				"Error reading events: the calendar's server is away",
			)),
			_ => Err(HomeRefusal::BAD),
		}
	}

	/// `APIServicesView`, each as `homeassistant/components/*/services.yaml`
	/// and a script have it.
	fn services() -> Json {
		let target = |kind: &str| json!({"entity": [{"domain": [kind]}]});
		json!([
			// `homeassistant/components/bond/services.yaml`
			{"domain": "bond", "services": {
				"start_increasing_brightness": {"target": {"entity": [
					{"integration": "bond", "domain": ["light"]},
				]}, "fields": {}},
			}},
			{"domain": "light", "services": {
				"turn_on": {"target": target("light"), "fields": {
					"brightness_pct": {"selector": {"number":
						{"min": 0, "max": 100, "unit_of_measurement": "%"}}},
					"transition": {"selector": {"number":
						{"min": 0, "max": 300}}},
				}},
				"toggle": {"target": target("light"), "fields": {
					"transition": {"selector": {"number":
						{"min": 0, "max": 300}}},
				}},
			}},
			// `homeassistant/components/homeassistant/services.yaml`
			{"domain": "homeassistant", "services": {
				"turn_off": {"target": null, "fields": {}},
			}},
			{"domain": "lock", "services": {
				"unlock": {"target": target("lock"), "fields": {
					"code": {"example": 1234, "selector": {"text": null}},
				}},
			}},
			{"domain": "scene", "services": {
				"turn_on": {"target": target("scene"), "fields": {}},
			}},
			{"domain": "script", "services": {
				"good_night": {"name": "Good night",
					"description": "Turns everything off", "fields": {},
					"response": {"optional": true}},
				"half_done": {"name": "Half done", "fields": {},
					"response": {"optional": true}},
				"half_allowed": {"name": "Half allowed", "fields": {},
					"response": {"optional": true}},
			}},
			{"domain": "todo", "services": {
				"get_items": {"target": target("todo"), "fields": {
					"status": {"example": "needs_action"},
				}, "response": {"optional": false}},
			}},
			{"domain": "weather", "services": {
				"get_forecasts": {"target": target("weather"), "fields": {
					"type": {"required": true},
				}, "response": {"optional": false}},
			}},
		])
	}

	/// `State.as_compressed_state`'s time, in seconds.
	pub fn seconds(&self, id: &str) -> f64 {
		let told = self.state().find(id).unwrap()["last_changed"]
			.as_str()
			.unwrap()
			.to_string();
		let millis = Timestamp::parse_rfc3339(&told).unwrap().millis();
		millis as f64 / 1e3 + 456e-6
	}

	/// The door opens where it was shut, and shuts where it was open.
	pub fn use_door(&self) {
		let mut state = self.state();
		let is_shut = state.find(Self::DOOR).unwrap()["state"] == "off";
		state.set(Self::DOOR, if is_shut { "on" } else { "off" });
	}
}

impl HomeState {
	fn find(&self, id: &str) -> Option<&Json> {
		self.things.iter().find(|thing| thing["entity_id"] == id)
	}

	fn set(&mut self, id: &str, state: &str) -> Json {
		self.latest = (self.latest + 1).max(Timestamp::now().millis());
		let changed = python(self.latest);
		let mut things = self.things.iter_mut();
		let thing = things.find(|thing| thing["entity_id"] == id).unwrap();
		thing["state"] = state.into();
		for time in ["last_changed", "last_reported", "last_updated"] {
			thing[time] = changed.clone().into();
		}
		thing.clone()
	}

	/// `APIDomainServicesView`. A thing named that is not there, is of another
	/// kind or is out of reach is passed over, by
	/// `homeassistant/helpers/service.py`.
	fn call(
		&mut self,
		domain: &str,
		service: &str,
		data: Json,
		answers: bool,
	) -> Answered {
		let services = HomeAssistantMock::services();
		let known = services
			.as_array()
			.unwrap()
			.iter()
			.find(|known| known["domain"] == domain)
			.and_then(|known| known["services"].get(service))
			.ok_or(HomeRefusal::BAD)?;
		// 1. whether it answers, and is asked to
		match (&known["response"]["optional"], answers) {
			(Json::Null, true) => {
				return Err(HomeRefusal::said(
					400,
					"Service does not support responses. Remove \
					 return_response from request.",
				));
			}
			(Json::Bool(false), false) => {
				return Err(HomeRefusal::said(
					400,
					"Service call requires responses but caller did not ask \
					 for responses. Add ?return_response to query parameters.",
				));
			}
			_ => {}
		}
		// 2. a field it does not take
		let data = data.as_object().ok_or(HomeRefusal::BAD)?.clone();
		let fields = known["fields"].as_object().unwrap();
		if data.keys().any(|name| {
			!fields.contains_key(name)
				&& !["entity_id", "area_id"].contains(&name.as_str())
		}) {
			return Err(HomeRefusal::BAD);
		}
		// 3. what it is done to, one or a list
		let mut ids = match data.get("entity_id") {
			Some(Json::String(id)) => vec![id.clone()],
			Some(Json::Array(ids)) => ids
				.iter()
				.filter_map(|id| id.as_str().map(ToString::to_string))
				.collect(),
			_ => Vec::new(),
		};
		if data.get("area_id") == Some(&json!(["kitchen"])) {
			ids.push("light.kitchen".into());
		}
		// a group is what is in it (`TargetSelection`'s expansion of
		// `homeassistant/helpers/target.py`)
		if let Some(place) = ids.iter().position(|id| id == "group.locks") {
			ids.splice(place..=place, [
				"lock.front_door".to_string(),
				"lock.safe".to_string(),
			]);
		}
		// `homeassistant.turn_off` hands each kind to its own action, and
		// passes over a kind with none
		// (`homeassistant/components/homeassistant/services.py`)
		let has_own = |kind: &str| {
			services.as_array().unwrap().iter().any(|known| {
				known["domain"] == kind
					&& known["services"].get(service).is_some()
			})
		};
		let ids = ids
			.into_iter()
			.filter(|id| {
				let is_reached = match domain {
					"homeassistant" => has_own(HomeId::kind(id)),
					_ => HomeId::kind(id) == domain,
				};
				is_reached
					&& self
						.find(id)
						.is_some_and(|thing| thing["state"] != "unavailable")
			})
			.collect::<Vec<_>>();
		match (domain, service) {
			("weather", _) | ("todo", _) => {
				let Some(id) = ids.first() else {
					return Err(HomeRefusal::said(
						500,
						"Service call requested response data but did not \
						 match any entities",
					));
				};
				Self::answer(domain, id, &data)
			}
			// a step it cannot take, after one it did, which
			// `APIDomainServicesView` answers as a bare `400`
			("script", "half_done") => {
				self.set("light.hall", "off");
				Err(HomeRefusal::BAD)
			}
			// and one its user may not have
			("script", "half_allowed") => {
				self.set("light.hall", "off");
				Err(HomeRefusal::UNAUTHORIZED)
			}
			_ => {
				let has_code = data.contains_key("code");
				self.done.push((format!("{domain}.{service}"), data.into()));
				self.change(service, ids, has_code, answers)
			}
		}
	}

	fn change(
		&mut self,
		service: &str,
		ids: Vec<String>,
		has_code: bool,
		answers: bool,
	) -> Answered {
		let mut changed = Vec::new();
		let mut refused = None;
		for id in &ids {
			// each is done apart, and the first refusal answered once all are
			// (`_async_handle_entity_calls` of
			// `homeassistant/helpers/service.py`)
			if id == "lock.safe" && !has_code {
				refused = Some(HomeRefusal::said(
					400,
					"The code for lock.safe doesn't match pattern ^\\d{4}$.",
				));
				continue;
			}
			if id == "lock.shed" {
				return Err(HomeRefusal::said(500, "The lock is jammed"));
			}
			let was = self.find(id).unwrap()["state"].clone();
			let steps = match service {
				"unlock" => vec!["unlocking", "unlocked"],
				"toggle" if was == "on" => vec!["off"],
				"turn_on" | "toggle" if id.starts_with("light") => vec!["on"],
				_ => vec!["2026-05-01T03:04:05.123456+00:00"],
			};
			for step in steps {
				if was != step {
					changed.push(self.set(id, step));
				}
			}
		}
		if let Some(refused) = refused {
			return Err(refused);
		}
		HomeAssistantMock::json(&match answers {
			true => json!({
				"changed_states": changed,
				"service_response": {
					"lights_left_on": 2,
					// `get_browse_image_url` of
					// `homeassistant/components/media_player/entity.py`
					"thumbnail": "/api/media_player_proxy/media_player.tv/browse_media/a/b?token=k3y",
				},
			}),
			false => changed.into(),
		})
	}

	/// `homeassistant/components/{weather,todo}/services.py`.
	fn answer(
		domain: &str,
		id: &str,
		data: &serde_json::Map<String, Json>,
	) -> Answered {
		let said = match domain {
			"weather" => match data.get("type").and_then(Json::as_str) {
				Some("daily") => json!({"forecast": [{
					"datetime": "2026-05-02T10:00:00+00:00",
					"condition": "rainy", "temperature": 18.0, "templow": 9.0,
					"precipitation": 4.2, "precipitation_probability": 80,
				}]}),
				Some("hourly" | "twice_daily") => {
					return Err(HomeRefusal::said(
						400,
						"The entity weather.home does not support forecast \
						 type hourly",
					));
				}
				_ => return Err(HomeRefusal::BAD),
			},
			_ => {
				let items = [
					json!({"summary": "Milk", "uid": "it-1",
						"status": "needs_action", "due": "2026-05-02"}),
					json!({"summary": "Bread", "uid": "it-2",
						"status": "completed"}),
					// `api_items_factory` of
					// `homeassistant/components/todo/entity.py` leaves out
					// what a list did not say
					json!({"uid": "it-3"}),
				];
				let wanted = data.get("status").and_then(Json::as_array);
				let items = items
					.into_iter()
					.filter(|item| {
						wanted.is_none_or(|wanted| {
							item.get("status")
								.is_some_and(|status| wanted.contains(status))
						})
					})
					.collect::<Vec<_>>();
				json!({"items": items})
			}
		};
		HomeAssistantMock::json(&json!({
			"changed_states": [], "service_response": {id: said},
		}))
	}
}

impl VendorMock for HomeAssistantMock {
	fn install(&self, app: &mut App) { app.add_plugins(HomeAssistantPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			// `homeassistant/components/http/auth.py`
			let is_known = request
				.headers
				.first_raw("authorization")
				.and_then(|sent| sent.strip_prefix("Bearer "))
				.is_some_and(|sent| {
					sent.starts_with(MockTransport::CREDENTIAL)
				});
			if !is_known {
				return HomeRefusal::UNAUTHORIZED.respond().xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			mock.reply(&parts, &body)
				.unwrap_or_else(HomeRefusal::respond)
				.xok()
		})
	}

	/// It has no scopes, limits no pace and has no cursor.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => HomeRefusal::UNAUTHORIZED,
			// an address that is banned, by
			// `homeassistant/components/http/ban.py`
			MockRefusal::Forbidden => HomeRefusal(403, None),
			MockRefusal::NotFound => {
				HomeRefusal::said(404, "Entity not found.")
			}
			MockRefusal::Unavailable => HomeRefusal(500, None),
			MockRefusal::RefusedScope
			| MockRefusal::Throttled { .. }
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.respond()
		.xsome()
	}

	fn happen(&self, _event: MockEvent) { self.use_door(); }
}

/// Run `test` with the house, every verb mounted and `more` in its tag.
pub(crate) async fn with_scene<Fut>(
	mock: &HomeAssistantMock,
	more: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<HomeAssistantAccount bx:ref="home" name="home" secret="HOME_ASSISTANT"
	address="http://homeassistant.local:8123"/>
<Router>
	<HomeAssistant account=$entity:home verbs=[
		"home_assistant/things", "home_assistant/thing",
		"home_assistant/rooms", "home_assistant/actions",
		"home_assistant/history", "home_assistant/picture",
		"home_assistant/forecast", "home_assistant/events",
		"home_assistant/items", "home_assistant/act"
	] {more}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<MediaBytes> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.into_media_bytes()
		.await
}

async fn get(scene: &MockScene, path: &str) -> Result<Json> {
	let path = format!("home_assistant/{path}");
	ask(scene, Request::get(Url::parse(path)?))
		.await
		.map(json_of)
}

async fn act(scene: &MockScene, body: Json) -> Result<Json> {
	let request = Request::post("home_assistant/act").with_json_body(&body)?;
	ask(scene, request).await.map(json_of)
}

fn json_of(answer: MediaBytes) -> Json {
	serde_json::from_slice(answer.bytes()).unwrap()
}

fn input(body: Json) -> HomeAssistantActInput {
	serde_json::from_value(body).unwrap()
}

/// The failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailure {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of Home Assistant's: {err}"))
		.failure
		.clone()
}

#[beet::test(timeout_ms = 30_000)]
async fn reads_conform() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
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
		let garden = "camera.garden";
		reads!(read, "things", home => home.things(None, None, None));
		reads!(read, "thing", home => home.thing("light.hall"));
		reads!(missing_parent, "thing", home => home.thing("light.hall"));
		reads!(read, "rooms", home => home.rooms());
		reads!(read, "actions", home => home.actions(None));
		reads!(read, "history", home => home.history(garden, None, None));
		reads!(read_bytes, "picture", home => home.picture(garden));
		reads!(missing_parent, "picture", home => home.picture(garden));
		reads!(read, "forecast", home => home.forecast("weather.home", None));
		reads!(read, "items", home => home.items("todo.shopping_list", None));
		reads!(read, "events", home => {
			home.events("calendar.family", None, None)
		});
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn acts_conform() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, HomeAssistant::ID, "home");
		ContractChecks::new(&scene.mock)
			.act(
				"home_assistant/act",
				false,
				|act, token| {
					let input = input(json!({
						"action": "light.toggle", "things": ["light.hall"],
						"rooms": ["Kitchen"], "data": {"transition": act},
					}));
					home.act(&receipts, input, token)
				},
				|act| {
					let state = house.state();
					let done = state
						.done
						.iter()
						.filter(|(_, data)| data["transition"] == act)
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
	let more = r#"watch=["things"] follow=["binary_sensor.front_door"]"#;
	with_scene(&HomeAssistantMock::new(), more, |scene| async move {
		let feed = scene.feed("things").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

#[beet::test]
async fn names_the_home() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		home.account.check().await?.xpect_eq(VendorAccountIdentity {
			id: Some("homeassistant.local:8123".into()),
			name: Some("Casa".into()),
		});
		OK
	})
	.await;
}

#[beet::test]
async fn lists_what_is_there() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		let ids = |things: Json| {
			things
				.as_array()
				.unwrap()
				.iter()
				.map(|thing| thing["id"].as_str().unwrap().to_string())
				.collect::<Vec<_>>()
		};
		get(&scene, "things?name=outdoor").await?.xpect_eq(json!([{
			"id": "sensor.outdoor_temperature", "name": "Outdoor temperature",
			"state": "21.5", "unit": "°C", "class": "temperature",
			"changed": "2026-05-01T03:04:05.123Z",
		}]));
		ids(get(&scene, "things?kind=light").await?).xpect_eq(vec![
			"light.kitchen",
			"light.hall",
			"light.attic",
		]);
		// by a room's name or its id, and nothing that is there no more
		for room in ["kitchen", "Kitchen"] {
			ids(get(&scene, &format!("things?room={room}")).await?)
				.xpect_eq(vec!["light.kitchen"]);
		}
		failed(
			scene
				.own::<HomeAssistantClient>()
				.await?
				.things(None, None, Some("cellar"))
				.await,
		)
		.kind
		.xpect_eq(ApiFailureKind::NotFound);
		get(&scene, "rooms").await?[1]["name"].xpect_eq(json!("Living room"));
		let player = get(&scene, "thing/media_player.tv").await?;
		player["attributes"].xpect_eq(json!({
			"friendly_name": "Television", "queue": [{}, {"title": "A"}],
		}));
		// one whole, with no key to its picture
		let camera = get(&scene, "thing/camera.garden").await?;
		camera["attributes"].xpect_eq(json!({"friendly_name": "Garden"}));
		OK
	})
	.await;
}

/// An administrator's request alone tells of rooms.
#[beet::test]
async fn needs_an_administrator_for_rooms() {
	let house = HomeAssistantMock::new();
	house.state().is_admin = false;
	with_scene(&house, "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let failure = failed(home.rooms().await);
		failure.kind.xpect_eq(ApiFailureKind::Unauthorized);
		failure.message.xpect_contains("may not do this");
		home.things(None, None, None).await?;
		OK
	})
	.await;
}

#[beet::test]
async fn tells_what_was() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		let path = "history/sensor.outdoor_temperature";
		get(
			&scene,
			&format!(
				"{path}?since=2026-04-30T22:30:00Z&until=2026-05-01T04:00:00Z"
			),
		)
		.await?
		.xpect_eq(json!([
			{"state": "19.0", "since": "2026-04-30T22:30:00.000Z"},
			// said twice over, and told once
			{"state": "20.0", "since": "2026-04-30T23:04:05.123Z"},
			{"state": "unavailable", "since": "2026-05-01T01:04:05.123Z"},
			{"state": "21.5", "since": "2026-05-01T02:04:05.123Z"},
		]));
		get(&scene, "history/light.gone").await?.xpect_eq(json!([]));
		get(&scene, &format!("{path}?since=yesterday"))
			.await
			.xpect_err();
		get(
			&scene,
			&format!(
				"{path}?since=2026-05-02T00:00:00Z&until=2026-05-01T00:00:00Z"
			),
		)
		.await
		.xpect_err();
		OK
	})
	.await;
}

#[beet::test]
async fn shows_a_picture() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let garden =
			ask(&scene, Request::get("home_assistant/picture/camera.garden"))
				.await?;
		garden.media_type().xpect_eq(MediaType::Jpeg);
		garden.bytes().xpect_eq(b"garden".as_slice());
		home.picture("image.floor_plan")
			.await?
			.bytes()
			.xpect_eq(b"plan".as_slice());
		failed(home.picture("camera.attic").await)
			.message
			.xpect_contains("the camera is off");
		failed(home.picture("camera.cellar").await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		failed(home.picture("light.hall").await)
			.kind
			.xpect_eq(ApiFailureKind::Invalid);
		OK
	})
	.await;
}

#[beet::test]
async fn tells_what_is_ahead() {
	with_scene(&HomeAssistantMock::new(), "", |scene| async move {
		// 1. the weather, in the units it is told in
		let weather = get(&scene, "forecast/weather.home").await?;
		weather["units"].xpect_eq(json!({
			"temperature_unit": "°C", "precipitation_unit": "mm",
			"wind_speed_unit": "km/h",
		}));
		weather["forecast"][0]["condition"].xpect_eq(json!("rainy"));
		let home = scene.own::<HomeAssistantClient>().await?;
		failed(home.forecast("weather.home", Some("hourly")).await)
			.message
			.xpect_contains("does not support");
		failed(home.forecast("weather.away", None).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		// 2. what is on
		get(&scene, "events/calendar.family")
			.await?
			.xpect_eq(json!([
				{"title": "Labor day", "start": "2026-05-01", "end": "2026-05-02"},
				{"id": "ev-1", "title": "Dinner", "description": "Bring wine",
					"place": "Nonna's", "start": "2026-05-01T19:00:00+02:00",
					"end": "2026-05-01T21:00:00+02:00"},
			]));
		failed(home.events("calendar.away", None, None).await)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		failed(home.events("calendar.broken", None, None).await)
			.message
			.xpect_contains("server is away");
		// 3. what is to do
		// one that says neither what it is nor whether it is done is to do
		get(&scene, "items/todo.shopping_list?done=false")
			.await?
			.xpect_eq(json!([
				{"id": "it-1", "title": "Milk", "is_done": false,
					"due": "2026-05-02"},
				{"id": "it-3", "title": "", "is_done": false},
			]));
		get(&scene, "items/todo.shopping_list?done=true").await?[0]["title"]
			.xpect_eq(json!("Bread"));
		OK
	})
	.await;
}

#[beet::test]
async fn acts_on_the_house() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		// 1. a thing and a room, answered as they are now
		let done = act(
			&scene,
			json!({
				"action": "light.turn_on", "rooms": ["Kitchen"],
				"data": {"brightness_pct": 40},
			}),
		)
		.await?;
		done["changed"][0]["id"].xpect_eq(json!("light.kitchen"));
		done["changed"][0]["state"].xpect_eq(json!("on"));
		done["answer"].xpect_eq(Json::Null);
		house.state().done.pop().unwrap().xpect_eq((
			"light.turn_on".into(),
			json!({"area_id": ["kitchen"], "brightness_pct": 40}),
		));
		// 2. told once, though it changed twice on the way
		let done = act(
			&scene,
			json!({"action": "lock.unlock", "things": ["lock.front_door"]}),
		)
		.await?;
		done["changed"].as_array().unwrap().len().xpect_eq(1);
		done["changed"][0]["state"].xpect_eq(json!("unlocked"));
		// 3. one that answers
		act(&scene, json!({"action": "script.good_night"}))
			.await?
			.xpect_eq(json!({
				"changed": [], "answer": {"lights_left_on": 2},
			}));
		OK
	})
	.await;
}

/// Home Assistant answers an act on what is not there as done, so it is looked
/// for first.
#[beet::test]
async fn acts_on_nothing_that_is_not_there() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, HomeAssistant::ID, "home");
		for (body, kind) in [
			(
				json!({"action": "light.turn_on", "things": ["light.gone"]}),
				ApiFailureKind::NotFound,
			),
			(
				json!({"action": "light.turn_on", "rooms": ["Cellar"]}),
				ApiFailureKind::NotFound,
			),
			// one it cannot reach, and one of another kind
			(
				json!({"action": "light.turn_on", "things": ["light.attic"]}),
				ApiFailureKind::Invalid,
			),
			(
				json!({
					"action": "light.turn_on", "things": ["lock.front_door"],
				}),
				ApiFailureKind::Invalid,
			),
			(json!({"action": "light.explode"}), ApiFailureKind::NotFound),
			(json!({"action": "light"}), ApiFailureKind::Invalid),
			// what would go unsaid to whoever consents
			(
				json!({
					"action": "light.turn_on", "data": {"entity_id": "all"},
				}),
				ApiFailureKind::Invalid,
			),
		] {
			// asked for by a token, it is refused as plainly
			let token = CallToken::new("again");
			failed(home.act(&receipts, input(body), token).await)
				.kind
				.xpect_eq(kind);
		}
		house.state().done.is_empty().xpect_true();
		// one that is there and fails may have been done in part
		let shed = json!({"action": "lock.unlock", "things": ["lock.shed"]});
		let failure =
			failed(home.act(&receipts, input(shed), CallToken::mint()).await);
		failure.kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
		failure.message.xpect_contains("jammed");
		house.state().done.len().xpect_eq(1);
		OK
	})
	.await;
}

/// A scene that names its actions lets no other be done, and lists no other.
#[beet::test]
async fn does_what_the_scene_lets_it() {
	let house = HomeAssistantMock::new();
	let more = r#"actions=["light", "scene.turn_on"]"#;
	with_scene(&house.clone(), more, |scene| async move {
		get(&scene, "actions")
			.await?
			.as_array()
			.unwrap()
			.iter()
			.map(|action| action["id"].as_str().unwrap().to_string())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["light.toggle", "light.turn_on", "scene.turn_on"]);
		act(
			&scene,
			json!({"action": "lock.unlock", "things": ["lock.front_door"]}),
		)
		.await
		.unwrap_err()
		.to_string()
		.xpect_contains("not among the `actions`");
		act(
			&scene,
			json!({"action": "scene.turn_on", "things": ["scene.evening"]}),
		)
		.await?;
		house.state().done.len().xpect_eq(1);
		OK
	})
	.await;
}

/// An agent is asked about each act apart, until the scene says which it may
/// do.
#[beet::test]
async fn consent_is_to_what_is_named() {
	for (more, is_each) in [("", true), (r#"actions=["light"]"#, false)] {
		with_scene(&HomeAssistantMock::new(), more, move |scene| async move {
			let verb = scene
				.world()
				.with_state::<Query<&Verb>, _>(|verbs| {
					verbs
						.iter()
						.find(|verb| verb.name() == "home_assistant/act")
						.cloned()
				})
				.await
				.unwrap();
			verb.labels()
				.contains(VerbLabel::Permanent)
				.xpect_eq(is_each);
			verb.labels().contains(VerbLabel::Shared).xpect_true();
			OK
		})
		.await;
	}
}

/// What Home Assistant would answer as done, and pass over, is refused.
#[beet::test]
async fn acts_on_nothing_it_would_pass_over() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, HomeAssistant::ID, "home");
		for body in [
			// a script is done to nothing it is handed
			json!({"action": "script.good_night", "things": ["light.hall"]}),
			json!({"action": "script.good_night", "rooms": ["Kitchen"]}),
			// a kind with no such action of its own, one out of reach, and
			// nothing at all
			json!({
				"action": "homeassistant.turn_off",
				"things": ["lock.front_door"],
			}),
			json!({
				"action": "homeassistant.turn_off", "things": ["light.attic"],
			}),
			json!({"action": "homeassistant.turn_off"}),
			// one out of reach, by another domain's action
			json!({
				"action": "bond.start_increasing_brightness",
				"things": ["light.attic"],
			}),
			// rooms with nothing in them it is done to
			json!({"action": "light.turn_on", "rooms": ["salotto_1"]}),
			json!({"action": "lock.unlock", "rooms": ["Kitchen"]}),
		] {
			failed(home.act(&receipts, input(body), CallToken::mint()).await)
				.kind
				.xpect_eq(ApiFailureKind::Invalid);
		}
		house.state().done.is_empty().xpect_true();
		OK
	})
	.await;
}

/// A refusal after some of it was done is not one that nothing happened.
#[beet::test]
async fn owns_that_some_may_be_done() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, HomeAssistant::ID, "home");
		let ask = async |body: Json| {
			failed(home.act(&receipts, input(body), CallToken::mint()).await)
				.kind
		};
		ask(json!({
			"action": "lock.unlock",
			"things": ["lock.front_door", "lock.safe"],
		}))
		.await
		.xpect_eq(ApiFailureKind::OutcomeUnknown);
		house.state().find("lock.front_door").unwrap()["state"]
			.clone()
			.xpect_eq(json!("unlocked"));
		// a group is several things, however it is named
		ask(json!({"action": "lock.unlock", "things": ["group.locks"]}))
			.await
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		for script in ["script.half_done", "script.half_allowed"] {
			ask(json!({"action": script}))
				.await
				.xpect_eq(ApiFailureKind::OutcomeUnknown);
		}
		// one thing alone, refused, was not done
		ask(json!({"action": "lock.unlock", "things": ["lock.safe"]}))
			.await
			.xpect_eq(ApiFailureKind::Invalid);
		OK
	})
	.await;
}

#[beet::test]
async fn shows_what_it_would_do() {
	let house = HomeAssistantMock::new();
	with_scene(&house.clone(), "", |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<HomeAssistantClient>>, _>(
				|query| query.iter().next(),
			)
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let describe = async |body: Json| {
			tag.call_detached(
				HomeAssistantAct::describe.into_action(),
				Request::post("act").with_json_body(&body)?,
			)
			.await
		};
		describe(json!({
			"action": "light.turn_on", "things": ["light.kitchen"],
			"rooms": ["salotto_1"], "data": {"brightness_pct": 40},
		}))
		.await?
		.xpect_eq(
			"`light.turn_on` on \"Kitchen \\\"big\\\" light\" \
			 (`light.kitchen`), everything it can be in \"Living room\", with \
			 {\"brightness_pct\":40}, in the home `home`",
		);
		describe(json!({"action": "script.good_night"}))
			.await?
			.xpect_eq("`script.good_night`, in the home `home`");
		// nobody is asked about what would fail
		describe(json!({
			"action": "light.turn_on", "things": ["light.gone"],
		}))
		.await
		.xpect_err();
		house.state().done.is_empty().xpect_true();
		OK
	})
	.await;
}

/// What it was then is told, whatever it has become since.
#[beet::test]
async fn follows_what_it_is_told_to() {
	let house = HomeAssistantMock::new();
	let more = r#"watch=["things"] follow=["binary_sensor.front_door"]"#;
	with_scene(&house.clone(), more, |scene| async move {
		let home = scene.own::<HomeAssistantClient>().await?;
		let follow = crate::feed::HomeFollow {
			client: home,
			things: vec![HomeAssistantMock::DOOR.into()],
		};
		let feed = follow.feed();
		let told = |poll| match poll {
			ChangePoll::Changes { changes, .. } => changes,
			_ => panic!("a listing never expires"),
		};
		let start =
			ChangeCursor::new((HomeAssistantMock::THEN + 1).to_string());
		told(feed.poll(start.clone()).await?).len().xpect_eq(0);
		house.use_door();
		house.state().set("light.hall", "off");
		let changes = told(feed.poll(start).await?);
		changes.len().xpect_eq(1);
		changes[0].event.clone().xpect_eq(ChangeEvent::Changed {
			item: HomeAssistantMock::DOOR.into(),
		});
		changes[0]
			.body
			.clone()
			.xpect_eq(crate::feed::HomeFollow::body("on"));
		OK
	})
	.await;
}
