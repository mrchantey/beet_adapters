//! [`HomeAssistantPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Home Assistant's tags.
#[derive(Debug, Default, Clone)]
pub struct HomeAssistantPlugin;

impl Plugin for HomeAssistantPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<HomeAssistantAccount>()
			.register_type::<HomeAssistant>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// The scene loads as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	#[beet::test]
	fn home_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, HomeAssistantPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/home.bsx"),
		)
		.unwrap();
	}
}
