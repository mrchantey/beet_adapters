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
		#[cfg(feature = "microsoft_teams")]
		app.register_type::<MicrosoftTeams>();
		#[cfg(feature = "outlook")]
		app.register_type::<Outlook>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Load `markup` as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	#[cfg(any(feature = "outlook", feature = "microsoft_teams"))]
	fn load(markup: &str) {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, MicrosoftPlugin));
		BsxParser::spawn_checked(app.world_mut(), markup).unwrap();
	}

	#[cfg(feature = "outlook")]
	#[beet::test]
	fn outlook_mail_loads() {
		load(include_str!("../examples/outlook_mail.bsx"));
	}

	#[cfg(feature = "microsoft_teams")]
	#[beet::test]
	fn microsoft_teams_loads() {
		load(include_str!("../examples/microsoft_teams.bsx"));
		load(include_str!("../examples/microsoft_teams_chatbot.bsx"));
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}
}
