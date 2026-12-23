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
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[cfg(feature = "facebook_pages")]
	#[beet::test]
	fn examples_load() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, MetaPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/facebook_pages_social.bsx"),
		)
		.unwrap();
	}
}
