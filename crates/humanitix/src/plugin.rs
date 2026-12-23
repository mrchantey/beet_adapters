//! [`HumanitixPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Humanitix's tags and its own verbs.
#[derive(Debug, Default, Clone)]
pub struct HumanitixPlugin;

impl Plugin for HumanitixPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<HumanitixAccount>()
			.register_type::<Humanitix>()
			.register_type::<HumanitixCheckIn>()
			.register_type::<HumanitixCheckOut>()
			.register_type::<HumanitixTransfer>();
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
		app.add_plugins((BeetPlugins, HumanitixPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn door_loads() { load(include_str!("../examples/door.bsx")); }

	#[beet::test]
	fn events_load() { load(include_str!("../examples/events.bsx")); }
}
