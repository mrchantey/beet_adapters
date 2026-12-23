//! [`TikTokPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers TikTok's tags.
#[derive(Debug, Default, Clone)]
pub struct TikTokPlugin;

impl Plugin for TikTokPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<TikTokAccount>()
			.register_type::<TikTok>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// The example loads as an entry does, under this crate's plugin, failing
	/// on any tag or spread nothing registers.
	#[beet::test]
	fn social_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, TikTokPlugin));
		let markup = include_str!("../examples/social.bsx");
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}
}
