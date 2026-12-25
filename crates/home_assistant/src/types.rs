//! What Home Assistant answers, and what is told of it here.
use beet::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;

/// One thing of a home, ie a light, a door's sensor or the forecast: what Home
/// Assistant calls an entity.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeThing {
	/// Its kind and its name, ie `light.kitchen`.
	pub id: SmolStr,
	pub name: SmolStr,
	/// What it is now, ie `on` or `21.5`. `unavailable` where it cannot be
	/// reached and `unknown` where it has not said.
	pub state: SmolStr,
	/// What `state` is counted in, ie `°C`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub unit: Option<SmolStr>,
	/// What more there is to say of its kind, ie `door` of a sensor.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub class: Option<SmolStr>,
	/// Since when it has been so.
	#[serde(with = "timestamp_iso8601")]
	pub changed: Timestamp,
}

/// A thing and everything told of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeThingDetails {
	#[serde(flatten)]
	pub thing: HomeThing,
	/// Its own, by its kind, ie the `brightness` of a light. None that opens
	/// what it is of to whoever holds it.
	pub attributes: Map<String, Json>,
}

/// A room of a home, what Home Assistant calls an area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeRoom {
	pub id: SmolStr,
	pub name: SmolStr,
	/// The id of each thing in it, those hidden or turned off in Home Assistant
	/// too.
	pub things: Vec<SmolStr>,
}

/// Something a home can be asked to do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeAction {
	/// Its kind and its name, ie `light.turn_on`.
	pub id: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub name: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
	/// Whether it is done to things or rooms.
	pub has_target: bool,
	/// The kinds of thing it can be done to, any where none is named.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub kinds: Vec<SmolStr>,
	/// Whether it answers something beside what changed.
	pub answers: bool,
	/// What its `data` may hold.
	pub fields: Vec<HomeActionField>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeActionField {
	pub name: SmolStr,
	pub is_required: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub example: Option<Json>,
	/// What it may be, in Home Assistant's own words.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub selector: Option<Json>,
}

/// What came of an act.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeActed {
	/// Each thing whose state or attributes it had changed by the time it was
	/// over. A device that is slow to say so is not among them.
	pub changed: Vec<HomeThing>,
	/// What the action answers of its own.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub answer: Option<Json>,
}

/// What a thing was, from a time until the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HomeMoment {
	pub state: SmolStr,
	#[serde(with = "timestamp_iso8601")]
	pub since: Timestamp,
}

/// What a weather service expects, in the units it is in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeForecast {
	/// Each unit the thing names, ie `temperature_unit`.
	pub units: Map<String, Json>,
	/// Each `datetime` with its `condition`, `temperature` and what else the
	/// service tells.
	pub forecast: Vec<Json>,
}

/// An event of a calendar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeEvent {
	/// Its id, where its calendar gives one.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub id: Option<SmolStr>,
	pub title: String,
	/// A day where it is all day, ie `2026-05-01`, else a time.
	pub start: SmolStr,
	pub end: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub place: Option<String>,
}

/// Something on a list to be done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeItem {
	/// Its id, where its list gives one.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub id: Option<SmolStr>,
	pub title: String,
	pub is_done: bool,
	/// A day or a time.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub due: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
}

/// The name of a thing or of an action, `<kind>.<name>`.
pub(crate) struct HomeId;

impl HomeId {
	/// By `VALID_ENTITY_ID` of `homeassistant/core.py`, an action's being the
	/// same.
	pub fn is_valid(id: &str) -> bool {
		id.split_once('.').is_some_and(|(kind, name)| {
			Self::is_kind(kind) && Self::is_slug(name)
		})
	}

	/// By `VALID_DOMAIN` of the same.
	pub fn is_kind(kind: &str) -> bool {
		Self::is_slug(kind) && !kind.contains("__")
	}

