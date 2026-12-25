//! [`SteamPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Steam's tags and verbs.
#[derive(Debug, Default, Clone)]
pub struct SteamPlugin;

impl Plugin for SteamPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SteamAccount>()
			.register_type::<Steam>()
			.register_type::<SteamGames>()
			.register_type::<SteamRecentGames>()
			.register_type::<SteamReadAchievements>()
			.register_type::<SteamFriends>()
			.register_type::<SteamReadProfile>()
			.register_type::<SteamNews>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin,
	/// failing on any tag or spread nothing registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, SteamPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn play_loads() { load(include_str!("../examples/play.bsx")); }

	#[beet::test]
	fn news_loads() { load(include_str!("../examples/news.bsx")); }
}
