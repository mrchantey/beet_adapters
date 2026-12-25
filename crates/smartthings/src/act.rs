//! Acting on a home.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`SmartThingsAct`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartThingsActInput {
	/// The id of the thing.
	pub thing: SmolStr,
	/// What to tell it, in order, ten at the most.
	pub commands: Vec<SmartThingsCommand>,
	/// Names this act, so asking again does it once. Minted where left out.
	#[serde(default, skip_serializing)]
	pub token: Option<SmolStr>,
}

/// One thing told to a thing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartThingsCommand {
	/// What to do, as `smartthings/capability` lists it, ie `switch.on` or
	/// `switchLevel.setLevel`.
	pub command: SmolStr,
	/// What it takes, in its order, ie `[40]`.
	#[serde(default)]
	pub arguments: Vec<Json>,
	/// Which part of the thing, itself where left out, ie `outlet1`.
	#[serde(default = "SmartThingsCommand::main")]
	pub part: SmolStr,
}

/// What [`SmartThingsRun`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartThingsRunInput {
	/// The id or name of the scene.
	pub scene: SmolStr,
	/// Names this act, so asking again does it once. Minted where left out.
	#[serde(default, skip_serializing)]
	pub token: Option<SmolStr>,
}

/// By [Control Devices](https://developer.smartthings.com/docs/service-integrations/control-devices),
/// `FAILED` and `COMPLETED` being by `CommandStatus` of
/// `endpoint/devices.d.ts`.
#[derive(Deserialize)]
struct WireResults {
	results: Vec<WireResult>,
}

#[derive(Deserialize)]
struct WireResult {
	status: SmolStr,
}

/// By `Status` of `types.d.ts`. No page says what `status` reads after a
/// scene, so `success` is assumed, the word the package itself answers where
/// it has none.
#[derive(Deserialize)]
struct WireStatus {
	status: SmolStr,
}

impl SmartThingsCommand {
	fn main() -> SmolStr { "main".into() }

	/// Its capability and what is told of it, a maker's own capability having
	/// dots of its own.
	fn split(&self) -> Option<(&str, &str)> {
		self.command.rsplit_once('.').filter(|(capability, name)| {
			SmartThings::is_capability(capability) && SmartThings::is_word(name)
		})
	}

	/// ie `` `switchLevel.setLevel` with [40] ``.
	fn line(&self) -> String {
		let mut line = format!("`{}`", self.command);
		if !self.arguments.is_empty() {
			line += &format!(" with {}", Json::from(self.arguments.clone()));
		}
		if self.part != "main" {
			line += &format!(" to its {:?}", self.part);
		}
		line
	}
}

impl SmartThingsActInput {
	/// How many one request takes, by
	/// [Rate Limits](https://developer.smartthings.com/docs/getting-started/rate-limits).
	const MOST: usize = 10;

	/// The thing it is told to, once it is known to be there and able.
	///
	/// # Errors
	/// Errors as a refusal does, nothing having been sent.
	async fn prepare(&self, home: &SmartThingsHome) -> Result<SmartThing> {
		const ACT: &str = SmartThingsHome::ACT;
		// 1. what can be told with nothing asked
		if self.commands.is_empty() || self.commands.len() > Self::MOST {
			return Err(SmartThingsHome::invalid(
				ACT,
				format!("a thing is told 1 to {} commands", Self::MOST),
			));
		}
		let mut able = Vec::with_capacity(self.commands.len());
		for command in &self.commands {
			let named = &command.command;
			let Some((capability, _)) = command.split() else {
				return Err(SmartThingsHome::invalid(
					ACT,
					format!("`{named}` is no command, ie `switch.on`"),
				));
			};
			if !home.allows(named) {
				return Err(SmartThingsHome::failure(
					ACT,
					ApiFailureKind::Forbidden,
					format!("`{named}` is not among the `commands` of its tag"),
				));
			}
			able.push((command, capability));
		}
		// 2. the thing, which must have each part and be able in it
		let device = home.device(ACT, &self.thing, false).await?;
		for (command, capability) in able {
			let part = &command.part;
			let Some(component) = device.component(part) else {
				let parts = device
					.components
					.iter()
					.map(|component| component.id.as_str())
					.collect::<Vec<_>>()
					.join("`, `");
				return Err(SmartThingsHome::invalid(
					ACT,
					format!("it has no part `{part}`, only `{parts}`"),
				));
			};
			if !component
				.capabilities
				.iter()
				.any(|held| held.id == capability)
			{
				return Err(SmartThingsHome::invalid(
					ACT,
					format!(
						"its `{part}` has no `{capability}`: see \
						 `smartthings/thing`"
					),
				));
			}
		}
		SmartThing::from(&device).xok()
	}