	/// The kind of thing `id` is of, ie `light`.
	pub fn kind(id: &str) -> &str {
		id.split_once('.').map_or(id, |(kind, _)| kind)
	}

	fn is_slug(text: &str) -> bool {
		!text.is_empty()
			&& !text.starts_with('_')
			&& !text.ends_with('_')
			&& text.chars().all(|char| {
				char.is_ascii_lowercase()
					|| char.is_ascii_digit()
					|| char == '_'
			})
	}
}

/// By `State.as_dict` of `homeassistant/core.py`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireState {
	pub entity_id: SmolStr,
	pub state: SmolStr,
	#[serde(default)]
	pub attributes: Map<String, Json>,
	#[serde(with = "timestamp_iso8601")]
	pub last_changed: Timestamp,
}

impl WireState {
	fn text(&self, name: &str) -> Option<SmolStr> {
		self.attributes
			.get(name)?
			.as_str()
			.filter(|text| !text.is_empty())
			.map(SmolStr::new)
	}
}

/// Strips what lets whoever holds it see a camera or a player: each
/// `access_token` and each address carrying a key, by
/// `homeassistant/components/{camera,image,media_player}`, at any depth.
pub(crate) struct Keyless;

impl Keyless {
	pub fn map(map: Map<String, Json>) -> Map<String, Json> {
		map.into_iter()
			.filter(|(name, _)| name != "access_token")
			.filter_map(|(name, value)| Some((name, Self::value(value)?)))
			.collect()
	}

	/// `None` where the whole of it is a key.
	fn value(value: Json) -> Option<Json> {
		match value {
			Json::String(text) if Self::holds_key(&text) => None,
			Json::Array(list) => Some(Json::Array(
				list.into_iter().filter_map(Self::value).collect(),
			)),
			Json::Object(map) => Some(Json::Object(Self::map(map))),
			other => Some(other),
		}
	}

	/// Whether a query of `text` has a `token`, or the `authSig` of a signed
	/// path.
	fn holds_key(text: &str) -> bool {
		text.split(['?', '&']).skip(1).any(|param| {
			param.split_once('=').is_some_and(|(name, _)| {
				let name = name.to_ascii_lowercase();
				name.contains("token") || name == "authsig"
			})
		})
	}
}

impl From<&WireState> for HomeThing {
	fn from(wire: &WireState) -> Self {
		Self {
			id: wire.entity_id.clone(),
			// by <https://www.home-assistant.io/docs/configuration/state_object/>
			name: wire.text("friendly_name").unwrap_or_else(|| {
				wire.entity_id
					.split_once('.')
					.map_or(wire.entity_id.as_str(), |(_, name)| name)
					.replace('_', " ")
					.into()
			}),
			state: wire.state.clone(),
			unit: wire.text("unit_of_measurement"),
			class: wire.text("device_class"),
			changed: wire.last_changed,
		}
	}
}

impl From<WireState> for HomeThingDetails {
	fn from(wire: WireState) -> Self {
		Self {
			thing: (&wire).into(),
			attributes: Keyless::map(wire.attributes),
		}
	}
}

/// By `APIServicesView` of `homeassistant/components/api/__init__.py`.
#[derive(Deserialize)]
pub(crate) struct WireDomain {
	pub domain: SmolStr,
	#[serde(default)]
	pub services: Map<String, Json>,
}

/// By `async_get_all_descriptions` of `homeassistant/helpers/service.py`.
#[derive(Deserialize)]
struct WireService {
	#[serde(default)]
	name: Option<String>,
	#[serde(default)]
	description: Option<String>,
	#[serde(default)]
	fields: Option<Map<String, Json>>,
	/// Present and `null` where it is done to anything.
	#[serde(default, deserialize_with = "present")]
	target: Option<Json>,
	/// Absent where it answers nothing.
	#[serde(default, deserialize_with = "present")]
	response: Option<Json>,
}

