//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct TransportNswPlugin;

impl Plugin for TransportNswPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<TransportNswAccount>()
			.register_type::<TransportNsw>()
			.register_type::<TransportNswPlaces>()
			.register_type::<TransportNswTrips>()
			.register_type::<TransportNswDepartures>()
			.register_type::<TransportNswAlerts>()
			.register_type::<TransportNswAlert>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[beet::test]
	fn examples_load() {
		for example in [
			include_str!("../examples/commute.bsx"),
			include_str!("../examples/alerts.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, TransportNswPlugin));
			BsxParser::spawn_checked(app.world_mut(), example).unwrap();
		}
	}
}