	/// The body it is sent as.
	fn body(&self) -> Json {
		let commands = self
			.commands
			.iter()
			.filter_map(|told| {
				let (capability, command) = told.split()?;
				json!({
					"component": told.part, "capability": capability,
					"command": command, "arguments": told.arguments,
				})
				.xsome()
			})
			.collect::<Vec<_>>();
		json!({ "commands": commands })
	}
}

impl SmartThingsHome {
	pub(crate) const ACT: &'static str = "act";
	const RUN: &'static str = "run scene";

	/// Whether `command` may be told to a thing.
	pub(crate) fn allows(&self, command: &str) -> bool {
		let capability = command.rsplit_once('.').map(|(kind, _)| kind);
		self.commands.is_empty()
			|| self.commands.iter().any(|allowed| {
				allowed == command || Some(allowed.as_str()) == capability
			})
	}

	/// Tell a thing what `input` says.
	pub(crate) fn act(
		&self,
		receipts: &CallReceipts,
		input: SmartThingsActInput,
		token: CallToken,
	) -> Reply<SmartThingsActed> {
		let (home, again) = (self.clone(), self.clone());
		let arguments = json!(input);
		CallReceipts::once(
			Some(receipts),
			"smartthings/act",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let thing = input.prepare(&home).await?;
					let path = Url::from("devices")
						.push(input.thing.as_str())
						.push("commands");
					let commands = home
						.api
						.send(
							Self::ACT,
							Request::post(path)
								.with_json_body(&input.body())?,
							Resend::Once {
								look: "`smartthings/thing` says how it is now",
							},
						)
						.await?
						.json::<WireResults>()?
						.results
						.into_iter()
						.map(|result| result.status)
						.collect::<Vec<_>>();
					Self::judge(input.commands.len(), &commands)?;
					SmartThingsActed { thing, commands }.xok()
				})
			},
			|acted| {
				[acted.thing.id.clone()]
					.into_iter()
					.chain(acted.commands.iter().cloned())
					.collect()
			},
			move |ids| {
				Box::pin(async move {
					let Some((thing, commands)) = ids.split_first() else {
						bevybail!("the receipt names no thing");
					};
					let device = again.device(Self::ACT, thing, false).await?;
					SmartThingsActed {
						thing: (&device).into(),
						commands: commands.to_vec(),
					}
					.xok()
				})
			},
		)
	}

	/// # Errors
	/// Errors unless each of the `sent` commands is answered as taken or done,
	/// though the request did not fail.
	fn judge(sent: usize, statuses: &[SmolStr]) -> Result {
		let count = |words: &[&str]| {
			statuses
				.iter()
				.filter(|status| words.contains(&status.as_str()))
				.count()
		};
		let is_all = statuses.len() == sent;
		if is_all && count(&["ACCEPTED", "COMPLETED"]) == sent {
			OK
		} else if is_all && count(&["FAILED"]) == sent {
			Err(Self::failure(
				Self::ACT,
				ApiFailureKind::Unknown,
				"SmartThings failed to do it",
			))
		} else {
			Err(Self::failure(
				Self::ACT,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"it may have been done in part, what became of each of \
					 {sent} commands being `{}`: `smartthings/thing` says how \
					 it is now",
					statuses.join("`, `")
				),
			))
		}
	}

	/// Run a scene, by
	/// [Scenes](https://developer.smartthings.com/docs/automations/scenes).
	pub(crate) fn run(
		&self,
		receipts: &CallReceipts,
		input: SmartThingsRunInput,
		token: CallToken,
	) -> Reply<SmartThingsScene> {
		let (home, again) = (self.clone(), self.clone());
		let arguments = json!(input);
		CallReceipts::once(
			Some(receipts),
			"smartthings/run",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let scene =
						home.find_scene(Self::RUN, &input.scene).await?;
					let path = Url::from("scenes")
						.push(scene.id.as_str())
						.push("execute");
					let answer = home
						.api
						.send(Self::RUN, Request::post(path), Resend::Once {
							look: "`smartthings/things` says how each is now",
						})
						.await?
						.json::<WireStatus>()?;
					match answer.status.as_str() {
						"success" => scene.xok(),
						other => Err(Self::failure(
							Self::RUN,
							ApiFailureKind::OutcomeUnknown,
							format!("SmartThings answered `{other}`"),
						)),
					}
				})
			},
			|scene| vec![scene.id.clone()],
			move |ids| {
				Box::pin(async move {
					let Some(id) = ids.first() else {
						bevybail!("the receipt names no scene");
					};
					again.find_scene(Self::RUN, id).await
				})
			},
		)
	}
}

