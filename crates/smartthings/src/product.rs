//! [`SmartThings`], the tag.
use crate::events::*;
use crate::feed::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A home by its Samsung SmartThings, through verbs of its own.
///
/// ```bsx
/// <SmartThings account=$entity:samsung
/// 	verbs=["smartthings/things", "smartthings/act"]
/// 	commands=["switch", "switchLevel", "lock.lock"]
/// 	watch=["things"] follow=["e16098f0-08bd-4ecb-aecb-9f30902bb618"]
/// 	attributes=["contactSensor.contact"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<SmartThings>)]
pub struct SmartThings {
	/// The [`SmartThingsAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The home by name or id, needed where the account reaches several.
	#[reflect(default)]
	pub home: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// What `smartthings/act` may tell a thing: all of what it can do in one
	/// respect, ie `switch`, or single commands, ie `lock.lock`. Everything
	/// where left out, an agent's every call then being asked about.
	#[reflect(default)]
	pub commands: Vec<SmolStr>,
	/// The scenes `smartthings/run` may run, by id or name. Every one where
	/// left out, an agent's every call then being asked about.
	#[reflect(default)]
	pub scenes: Vec<SmolStr>,
	/// `things`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The id of each thing whose changes are told, a hundred at the most.
	#[reflect(default)]
	pub follow: Vec<SmolStr>,
	/// What of them is told, ie `lock.lock`, everything where left out.
	#[reflect(default)]
	pub attributes: Vec<SmolStr>,
	/// How often to ask, five minutes by default, a change being asked for as
	/// it happens besides where the account signs in through an app.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl SmartThings {
	/// What asks, which its event stream refuses a client for leaving out.
	pub(crate) const AGENT: &'static str = "beet_adapters (SmartThings)";
	/// A few at once, what it allows being a matter of each route's.
	const PACE: Pace = Pace {
		at_once: 4,
		..Pace::UNLIMITED
	};

	/// Whether `text` could be a capability, ie `switch`, or a maker's own, ie
	/// `samsungce.doorState`.
	pub(crate) fn is_capability(text: &str) -> bool {
		text.split('.').all(Self::is_word)
	}

	pub(crate) fn is_word(text: &str) -> bool {
		!text.is_empty()
			&& text.chars().all(|char| {
				char.is_ascii_alphanumeric() || char == '-' || char == '_'
			})
	}

