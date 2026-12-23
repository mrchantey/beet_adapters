//! [`SquarespacePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Squarespace's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct SquarespacePlugin;

impl Plugin for SquarespacePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SquarespaceAccount>()
			.register_type::<Squarespace>()
			.register_type::<SquarespaceStock>();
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
		app.add_plugins((BeetPlugins, SquarespacePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn store_loads() { load(include_str!("../examples/store.bsx")); }

	#[beet::test]
	fn people_loads() { load(include_str!("../examples/people.bsx")); }
}
