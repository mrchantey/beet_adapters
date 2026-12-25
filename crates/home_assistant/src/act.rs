//! Acting on a home.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;
use serde_json::json;

/// What [`HomeAssistantAct`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomeAssistantActInput {
	/// What to do, as `home_assistant/actions` lists it, ie `light.turn_on`.
	pub action: SmolStr,
	/// The id of each thing to do it to.
	#[serde(default)]
	pub things: Vec<SmolStr>,
	/// The id or name of each room to do it to everything in that it can be
	/// done to. Takes an administrator's token.
	#[serde(default)]
	pub rooms: Vec<SmolStr>,
	/// How to do it, ie `{"brightness_pct": 40}`.
	#[serde(default)]
	pub data: Map<String, Json>,
	/// Names this act, so asking again does it once. Minted where left out.
	#[serde(default, skip_serializing)]
	pub token: Option<SmolStr>,
}

/// An act that can be sent: its action, things and rooms are all there.
struct ReadyAct {
	action: HomeAction,
	things: Vec<HomeThing>,
	rooms: Vec<HomeRoom>,
	data: Map<String, Json>,
}

impl HomeAssistantActInput {
	/// What names a target, by `ENTITY_SERVICE_FIELDS` of
	/// `homeassistant/helpers/config_validation.py`.
	const TARGETS: [&'static str; 5] =
		["entity_id", "device_id", "area_id", "floor_id", "label_id"];

	/// Look for everything it names, since Home Assistant answers an act on a
	/// thing that is not there, that is of another kind or that it cannot reach
	/// as done (`_resolve_entity_service_call_entities` of
	/// `homeassistant/helpers/service.py`).
	///
	/// # Errors
	/// Errors as a refusal does, nothing having been done.
	async fn prepare(self, client: &HomeAssistantClient) -> Result<ReadyAct> {
		const ACT: &str = HomeAssistantReader::ACT;
		// 1. what can be told with nothing asked
		HomeAssistantClient::check_id(ACT, &self.action)?;
		if !client.allows(&self.action) {
			return Err(HomeAssistantClient::failure(
				ACT,
				ApiFailureKind::Forbidden,
				format!(
					"`{}` is not among the `actions` of its tag",
					self.action
				),
			));
		}
		for name in Self::TARGETS {
			if self.data.contains_key(name) {
				return Err(HomeAssistantClient::invalid(
					ACT,
					format!(
						"say what to do it to by `things` and `rooms`, not by \
						 `{name}` in `data`"
					),
				));
			}
		}
		// 2. the action
		let action = client
			.actions(Some(HomeId::kind(&self.action)))
			.await?
			.into_iter()
			.find(|action| action.id == self.action)
			.ok_or_else(|| {
				HomeAssistantClient::failure(
					ACT,
					ApiFailureKind::NotFound,
					format!(
						"this home does no `{}`: see `home_assistant/actions`",
						self.action
					),
				)
			})?;
		// 3. what it is done to
		let mut things = Vec::with_capacity(self.things.len());
		if !self.things.is_empty() {
			let states = client.states().await?;
			for id in &self.things {
				let state = states.iter().find(|state| state.entity_id == *id);
				let Some(state) = state else {
					return Err(HomeAssistantClient::failure(
						ACT,
						ApiFailureKind::NotFound,
						format!("there is no `{id}`"),
					));
				};
				action.check(state)?;
				things.push(state.into());
			}
		}
		let mut rooms = Vec::with_capacity(self.rooms.len());
		if !self.rooms.is_empty() {
			let known = client.rooms().await?;
			for room in &self.rooms {
				rooms.push(HomeAssistantClient::room_of(ACT, &known, room)?);
			}
		}
		ReadyAct {
			action,
			things,
			rooms,
			data: self.data,
		}
		.xok()
	}
}

impl HomeAction {
	/// Whether this is ever done to `thing`, by the function cited above.
	fn check(&self, thing: &WireState) -> Result {
		let id = &thing.entity_id;
		let kind = HomeId::kind(id);
		// a group stands for what is in it
		if !self.kinds.is_empty()
			&& kind != "group"
			&& !self.kinds.iter().any(|known| known == kind)
		{
			return Err(HomeAssistantClient::invalid(
				HomeAssistantReader::ACT,
				format!(
					"`{}` is done to a `{}`, and `{id}` is none",
					self.id,
					self.kinds.join("` or `")
				),
			));
		}
		// what another kind does may be to reach it again
		if thing.state == "unavailable" && kind == HomeId::kind(&self.id) {
			return Err(HomeAssistantClient::invalid(
				HomeAssistantReader::ACT,
				format!(
					"Home Assistant cannot reach `{id}` now, so nothing would \
					 be done to it"
				),
			));
		}
		OK
	}
}

impl ReadyAct {
	/// The body it is sent as.
	fn body(&self) -> Json {
		let mut body = self.data.clone();
		if !self.things.is_empty() {
			let ids = self.things.iter().map(|thing| thing.id.as_str());
			body.insert("entity_id".into(), ids.collect::<Vec<_>>().into());
		}
		if !self.rooms.is_empty() {
			let ids = self.rooms.iter().map(|room| room.id.as_str());
			body.insert("area_id".into(), ids.collect::<Vec<_>>().into());
		}
		body.into()
	}

