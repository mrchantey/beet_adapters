//! [`HomeAssistant`], the tag.
use crate::feed::*;
use crate::prelude::*;
use crate::socket::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A home by its Home Assistant, through verbs of its own.
///
/// ```bsx
/// <HomeAssistant account=$entity:home
/// 	verbs=["home_assistant/things", "home_assistant/act"]
/// 	actions=["light", "scene.turn_on"]
/// 	watch=["things"] follow=["binary_sensor.front_door"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<HomeAssistant>)]
pub struct HomeAssistant {
	/// The [`HomeAssistantAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// What `home_assistant/act` may do: whole kinds, ie `light`, or single
	/// actions, ie `scene.turn_on`. All its user may where left out, an agent's
	/// every call then being asked about.
	#[reflect(default)]
	pub actions: Vec<SmolStr>,
	/// `things`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The id of each thing whose changes are told, ie `lock.front_door`.
	#[reflect(default)]
	pub follow: Vec<SmolStr>,
	/// How often to ask, a minute by default, a change being told as it happens
	/// besides.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl HomeAssistant {
	/// A few at once, the server being one small machine in a house. It names
	/// no limit of its own.
	const PACE: Pace = Pace {
		at_once: 4,
		..Pace::UNLIMITED
	};

	/// # Errors
	/// Errors for what could never be done or followed.
	fn check(&self) -> Result {
		for action in &self.actions {
			if !HomeId::is_kind(action) && !HomeId::is_valid(action) {
				bevybail!(
					"`{action}` in `actions` is no kind, ie `light`, and no \
					 action, ie `scene.turn_on`"
				);
			}
		}
		for thing in &self.follow {
			if !HomeId::is_valid(thing) {
				bevybail!("`{thing}` in `follow` is no id, ie `lock.front`");
			}
		}
		match (self.watch.is_empty(), self.follow.is_empty()) {
			(true, false) => {
				bevybail!("`follow` tells nobody without `watch=[\"things\"]`")
			}
			(false, true) => bevybail!(
				"`watch` tells of nothing: name each thing in `follow`"
			),
			_ => OK,
		}
	}
}

impl ProductTag for HomeAssistant {
	const ID: &'static str = "home_assistant";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A token has none: it does whatever its user may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		self.check()?;
		// 1. the home
		let account = mount.vendor::<HomeAssistantAccount>()?;
		let api = mount.api(
			account.base()?,
			Audience::Account,
			HomeAssistantReader,
		)?;
		let client = HomeAssistantClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			actions: self.actions.clone(),
		};
		// 2. what changes in it
		let follow = HomeFollow {
			client: client.clone(),
			things: self.follow.clone(),
		};
		mount.feed(follow.feed());
		mount.socket(HomeAssistantSocket {
			url: account.socket()?,
			token: mount.account()?.secret().clone(),
			follow,
		});
		mount.own(client);
		// 3. an act may be anything, a door unlocked among them, so consent to
		// one is no consent to the next until the scene says which there are
		let act = Verb::shared::<HomeAssistantAct>("home_assistant/act")
			.shows(HomeAssistantAct::describe);
		for verb in [
			Verb::read::<HomeAssistantThings>("home_assistant/things"),
			Verb::read::<HomeAssistantThing>("home_assistant/thing/:id"),
			Verb::read::<HomeAssistantRooms>("home_assistant/rooms"),
			Verb::read::<HomeAssistantActions>("home_assistant/actions"),
			Verb::read::<HomeAssistantHistory>("home_assistant/history/:id"),
			Verb::read::<HomeAssistantPicture>("home_assistant/picture/:id"),
			Verb::read::<HomeAssistantForecast>("home_assistant/forecast/:id"),
			Verb::read::<HomeAssistantEvents>("home_assistant/events/:id"),
			Verb::read::<HomeAssistantItems>("home_assistant/items/:id"),
			match self.actions.is_empty() {
				true => act.and(VerbLabel::Permanent),
				false => act,
			},
		] {
			mount.verb(verb);
		}
		OK
	}
}
