//! [`ClinikoPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Cliniko's tags.
#[derive(Debug, Default, Clone)]
pub struct ClinikoPlugin;

impl Plugin for ClinikoPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<ClinikoAccount>()
			.register_type::<Cliniko>();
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
		app.add_plugins((BeetPlugins, ClinikoPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn bookings_load() { load(include_str!("../examples/bookings.bsx")); }

	#[beet::test]
	fn appointments_load() {
		load(include_str!("../examples/appointments.bsx"));
	}
}
