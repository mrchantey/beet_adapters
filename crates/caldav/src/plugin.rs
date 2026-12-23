//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct CalDavPlugin;

impl Plugin for CalDavPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<CalDavAccount>()
			.register_type::<CalDav>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Loads as an entry does, under this crate's plugin, failing on any tag or
	/// spread nothing registers.
	#[beet::test]
	fn calendars_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, CalDavPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/caldav_calendars.bsx"),
		)
		.unwrap();
	}
}
