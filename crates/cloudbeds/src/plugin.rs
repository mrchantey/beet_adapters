//! [`CloudbedsPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Cloudbeds' tags.
#[derive(Debug, Default, Clone)]
pub struct CloudbedsPlugin;

impl Plugin for CloudbedsPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<CloudbedsAccount>()
			.register_type::<Cloudbeds>();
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
		app.add_plugins((BeetPlugins, CloudbedsPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn bookings_loads() { load(include_str!("../examples/bookings.bsx")); }

	#[beet::test]
	fn stays_loads() { load(include_str!("../examples/stays.bsx")); }
}
