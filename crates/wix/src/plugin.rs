//! [`WixPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Wix's tags.
#[derive(Debug, Default, Clone)]
pub struct WixPlugin;

impl Plugin for WixPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<WixAccount>()
			.register_type::<Wix>();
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
		app.add_plugins((BeetPlugins, WixPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn store_loads() { load(include_str!("../examples/store.bsx")); }

	#[beet::test]
	fn site_loads() { load(include_str!("../examples/site.bsx")); }
}
