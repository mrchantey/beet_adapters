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
		#[cfg(feature = "excel")]
		app.register_type::<Excel>();
		#[cfg(feature = "microsoft_teams")]
		app.register_type::<MicrosoftTeams>();
		#[cfg(feature = "onedrive")]
		app.register_type::<OneDrive>();
		#[cfg(feature = "outlook")]
		app.register_type::<Outlook>();
		#[cfg(feature = "outlook_calendar")]
		app.register_type::<OutlookCalendar>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Load `markup` as an entry does, under this crate's plugin, failing on
	/// any tag or spread nothing registers.
	#[cfg(any(
		feature = "excel",
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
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

	#[cfg(feature = "outlook_calendar")]
	#[beet::test]
	fn outlook_calendar_loads() {
		load(include_str!("../examples/outlook_calendar.bsx"));
	}

	#[cfg(feature = "onedrive")]
	#[beet::test]
	fn onedrive_files_loads() {
		load(include_str!("../examples/onedrive_files.bsx"));
	}

	#[cfg(feature = "excel")]
	#[beet::test]
	fn excel_tables_loads() {
		load(include_str!("../examples/excel_tables.bsx"));
	}

	#[cfg(feature = "microsoft_teams")]
	#[beet::test]
	fn microsoft_teams_loads() {
		load(include_str!("../examples/microsoft_teams.bsx"));
		load(include_str!("../examples/microsoft_teams_chatbot.bsx"));
		load(include_str!("../examples/templates/VendorThread.bsx"));
	}
}