	/// In one line, ie `` `light.turn_on` on "Kitchen" (`light.kitchen`) ``.
	fn line(&self, home: &str) -> String {
		let things = self
			.things
			.iter()
			.map(|thing| format!("{:?} (`{}`)", thing.name, thing.id));
		let rooms = self
			.rooms
			.iter()
			.map(|room| format!("everything it can be in {:?}", room.name));
		let targets = things.chain(rooms).collect::<Vec<_>>().join(", ");
		let mut line = format!("`{}`", self.action.id);
		if !targets.is_empty() {
			line += &format!(" on {targets}");
		}
		if !self.data.is_empty() {
			line += &format!(", with {}", Json::from(self.data.clone()));
		}
		line + &format!(", in the home `{home}`")
	}
}

impl HomeAssistantClient {
	/// Do what `input` says, by `APIDomainServicesView` of
	/// `homeassistant/components/api/__init__.py`, which answers once it is
	/// over and goes on though nobody waits.
	pub(crate) fn act(
		&self,
		receipts: &CallReceipts,
		input: HomeAssistantActInput,
		token: CallToken,
	) -> Reply<HomeActed> {
		let (client, again) = (self.clone(), self.clone());
		let arguments = json!(input);
		CallReceipts::once(
			Some(receipts),
			"home_assistant/act",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let ready = input.prepare(&client).await?;
					let answers = ready.action.answers;
					let request =
						Self::ask(&ready.action.id, &ready.body(), answers)?;
					let answer = client
						.api
						.send(HomeAssistantReader::ACT, request, Resend::Once {
							look: "`home_assistant/thing` says how each is now",
						})
						.await?;
					let (changed, answer) = match answers {
						true => {
							let answer = answer.json::<WireAnswered>()?;
							(
								answer.changed_states,
								Json::from(answer.service_response).xsome(),
							)
						}
						false => (answer.json::<Vec<WireState>>()?, None),
					};
					HomeActed {
						changed: Self::latest(changed),
						answer,
					}
					.xok()
				})
			},
			|acted| {
				acted.changed.iter().map(|thing| thing.id.clone()).collect()
			},
			move |changed| {
				Box::pin(async move {
					let states = again.states().await?;
					HomeActed {
						changed: states
							.iter()
							.filter(|state| changed.contains(&state.entity_id))
							.map(HomeThing::from)
							.collect(),
						answer: None,
					}
					.xok()
				})
			},
		)
	}

	/// Each thing once, as it was last: one is told at every step it took.
	fn latest(states: Vec<WireState>) -> Vec<HomeThing> {
		let mut things = Vec::<HomeThing>::new();
		for thing in states.iter().map(HomeThing::from) {
			match things.iter_mut().find(|known| known.id == thing.id) {
				Some(known) => *known = thing,
				None => things.push(thing),
			}
		}
		things
	}
}

/// Have the home do something, ie turn on a light or lock a door, once it is
/// known that everything named is there.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn HomeAssistantAct(
	cx: ActionContext<Request>,
) -> Result<MediaBytes> {
	let mut input = cx.input.body.into_json::<HomeAssistantActInput>().await?;
	let client =
		ProductMount::own_of::<HomeAssistantClient>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		HomeAssistant::ID,
		client.account.name(),
	);
	let token = input
		.token
		.take()
		.map_or_else(CallToken::mint, CallToken::new);
	let acted = client.act(&receipts, input, token).await?;
	MediaBytes::serialize(MediaType::Json, &acted)
}

impl HomeAssistantAct {
	/// What a call would do and to what, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input = cx.input.body.into_json::<HomeAssistantActInput>().await?;
		let client =
			ProductMount::own_of::<HomeAssistantClient>(&cx.caller).await?;
		input
			.prepare(&client)
			.await?
			.line(client.account.name())
			.xok()
	}
}
