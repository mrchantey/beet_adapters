//! [`Steam`], what somebody plays there and what is posted about it.
use crate::client::*;
use crate::feeds::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Steam as the person of an account has it, ie
/// `<Steam account=$entity:steam verbs=["steam"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Steam>)]
pub struct Steam {
	/// The [`SteamAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The numbers of the games whose news to watch, ie `440`.
	#[reflect(default)]
	pub games: Vec<u32>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `news`, of each of [`Self::games`].
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, half an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Steam {
	/// Valve names no pace, so a slow one.
	const PACE: Pace = Pace {
		per_second: 2,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Steam {
	const ID: &'static str = "steam";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key has none.
	fn scopes() -> Vec<ScopeNeed> { default() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<SteamAccount>()?.clone();
		let api = mount.api(
			Url::parse(SteamAccount::BASE)?,
			Audience::Account,
			SteamReader,
		)?;
		let api = mount.paced(api, Self::PACE)?;
		let client = SteamClient::new(api, &account);

		// 2. its verbs
		mount.own(client.clone());
		for verb in [
			Verb::read::<SteamGames>("steam/games"),
			Verb::read::<SteamRecentGames>("steam/recent"),
			Verb::read::<SteamReadAchievements>("steam/achievements"),
			Verb::read::<SteamFriends>("steam/friends"),
			Verb::read::<SteamReadProfile>("steam/profile"),
			Verb::read::<SteamNews>("steam/news"),
		] {
			mount.verb(verb);
		}

		// 3. what brings its changes
		for game in &self.games {
			mount.feed(SteamFeed::news(client.clone(), *game));
		}
		OK
	}
}
