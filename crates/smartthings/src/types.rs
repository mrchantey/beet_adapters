//! What a home holds, as SmartThings tells of it.
//!
//! The shapes are by
//! [Query and List Devices](https://developer.smartthings.com/docs/service-integrations/query-and-list-devices)
//! and, where no page has one, by the vendor's own
//! [`@smartthings/core-sdk` 9.0.1](https://www.npmjs.com/package/@smartthings/core-sdk/v/9.0.1),
//! cited by its file.
use beet::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// A thing in the home, what SmartThings calls a device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThing {
	pub id: SmolStr,
	/// What its owner calls it.
	pub name: SmolStr,
	/// What sort of thing it is, ie `Light` or `SmartLock`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub kind: Option<SmolStr>,
	/// The id of its room.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub room: Option<SmolStr>,
	/// Whether SmartThings can reach it: `ONLINE`, `UNHEALTHY` where it has
	/// said nothing for too long, `OFFLINE`
	/// ([Check Your Device's Health](https://developer.smartthings.com/docs/devices/health)),
	/// or `UNKNOWN`, by `DeviceHealthState` of `endpoint/devices.d.ts`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub health: Option<SmolStr>,
	/// What it is now in the one respect asked for, by its part and then by
	/// attribute.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub state: BTreeMap<SmolStr, SmartThingAttributes>,
}

/// A thing and everything told of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingDetails {
	#[serde(flatten)]
	pub thing: SmartThing,
	/// Its parts, `main` being the thing itself, ie an outlet of a power
	/// strip. Each holds what it can do, ie `switch`, and how it is in that.
	pub parts: BTreeMap<SmolStr, BTreeMap<SmolStr, SmartThingAttributes>>,
}

/// How a thing is in one respect, by attribute. One it has never told of is
/// left out.
pub type SmartThingAttributes = BTreeMap<SmolStr, SmartThingState>;

/// What one attribute of a thing is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingState {
	pub value: Json,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub unit: Option<SmolStr>,
	/// More of it, ie by which code a lock was opened.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub data: Option<Json>,
	/// When it was last told.
	#[serde(
		default,
		skip_serializing_if = "Option::is_none",
		with = "timestamp_iso8601::option"
	)]
	pub since: Option<Timestamp>,
}

/// A room of the home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartThingsRoom {
	pub id: SmolStr,
	pub name: SmolStr,
}

/// A routine its owner runs by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartThingsScene {
	pub id: SmolStr,
	pub name: SmolStr,
}

/// What a thing that has it can be told and tells, ie `switchLevel`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingsCapability {
	pub id: SmolStr,
	/// `live`, or `proposed`, `deprecated` or `dead`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status: Option<SmolStr>,
	/// What it can be told.
	pub commands: Vec<SmartThingsCommandKind>,
	/// What each of its attributes may be, as a JSON schema.
	pub attributes: BTreeMap<SmolStr, Json>,
}

/// One thing a capability can be told.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingsCommandKind {
	/// As `smartthings/act` takes it, ie `switchLevel.setLevel`.
	pub command: SmolStr,
	/// In the order they are given.
	pub arguments: Vec<SmartThingsArgument>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingsArgument {
	pub name: SmolStr,
	pub is_required: bool,
	/// What it may be, as a JSON schema.
	pub schema: Json,
}

/// What a thing told, the latest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingsHistory {
	pub events: Vec<SmartThingEvent>,
	/// What to give as `before` for those before these, none where there are
	/// no more, though an answer after may still be empty.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub next: Option<SmolStr>,
}

/// One thing told by a thing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingEvent {
	#[serde(with = "timestamp_iso8601")]
	pub time: Timestamp,
	pub part: SmolStr,
	/// The attribute, ie `lock.lock`.
	pub attribute: SmolStr,
	pub value: Json,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub unit: Option<SmolStr>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub data: Option<Json>,
	/// The same in words.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub text: Option<String>,
}

/// What came of acting on a thing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartThingsActed {
	/// The thing, as it was when it was told.
	pub thing: SmartThing,
	/// What became of each command, in order: `ACCEPTED` is taken and not yet
	/// done
	/// ([Control Devices](https://developer.smartthings.com/docs/service-integrations/control-devices)).
	pub commands: Vec<SmolStr>,
}

