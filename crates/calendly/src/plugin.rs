//! [`CalendlyPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Calendly's tags.
#[derive(Debug, Default, Clone)]
pub struct CalendlyPlugin;

impl Plugin for CalendlyPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<CalendlyAccount>()
			.register_type::<Calendly>();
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
		app.add_plugins((BeetPlugins, CalendlyPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn bookings_loads() { load(include_str!("../examples/bookings.bsx")); }

	#[beet::test]
	fn appointments_loads() {
		load(include_str!("../examples/appointments.bsx"));
	}
}
