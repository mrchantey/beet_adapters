//! [`BookingComPlugin`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Registers Booking.com's tag.
#[derive(Debug, Default, Clone)]
pub struct BookingComPlugin;

impl Plugin for BookingComPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<BookingCom>();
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
		app.add_plugins((BeetPlugins, BookingComPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn calendar_loads() { load(include_str!("../examples/calendar.bsx")); }

	#[beet::test]
	fn hosting_loads() { load(include_str!("../examples/hosting.bsx")); }

	#[beet::test]
	fn inbox_loads() { load(include_str!("../examples/inbox.bsx")); }
}