/// What names a thing, a home and all else here: a uuid.
pub(crate) struct SmartThingsId;

impl SmartThingsId {
	pub fn is_valid(id: &str) -> bool {
		const DASHES: [usize; 4] = [8, 13, 18, 23];
		id.len() == 36
			&& id.char_indices().all(|(index, char)| {
				match DASHES.contains(&index) {
					true => char == '-',
					false => char.is_ascii_hexdigit(),
				}
			})
	}
}

/// What is told to nobody who only asked how a thing is: how to see or hear a
/// home, to join its network or to open its locks, by the attributes of
/// [Production Capabilities](https://developer.smartthings.com/docs/devices/capabilities/capabilities-reference).
pub(crate) struct Withheld;

impl Withheld {
	/// Those holding the address of a picture, a recording or a call, or a
	/// key.
	const CAPABILITIES: [&'static str; 13] = [
		"audioCapture",
		"audioStream",
		"bufferedVideoCapture",
		"endToEndEncryption",
		"imageCapture",
		"lockAliro",
		"lockCodes",
		"threadNetwork",
		"videoCapture",
		"videoCapture2",
		"videoClips",
		"videoStream",
		"webrtc",
	];

	pub fn is(capability: &str, attribute: &str) -> bool {
		let name = attribute.to_ascii_lowercase();
		Self::CAPABILITIES.contains(&capability)
			|| ["key", "image", "url", "uri"]
				.iter()
				.any(|end| name.ends_with(end))
			|| ["password", "passcode", "secret", "token"]
				.iter()
				.any(|word| name.contains(word))
	}

	/// The `data` beside a value, without what is withheld, ie the picture of
	/// what a camera saw.
	pub fn data(capability: &str, data: Option<Json>) -> Option<Json> {
		match data? {
			Json::Object(mut fields) => {
				fields.retain(|name, _| !Self::is(capability, name));
				(!fields.is_empty()).then_some(Json::Object(fields))
			}
			other => Some(other),
		}
	}
}