	/// # Errors
	/// Errors for what could never be done or followed.
	fn check(&self) -> Result {
		const MOST: usize =
			SmartThingsEvents::PER_FILTER * SmartThingsEvents::FILTERS;
		for command in &self.commands {
			if !Self::is_capability(command) {
				bevybail!(
					"`{command}` in `commands` is nothing a thing can do, ie \
					 `switch`, and no command, ie `lock.lock`"
				);
			}
		}
		for thing in &self.follow {
			if !SmartThingsId::is_valid(thing) {
				bevybail!(
					"`{thing}` in `follow` is no id, as `smartthings/things` \
					 lists them"
				);
			}
		}
		if self.follow.len() > MOST {
			bevybail!("`follow` names more than {MOST} things");
		}
		for attribute in &self.attributes {
			let named = attribute
				.rsplit_once('.')
				.filter(|_| Self::is_capability(attribute));
			match named {
				None => bevybail!(
					"`{attribute}` in `attributes` is no attribute, ie \
					 `lock.lock`"
				),
				Some((capability, name)) if Withheld::is(capability, name) => {
					bevybail!(
						"`{attribute}` in `attributes` is never told, since it \
						 opens the home or shows it"
					)
				}
				Some(_) => {}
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

impl ProductTag for SmartThings {
	const ID: &'static str = "smartthings";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.home.as_deref() }

	/// By [App Setup](https://developer.smartthings.com/docs/service-integrations/app-setup)
	/// and, for the stream, its own page.
	fn scopes() -> Vec<ScopeNeed> {
		[
			("smartthings/things", "r:devices:*"),
			("smartthings/thing", "r:devices:*"),
			("smartthings/history", "r:devices:*"),
			("smartthings/capability", "r:devices:*"),
			("smartthings/rooms", "r:locations:*"),
			("smartthings/scenes", "r:scenes:*"),
			("smartthings/act", "r:devices:* x:devices:*"),
			("smartthings/run", "r:scenes:* x:scenes:*"),
			("watch/things", "r:devices:* sse"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		self.check()?;
		// 1. the home
		let has_app = mount.vendor::<SmartThingsAccount>()?.has_app();
		let api = mount
			.api(
				SmartThingsAccount::base()?,
				Audience::Account,
				SmartThingsReader,
			)?
			.with_header("user-agent", Self::AGENT)
			.with_header("accept", "application/json");
		let home = SmartThingsHome {
			api: mount.paced(api, Self::PACE)?,
			tenant: mount.tenant()?,
			account: mount.account()?.name().into(),
			commands: self.commands.clone(),
			scenes: self.scenes.clone(),
		};
		// 2. what changes in it
		let follow = SmartThingsFollow {
			home: home.clone(),
			things: self.follow.clone(),
			attributes: self.attributes.clone(),
		};
		mount.feed(follow.feed());
		if has_app {
			mount.socket(SmartThingsEvents {
				follow,
				auth: mount.account()?.auth(Audience::Account),
			});
		}
		mount.own(home);
		// 3. an act may be anything, a door unlocked among them, so consent to
		// one is no consent to the next until the scene says which there are
		let act = Verb::shared::<SmartThingsAct>("smartthings/act")
			.shows(SmartThingsAct::describe);
		let run = Verb::shared::<SmartThingsRun>("smartthings/run")
			.shows(SmartThingsRun::describe);
		for verb in [
			Verb::read::<SmartThingsThings>("smartthings/things"),
			Verb::read::<SmartThingsThing>("smartthings/thing/:id"),
			Verb::read::<SmartThingsRooms>("smartthings/rooms"),
			Verb::read::<SmartThingsScenes>("smartthings/scenes"),
			Verb::read::<SmartThingsCapabilityOf>("smartthings/capability/:id"),
			Verb::read::<SmartThingsHistoryOf>("smartthings/history/:id"),
			match self.commands.is_empty() {
				true => act.and(VerbLabel::Permanent),
				false => act,
			},
			match self.scenes.is_empty() {
				true => run.and(VerbLabel::Permanent),
				false => run,
			},
		] {
			mount.verb(verb);
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A tag that could never do what it says is refused as its scene loads.
	#[beet::test]
	fn refuses_what_says_nothing() {
		let names = |names: &[&str]| {
			names.iter().copied().map(SmolStr::new).collect::<Vec<_>>()
		};
		let is_good = |watch: &[&str],
		               follow: Vec<SmolStr>,
		               commands: &[&str],
		               attributes: &[&str]| {
			SmartThings {
				account: Entity::PLACEHOLDER,
				home: None,
				verbs: default(),
				commands: names(commands),
				scenes: default(),
				watch: names(watch),
				follow,
				attributes: names(attributes),
				every: None,
			}
			.check()
			.is_ok()
		};
		let door = || names(&["b9af18af-55c8-4441-83e2-bfe6021235c4"]);
		is_good(&["things"], door(), &["switch", "lock.lock"], &[
			"lock.lock",
		])
		.xpect_true();
		is_good(&["things"], vec![door().remove(0); 100], &[], &[])
			.xpect_true();
		// a followed thing nobody hears of, and a watch over nothing
		is_good(&[], door(), &[], &[]).xpect_false();
		is_good(&["things"], default(), &[], &[]).xpect_false();
		is_good(&["things"], names(&["back door"]), &[], &[]).xpect_false();
		// more than one subscription takes
		is_good(&["things"], vec![door().remove(0); 101], &[], &[])
			.xpect_false();
		is_good(&[], default(), &["turn on"], &[]).xpect_false();
		for attribute in ["contact", "lockCodes.lockCodes"] {
			is_good(&["things"], door(), &[], &[attribute]).xpect_false();
		}
	}
}
