//! [`DeputyPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Deputy's tags.
#[derive(Debug, Default, Clone)]
pub struct DeputyPlugin;

impl Plugin for DeputyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<DeputyAccount>()
			.register_type::<Deputy>();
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
		app.add_plugins((BeetPlugins, DeputyPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn roster_loads() { load(include_str!("../examples/roster.bsx")); }

	#[beet::test]
	fn time_clock_loads() { load(include_str!("../examples/time_clock.bsx")); }
}