/// A device, by `Device` of `endpoint/devices.d.ts`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDevice {
	pub device_id: SmolStr,
	/// Its type, where its owner's name for it is `label`.
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	label: Option<SmolStr>,
	#[serde(default)]
	pub location_id: Option<SmolStr>,
	#[serde(default)]
	pub room_id: Option<SmolStr>,
	#[serde(default)]
	pub components: Vec<WireComponent>,
	#[serde(default)]
	health_state: Option<WireHealth>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireComponent {
	pub id: SmolStr,
	#[serde(default)]
	pub capabilities: Vec<WireDeviceCapability>,
	#[serde(default)]
	categories: Vec<WireCategory>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDeviceCapability {
	pub id: SmolStr,
	/// Present where it is asked for.
	#[serde(default)]
	pub status: BTreeMap<SmolStr, WireAttribute>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCategory {
	name: SmolStr,
	/// `manufacturer`, or `user` for one its owner chose.
	#[serde(default)]
	category_type: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireHealth {
	state: SmolStr,
}

/// An attribute, whose value is null where it was never told.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireAttribute {
	pub value: Json,
	pub unit: Option<SmolStr>,
	pub data: Option<Json>,
	#[serde(with = "timestamp_iso8601::option")]
	pub timestamp: Option<Timestamp>,
}

impl WireDevice {
	pub fn component(&self, id: &str) -> Option<&WireComponent> {
		self.components.iter().find(|component| component.id == id)
	}

	/// The category its owner chose for it, else its maker's.
	fn kind(&self) -> Option<SmolStr> {
		let categories = &self.component("main")?.categories;
		categories
			.iter()
			.find(|category| category.category_type.as_deref() == Some("user"))
			.or_else(|| categories.first())
			.map(|category| category.name.clone())
	}

	/// How it is in `capability`, by the parts that have it.
	pub fn state(
		&self,
		capability: &str,
	) -> BTreeMap<SmolStr, SmartThingAttributes> {
		self.components
			.iter()
			.filter_map(|component| {
				let held = component
					.capabilities
					.iter()
					.find(|held| held.id == capability)?;
				Some((component.id.clone(), held.attributes()))
			})
			.collect()
	}
}

impl WireDeviceCapability {
	fn attributes(&self) -> SmartThingAttributes {
		self.status
			.iter()
			.filter(|(name, held)| {
				!held.value.is_null() && !Withheld::is(&self.id, name)
			})
			.map(|(name, held)| {
				(name.clone(), SmartThingState {
					value: held.value.clone(),
					unit: held.unit.clone(),
					data: Withheld::data(&self.id, held.data.clone()),
					since: held.timestamp,
				})
			})
			.collect()
	}
}

impl From<&WireDevice> for SmartThing {
	fn from(wire: &WireDevice) -> Self {
		Self {
			id: wire.device_id.clone(),
			name: [&wire.label, &wire.name]
				.into_iter()
				.flatten()
				.find(|name| !name.trim().is_empty())
				.unwrap_or(&wire.device_id)
				.clone(),
			kind: wire.kind(),
			room: wire.room_id.clone(),
			health: wire
				.health_state
				.as_ref()
				.map(|health| health.state.clone()),
			state: default(),
		}
	}
}

impl From<WireDevice> for SmartThingDetails {
	fn from(wire: WireDevice) -> Self {
		Self {
			thing: (&wire).into(),
			parts: wire
				.components
				.iter()
				.map(|component| {
					let held = component
						.capabilities
						.iter()
						.map(|held| (held.id.clone(), held.attributes()))
						.collect();
					(component.id.clone(), held)
				})
				.collect(),
		}
	}
}

/// By `Room` of `endpoint/rooms.d.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireRoom {
	room_id: SmolStr,
	#[serde(default)]
	name: Option<SmolStr>,
}

impl From<WireRoom> for SmartThingsRoom {
	fn from(wire: WireRoom) -> Self {
		Self {
			name: wire.name.unwrap_or_else(|| wire.room_id.clone()),
			id: wire.room_id,
		}
	}
}

/// By `SceneSummary` of `endpoint/scenes.d.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireScene {
	scene_id: SmolStr,
	#[serde(default)]
	scene_name: Option<SmolStr>,
}

impl From<WireScene> for SmartThingsScene {
	fn from(wire: WireScene) -> Self {
		Self {
			name: wire.scene_name.unwrap_or_else(|| wire.scene_id.clone()),
			id: wire.scene_id,
		}
	}
}

/// By `Capability` of `endpoint/capabilities.d.ts`.
#[derive(Deserialize)]
pub(crate) struct WireCapability {
	#[serde(default)]
	status: Option<SmolStr>,
	#[serde(default)]
	attributes: BTreeMap<SmolStr, Json>,
	#[serde(default)]
	commands: BTreeMap<SmolStr, WireCommandKind>,
}

#[derive(Deserialize)]
struct WireCommandKind {
	#[serde(default)]
	arguments: Vec<WireArgument>,
}

#[derive(Deserialize)]
struct WireArgument {
	name: SmolStr,
	#[serde(default)]
	optional: bool,
	#[serde(default)]
	schema: Json,
}

impl WireCapability {
	pub fn into_capability(self, id: SmolStr) -> SmartThingsCapability {
		SmartThingsCapability {
			status: self.status,
			commands: self
				.commands
				.into_iter()
				.map(|(name, command)| SmartThingsCommandKind {
					command: format!("{id}.{name}").into(),
					arguments: command
						.arguments
						.into_iter()
						.map(|argument| SmartThingsArgument {
							name: argument.name,
							is_required: !argument.optional,
							schema: argument.schema,
						})
						.collect(),
				})
				.collect(),
			attributes: self
				.attributes
				.into_iter()
				.map(|(name, mut attribute)| {
					let schema = attribute
						.pointer_mut("/schema/properties/value")
						.map(Json::take)
						.unwrap_or_default();
					(name, schema)
				})
				.collect(),
			id,
		}
	}
}