/// Tell a thing what to do, ie turn on a light or lock a door, once it is known
/// to be there and able. SmartThings answers before it is done.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsAct(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let mut input = cx.input.body.into_json::<SmartThingsActInput>().await?;
	let home = ProductMount::own_of::<SmartThingsHome>(&cx.caller).await?;
	let receipts = home.receipts(cx.caller.clone());
	let token = input
		.token
		.take()
		.map_or_else(CallToken::mint, CallToken::new);
	let acted = home.act(&receipts, input, token).await?;
	MediaBytes::serialize(MediaType::Json, &acted)
}

impl SmartThingsAct {
	/// What a call would do and to what, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input = cx.input.body.into_json::<SmartThingsActInput>().await?;
		let home = ProductMount::own_of::<SmartThingsHome>(&cx.caller).await?;
		let thing = input.prepare(&home).await?;
		let told = input
			.commands
			.iter()
			.map(SmartThingsCommand::line)
			.collect::<Vec<_>>()
			.join(", then ");
		let reached = match thing.health.as_deref() {
			Some("OFFLINE") => ", which SmartThings cannot reach now",
			Some("UNHEALTHY") => ", which has been silent too long",
			_ => "",
		};
		format!(
			"{told} on {:?} (`{}`){reached}, in {}",
			thing.name,
			thing.id,
			home.called().await?
		)
		.xok()
	}
}

/// Run one of the home's scenes, by its id or name.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SmartThingsRun(cx: ActionContext<Request>) -> Result<MediaBytes> {
	let mut input = cx.input.body.into_json::<SmartThingsRunInput>().await?;
	let home = ProductMount::own_of::<SmartThingsHome>(&cx.caller).await?;
	let receipts = home.receipts(cx.caller.clone());
	let token = input
		.token
		.take()
		.map_or_else(CallToken::mint, CallToken::new);
	let scene = home.run(&receipts, input, token).await?;
	MediaBytes::serialize(MediaType::Json, &scene)
}

impl SmartThingsRun {
	/// Which scene a call would run, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let input = cx.input.body.into_json::<SmartThingsRunInput>().await?;
		let home = ProductMount::own_of::<SmartThingsHome>(&cx.caller).await?;
		let scene = home.find_scene(SmartThingsHome::RUN, &input.scene).await?;
		format!(
			"run the scene {:?} (`{}`), in {}",
			scene.name,
			scene.id,
			home.called().await?
		)
		.xok()
	}
}

impl SmartThingsHome {
	/// The receipts of the acts on this home.
	fn receipts(&self, caller: AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(caller, SmartThings::ID, self.account.clone())
			.with_tenant(self.tenant.clone())
	}
}