/// Whatever is there, a `null` too, which an `Option` alone reads as absent.
fn present<'de, D: serde::Deserializer<'de>>(
	deserializer: D,
) -> core::result::Result<Option<Json>, D::Error> {
	Json::deserialize(deserializer).map(Some)
}

/// By `TargetSelector.CONFIG_SCHEMA` of `homeassistant/helpers/selector.py`: a
/// thing is of any one of these.
#[derive(Deserialize)]
struct WireEntityFilter {
	#[serde(default)]
	domain: Vec<SmolStr>,
}

impl WireService {
	/// The kinds its target is of, none where any is.
	fn kinds(&self) -> Vec<SmolStr> {
		let filters = self
			.target
			.as_ref()
			.and_then(|target| target.get("entity"))
			.and_then(|filters| {
				Vec::<WireEntityFilter>::deserialize(filters).ok()
			})
			.unwrap_or_default();
		match filters.iter().any(|filter| filter.domain.is_empty()) {
			true => Vec::new(),
			false => filters
				.into_iter()
				.flat_map(|filter| filter.domain)
				.collect(),
		}
	}
}

impl WireDomain {
	pub fn into_actions(self) -> Result<Vec<HomeAction>> {
		let kind = self.domain;
		self.services
			.into_iter()
			.map(|(name, service)| {
				let service = serde_json::from_value::<WireService>(service)?;
				let kinds = service.kinds();
				let mut fields = Vec::new();
				HomeActionField::collect(
					service.fields.unwrap_or_default(),
					&mut fields,
				);
				HomeAction {
					id: format!("{kind}.{name}").into(),
					kinds,
					name: service.name,
					description: service.description,
					has_target: service.target.is_some(),
					answers: service.response.is_some(),
					fields,
				}
				.xok()
			})
			.collect()
	}
}

impl HomeActionField {
	/// Every field of `wire`, those a form shows folded away among them.
	fn collect(wire: Map<String, Json>, fields: &mut Vec<Self>) {
		for (name, mut field) in wire {
			if let Some(Json::Object(within)) =
				field.get_mut("fields").map(Json::take)
			{
				Self::collect(within, fields);
				continue;
			}
			let mut take = |name: &str| {
				field
					.get_mut(name)
					.map(Json::take)
					.filter(|value| !value.is_null())
			};
			fields.push(Self {
				name: name.into(),
				is_required: take("required") == Some(true.into()),
				description: take("description")
					.and_then(|text| text.as_str().map(ToString::to_string)),
				example: take("example"),
				selector: take("selector"),
			});
		}
	}
}

/// By `HistoryPeriodView` of `homeassistant/components/history/__init__.py`,
/// asked for its least.
#[derive(Deserialize)]
pub(crate) struct WireMoment {
	pub state: SmolStr,
	#[serde(with = "timestamp_iso8601")]
	pub last_changed: Timestamp,
}

/// By `CalendarEvent` of `homeassistant/components/calendar/__init__.py`.
#[derive(Deserialize)]
pub(crate) struct WireEvent {
	start: WireEventTime,
	end: WireEventTime,
	summary: String,
	#[serde(default)]
	description: Option<String>,
	#[serde(default)]
	location: Option<String>,
	#[serde(default)]
	uid: Option<SmolStr>,
}

#[derive(Deserialize)]
enum WireEventTime {
	#[serde(rename = "date")]
	Day(SmolStr),
	#[serde(rename = "dateTime")]
	Time(SmolStr),
}

impl From<WireEvent> for HomeEvent {
	fn from(wire: WireEvent) -> Self {
		let when = |time| match time {
			WireEventTime::Day(time) | WireEventTime::Time(time) => time,
		};
		Self {
			id: wire.uid,
			title: wire.summary,
			start: when(wire.start),
			end: when(wire.end),
			description: wire.description.filter(|text| !text.is_empty()),
			place: wire.location.filter(|text| !text.is_empty()),
		}
	}
}

