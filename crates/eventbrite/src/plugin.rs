//! [`EventbritePlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Eventbrite's tags and its own verbs.
#[derive(Debug, Default, Clone)]
pub struct EventbritePlugin;

impl Plugin for EventbritePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<EventbriteAccount>()
			.register_type::<Eventbrite>()
			.register_type::<EventbriteCreateEvent>()
			.register_type::<EventbriteUpdateEvent>()
			.register_type::<EventbriteCreateTicketType>()
			.register_type::<EventbritePublish>()
			.register_type::<EventbriteUnpublish>()
			.register_type::<EventbriteCancel>();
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
		app.add_plugins((BeetPlugins, EventbritePlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn events_load() { load(include_str!("../examples/events.bsx")); }

	#[beet::test]
	fn organizing_loads() { load(include_str!("../examples/organizing.bsx")); }
}
