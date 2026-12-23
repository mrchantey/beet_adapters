//! The plugin registering every enabled adapter, so an entry resolves its types
//! by tag.
use beet::prelude::*;

/// The types of every adapter whose feature is enabled.
#[derive(Default)]
pub struct AdaptersPlugin;

impl Plugin for AdaptersPlugin {
	// unread where no adapter is enabled
	#[allow(unused_variables)]
	fn build(&self, app: &mut App) {
		#[cfg(feature = "discord")]
		app.add_plugins(crate::discord::prelude::DiscordPlugin);
		#[cfg(feature = "gmail")]
		app.add_plugins(crate::google::prelude::GooglePlugin);
		#[cfg(feature = "xero")]
		app.add_plugins(crate::xero::prelude::XeroPlugin);
	}
}

#[cfg(all(test, feature = "cli"))]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// `main.bsx` loads as an entry does, every tag and spread registered.
	#[beet::test]
	fn main_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, AdaptersPlugin));
		BsxParser::spawn_checked(app.world_mut(), include_str!("../main.bsx"))
			.unwrap();
	}
}
