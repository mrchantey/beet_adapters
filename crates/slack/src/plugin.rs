//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct SlackPlugin;

impl Plugin for SlackPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<SlackAccount>()
			.register_type::<Slack>();
	}
}

#[cfg(test)]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// Load `markup` as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, SlackPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[beet::test]
	fn chatbot_loads() { load(include_str!("../examples/chatbot.bsx")); }

	#[beet::test]
	fn chatbot_thread_loads() {
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}

	#[beet::test]
	fn threads_loads() { load(include_str!("../examples/threads.bsx")); }
}
