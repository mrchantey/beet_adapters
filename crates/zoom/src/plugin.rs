//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct ZoomPlugin;

impl Plugin for ZoomPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<ZoomAccount>()
			.register_type::<Zoom>()
			.register_type::<ZoomMeetings>()
			.register_type::<ZoomRecordings>()
			.register_type::<ZoomCreateMeeting>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[beet::test]
	fn examples_load() {
		for example in [
			include_str!("../examples/calendars.bsx"),
			include_str!("../examples/meetings.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, ZoomPlugin));
			BsxParser::spawn_checked(app.world_mut(), example).unwrap();
		}
	}
}