/// By `_async_get_todo_items` of
/// `homeassistant/components/todo/services.py`.
#[derive(Deserialize)]
pub(crate) struct WireItem {
	/// Left out where its list names none.
	#[serde(default)]
	summary: String,
	#[serde(default)]
	uid: Option<SmolStr>,
	#[serde(default)]
	status: Option<SmolStr>,
	#[serde(default)]
	due: Option<SmolStr>,
	#[serde(default)]
	description: Option<String>,
}

impl From<WireItem> for HomeItem {
	fn from(wire: WireItem) -> Self {
		Self {
			id: wire.uid,
			title: wire.summary,
			is_done: wire.status.as_deref() == Some("completed"),
			due: wire.due,
			description: wire.description,
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn knows_an_id() {
		for id in ["light.kitchen", "sensor.co2_1", "light.kitchen__left"] {
			HomeId::is_valid(id).xpect_true();
		}
		for id in [
			"",
			"light",
			"light.",
			".kitchen",
			"Light.kitchen",
			"all",
			"light.a.b",
			"my__light.a",
			"light._a",
			"light.a_",
			"light.a/b",
		] {
			HomeId::is_valid(id).xpect_false();
		}
	}

	/// A camera's own key is told to nobody who only asked how it is.
	#[beet::test]
	fn tells_no_key() {
		let thing = serde_json::from_value::<WireState>(json!({
			"entity_id": "camera.front_door", "state": "idle",
			"attributes": {
				"access_token": "k3y", "brand": "Acme",
				"entity_picture":
					"/api/camera_proxy/camera.front_door?token=k3y",
				"entity_picture_local":
					"/api/media_player_proxy/media_player.tv?cache=1&token=k3y",
			},
			"last_changed": "2026-05-01T03:04:05.123456+00:00",
			"last_reported": "2026-05-01T03:04:05.123456+00:00",
			"last_updated": "2026-05-01T03:04:05.123456+00:00",
			"context": {"id": "01", "parent_id": null, "user_id": null},
		}))
		.unwrap()
		.xmap(HomeThingDetails::from);
		serde_json::to_value(thing).unwrap().xpect_eq(json!({
			"id": "camera.front_door", "name": "front door", "state": "idle",
			"changed": "2026-05-01T03:04:05.123Z",
			"attributes": {"brand": "Acme"},
		}));
	}

	/// As `homeassistant/components/light/services.yaml` and a script of its
	/// owner's have them.
	#[beet::test]
	fn reads_an_action() {
		let actions = serde_json::from_value::<WireDomain>(json!({
			"domain": "light",
			"services": {
				"turn_on": {
					"target": {"entity": [{"domain": ["light"]}]},
					"fields": {
						"brightness_pct": {"selector": {"number": {"max": 100}}},
						"advanced_fields": {"collapsed": true, "fields": {
							"flash": {"required": true, "example": "short"},
						}},
					},
				},
				"reset": {"target": null, "fields": null},
				"list": {
					"name": "List", "description": "Every one",
					"fields": {}, "response": {"optional": false},
				},
			},
		}))
		.unwrap()
		.into_actions()
		.unwrap();
		let find =
			|id: &str| actions.iter().find(|action| action.id == id).unwrap();
		let on = find("light.turn_on");
		on.has_target.xpect_true();
		on.kinds.clone().xpect_eq(vec![SmolStr::from("light")]);
		on.answers.xpect_false();
		let mut names = on
			.fields
			.iter()
			.map(|field| (field.name.as_str(), field.is_required))
			.collect::<Vec<_>>();
		names.sort();
		names.xpect_eq(vec![("brightness_pct", false), ("flash", true)]);
		let reset = find("light.reset");
		reset.has_target.xpect_true();
		reset.kinds.is_empty().xpect_true();
		let list = find("light.list");
		list.has_target.xpect_false();
		list.answers.xpect_true();
	}
}
