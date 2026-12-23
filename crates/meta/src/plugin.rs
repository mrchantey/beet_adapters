//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct MetaPlugin;

impl Plugin for MetaPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<MetaAccount>();
		#[cfg(feature = "facebook_pages")]
		app.register_type::<FacebookPages>();
		#[cfg(feature = "instagram")]
		app.register_type::<InstagramAccount>()
			.register_type::<Instagram>();
		#[cfg(feature = "messenger")]
		app.register_type::<Messenger>();
		#[cfg(feature = "whatsapp")]
		app.register_type::<WhatsApp>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Load `markup` as an entry does, failing on any tag or spread nothing
	/// registers.
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, MetaPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[cfg(feature = "facebook_pages")]
	#[beet::test]
	fn facebook_pages_loads() {
		load(include_str!("../examples/facebook_pages_social.bsx"));
	}

	#[cfg(feature = "instagram")]
	#[beet::test]
	fn instagram_loads() {
		load(include_str!("../examples/instagram_social.bsx"));
		load(include_str!("../examples/instagram_threads.bsx"));
	}

	#[cfg(feature = "messenger")]
	#[beet::test]
	fn messenger_loads() {
		load(include_str!("../examples/messenger_threads.bsx"));
		load(include_str!("../examples/messenger_chatbot.bsx"));
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}

	#[cfg(feature = "whatsapp")]
	#[beet::test]
	fn whatsapp_loads() {
		load(include_str!("../examples/whatsapp_send.bsx"));
		load(include_str!("../examples/whatsapp_chatbot.bsx"));
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}
}
