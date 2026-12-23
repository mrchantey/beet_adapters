//! [`SquarePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Square's tags and its own verb.
#[derive(Debug, Default, Clone)]
pub struct SquarePlugin;

impl Plugin for SquarePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SquareAccount>()
			.register_type::<Square>()
			.register_type::<SquareStock>();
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
		app.add_plugins((BeetPlugins, SquarePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn shop_loads() { load(include_str!("../examples/shop.bsx")); }

	#[beet::test]
	fn appointments_loads() {
		load(include_str!("../examples/appointments.bsx"));
	}

	#[beet::test]
	fn roster_loads() { load(include_str!("../examples/roster.bsx")); }
}
