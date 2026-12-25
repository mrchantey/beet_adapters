#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
#[cfg(any(feature = "google_calendar", feature = "google_drive"))]
mod channel;
#[cfg(any(feature = "google_docs", feature = "google_slides"))]
mod editor;
#[cfg(feature = "gmail")]
pub mod gmail;
#[cfg(feature = "google_calendar")]
pub mod google_calendar;
#[cfg(feature = "google_chat")]
pub mod google_chat;
#[cfg(feature = "google_contacts")]
pub mod google_contacts;
#[cfg(feature = "google_docs")]
pub mod google_docs;
#[cfg(feature = "google_drive")]
pub mod google_drive;
#[cfg(feature = "google_forms")]
pub mod google_forms;
#[cfg(feature = "google_groups")]
pub mod google_groups;
#[cfg(feature = "google_meet")]
pub mod google_meet;
#[cfg(feature = "google_photos")]
pub mod google_photos;
#[cfg(feature = "google_sheets")]
pub mod google_sheets;
#[cfg(feature = "google_slides")]
pub mod google_slides;
#[cfg(feature = "google_tasks")]
pub mod google_tasks;
#[cfg(feature = "google_translate")]
pub mod google_translate;
mod plugin;
mod reader;
#[cfg(any(
	feature = "gmail",
	feature = "google_chat",
	feature = "google_drive",
	feature = "youtube"
))]
mod upload;
#[cfg(feature = "youtube")]
pub mod youtube;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	#[cfg(feature = "gmail")]
	pub use crate::gmail::*;
	#[cfg(feature = "google_calendar")]
	pub use crate::google_calendar::*;
	#[cfg(feature = "google_chat")]
	pub use crate::google_chat::*;
	#[cfg(feature = "google_contacts")]
	pub use crate::google_contacts::*;
	#[cfg(feature = "google_docs")]
	pub use crate::google_docs::*;
	#[cfg(feature = "google_drive")]
	pub use crate::google_drive::*;
	#[cfg(feature = "google_forms")]
	pub use crate::google_forms::*;
	#[cfg(feature = "google_groups")]
	pub use crate::google_groups::*;
	#[cfg(feature = "google_meet")]
	pub use crate::google_meet::*;
	#[cfg(feature = "google_photos")]
	pub use crate::google_photos::*;
	#[cfg(feature = "google_sheets")]
	pub use crate::google_sheets::*;
	#[cfg(feature = "google_slides")]
	pub use crate::google_slides::*;
	#[cfg(feature = "google_tasks")]
	pub use crate::google_tasks::*;
	#[cfg(feature = "google_translate")]
	pub use crate::google_translate::*;
	pub use crate::plugin::*;
	pub use crate::reader::*;
	#[cfg(feature = "youtube")]
	pub use crate::youtube::*;
}
