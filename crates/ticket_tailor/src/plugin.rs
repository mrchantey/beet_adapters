//! [`TicketTailorPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Ticket Tailor's tags and its own verbs.
#[derive(Debug, Default, Clone)]
pub struct TicketTailorPlugin;

impl Plugin for TicketTailorPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<TicketTailorAccount>()
			.register_type::<TicketTailor>()
			.register_type::<TicketTailorCheckIn>()
			.register_type::<TicketTailorCheckOut>()
			.register_type::<TicketTailorIssueTicket>()
			.register_type::<TicketTailorVoidTicket>();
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
		app.add_plugins((BeetPlugins, TicketTailorPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn door_loads() { load(include_str!("../examples/door.bsx")); }

	#[beet::test]
	fn events_load() { load(include_str!("../examples/events.bsx")); }
}
