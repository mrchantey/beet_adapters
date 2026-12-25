//! The plugin registering this crate's tags and routes, so an entry resolves
//! them by tag.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// This crate's types, registered so an entry resolves them by tag.
#[derive(Default)]
pub struct GooglePlugin;

impl Plugin for GooglePlugin {
	fn build(&self, app: &mut App) {
		app.install_types::<AdaptersCorePlugin>()
			.register_type::<GoogleAccount>();
		#[cfg(feature = "gmail")]
		app.register_type::<Gmail>();
		#[cfg(feature = "google_calendar")]
		app.register_type::<GoogleCalendar>();
		#[cfg(feature = "google_chat")]
		app.register_type::<GoogleChat>();
		#[cfg(feature = "google_contacts")]
		app.register_type::<GoogleContacts>();
		#[cfg(feature = "google_docs")]
		app.register_type::<GoogleDocs>();
		#[cfg(feature = "google_drive")]
		app.register_type::<GoogleDrive>();
		#[cfg(feature = "google_forms")]
		app.register_type::<GoogleForms>();
		#[cfg(feature = "google_groups")]
		app.register_type::<GoogleGroups>();
		#[cfg(feature = "google_meet")]
		app.register_type::<GoogleMeet>();
		#[cfg(feature = "google_photos")]
		app.register_type::<GooglePhotos>();
		#[cfg(feature = "google_sheets")]
		app.register_type::<GoogleSheets>();
		#[cfg(feature = "google_slides")]
		app.register_type::<GoogleSlides>();
		#[cfg(feature = "google_tasks")]
		app.register_type::<GoogleTasks>();
		#[cfg(feature = "google_translate")]
		app.register_type::<GoogleTranslate>();
		#[cfg(feature = "youtube")]
		app.register_type::<YouTube>();
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every tag and prop of an example resolves.
	#[beet::test]
	fn examples_load() {
		for example in [
			#[cfg(feature = "gmail")]
			include_str!("../examples/gmail_mail.bsx"),
			#[cfg(feature = "google_calendar")]
			include_str!("../examples/google_calendar_calendars.bsx"),
			#[cfg(feature = "google_chat")]
			include_str!("../examples/google_chat_threads.bsx"),
			#[cfg(feature = "google_contacts")]
			include_str!("../examples/google_contacts_contacts.bsx"),
			#[cfg(feature = "google_docs")]
			include_str!("../examples/google_docs_letter.bsx"),
			#[cfg(feature = "google_drive")]
			include_str!("../examples/google_drive_files.bsx"),
			#[cfg(feature = "google_forms")]
			include_str!("../examples/google_forms_responses.bsx"),
			#[cfg(feature = "google_groups")]
			include_str!("../examples/google_groups_members.bsx"),
			#[cfg(feature = "google_meet")]
			include_str!("../examples/google_meet_meetings.bsx"),
			#[cfg(feature = "google_photos")]
			include_str!("../examples/google_photos_pick.bsx"),
			#[cfg(feature = "google_sheets")]
			include_str!("../examples/google_sheets_table.bsx"),
			#[cfg(feature = "google_slides")]
			include_str!("../examples/google_slides_deck.bsx"),
			#[cfg(feature = "google_tasks")]
			include_str!("../examples/google_tasks_tasks.bsx"),
			#[cfg(feature = "google_translate")]
			include_str!("../examples/google_translate_texts.bsx"),
			#[cfg(feature = "youtube")]
			include_str!("../examples/youtube_social.bsx"),
		] {
			let mut app = App::new();
			app.add_plugins((BeetPlugins, GooglePlugin));
			BsxParser::spawn_checked(app.world_mut(), example).unwrap();
		}
	}
}
