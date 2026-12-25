//! [`PeerTubePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers [`PeerTubeAccount`] and [`PeerTube`].
#[derive(Debug, Default, Clone)]
pub struct PeerTubePlugin;

impl Plugin for PeerTubePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<PeerTubeAccount>()
			.register_type::<PeerTube>();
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
		app.add_plugins((BeetPlugins, PeerTubePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn channel_loads() { load(include_str!("../examples/channel.bsx")); }
}
