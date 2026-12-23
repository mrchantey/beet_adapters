//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct MicrosoftPlugin;

impl Plugin for MicrosoftPlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<MicrosoftAccount>();
		#[cfg(feature = "outlook")]
		app.register_type::<Outlook>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[cfg(feature = "outlook")]
	#[beet::test]
	fn examples_load() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, MicrosoftPlugin));
		BsxParser::spawn_checked(
			app.world_mut(),
			include_str!("../examples/outlook_mail.bsx"),
		)
		.unwrap();
	}
}