/// By `DeviceActivity` of `endpoint/history.d.ts`.
#[derive(Deserialize)]
pub(crate) struct WireActivity {
	component: SmolStr,
	capability: SmolStr,
	attribute: SmolStr,
	#[serde(default)]
	value: Json,
	#[serde(default)]
	unit: Option<SmolStr>,
	#[serde(default)]
	data: Option<Json>,
	#[serde(default)]
	text: Option<String>,
	/// In milliseconds.
	pub epoch: i64,
	/// Tells apart two of one time.
	pub hash: i64,
}

impl WireActivity {
	/// `None` where it is [`Withheld`].
	pub fn into_event(self) -> Option<SmartThingEvent> {
		if Withheld::is(&self.capability, &self.attribute) {
			return None;
		}
		let data = Withheld::data(&self.capability, self.data);
		SmartThingEvent {
			time: Timestamp::from_millis(self.epoch),
			part: self.component,
			attribute: format!("{}.{}", self.capability, self.attribute).into(),
			value: self.value,
			unit: self.unit,
			data,
			text: self.text,
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// A history tells a picture's address no more than a thing does.
	#[beet::test]
	fn tells_no_address_in_a_history() {
		let event = serde_json::from_value::<WireActivity>(json!({
			"component": "main", "capability": "cameraEvent",
			"attribute": "event", "value": "person",
			"data": {"imageUrl": "https://cam.example/i", "zone": "porch"},
			"epoch": 1, "hash": 2,
		}))
		.unwrap()
		.into_event()
		.unwrap();
		event.data.xpect_eq(Some(json!({"zone": "porch"})));
	}

	#[beet::test]
	fn knows_an_id() {
		SmartThingsId::is_valid("e16098f0-08bd-4ecb-aecb-9f30902bb618")
			.xpect_true();
		for id in [
			"",
			"kitchen",
			"e16098f0-08bd-4ecb-aecb-9f30902bb61",
			"e16098f0/08bd-4ecb-aecb-9f30902bb618",
			"e16098f0-08bd-4ecb-aecb-9f30902bb6.8",
		] {
			SmartThingsId::is_valid(id).xpect_false();
		}
	}

	/// One never told is left out, and one that opens the home or shows it is
	/// told to nobody.
	#[beet::test]
	fn tells_what_was_told_alone() {
		let details = serde_json::from_value::<WireDevice>(json!({
			"deviceId": "c3ebc842-7a47-47f1-bb97-4ebb8ef534c0",
			"name": "Acme Doorbell", "label": "",
			"components": [{
				"id": "main",
				"categories": [
					{"name": "Doorbell", "categoryType": "manufacturer"},
					{"name": "Camera", "categoryType": "user"},
				],
				"capabilities": [
					{"id": "battery", "version": 1, "status": {
						"battery": {"value": 80, "unit": "%",
							"timestamp": "2026-04-28T18:48:24.934Z"},
						"type": {"value": null},
					}},
					{"id": "cameraEvent", "version": 1, "status": {
						"event": {"value": "person",
							"data": {"imageUrl": "https://cam.example/i"}},
					}},
					{"id": "vehicleInformation", "version": 1, "status": {
						"vehicleImage": {"value": "https://cam.example/v"},
					}},
					{"id": "endToEndEncryption", "version": 1, "status": {
						"encryptedKek": {"value": {"kek": "k3y"}},
					}},
					{"id": "videoStream", "version": 1, "status": {
						"stream": {"value": {"uri": "https://cam.example/s"}},
					}},
					{"id": "acme.pairing", "version": 1, "status": {
						"pairingToken": {"value": "k3y"},
						"wifiKey": {"value": "k3y"},
						"pairing": {"value": "done"},
					}},
				],
			}],
		}))
		.unwrap()
		.xmap(SmartThingDetails::from);
		serde_json::to_value(details).unwrap().xpect_eq(json!({
			"id": "c3ebc842-7a47-47f1-bb97-4ebb8ef534c0",
			"name": "Acme Doorbell", "kind": "Camera",
			"parts": {"main": {
				"battery": {"battery": {"value": 80, "unit": "%",
					"since": "2026-04-28T18:48:24.934Z"}},
				"cameraEvent": {"event": {"value": "person"}},
				"vehicleInformation": {},
				"endToEndEncryption": {},
				"videoStream": {},
				"acme.pairing": {"pairing": {"value": "done"}},
			}},
		}));
	}
}
