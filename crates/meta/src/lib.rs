#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
#[cfg(feature = "facebook_pages")]
pub mod facebook_pages;
#[cfg(any(feature = "instagram", feature = "messenger", feature = "whatsapp"))]
mod files;
#[cfg(any(
	feature = "facebook_pages",
	feature = "instagram",
	feature = "messenger"
))]
mod graph;
#[cfg(any(feature = "messenger", feature = "whatsapp"))]
mod hook;
#[cfg(any(feature = "instagram", feature = "messenger"))]
mod inbox;
#[cfg(feature = "instagram")]
pub mod instagram;
#[cfg(feature = "messenger")]
pub mod messenger;
#[cfg(all(
	test,
	any(
		feature = "facebook_pages",
		feature = "instagram",
		feature = "messenger",
		feature = "whatsapp"
	)
))]
mod mock;
mod plugin;
mod reader;
#[cfg(feature = "whatsapp")]
pub mod whatsapp;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	#[cfg(feature = "facebook_pages")]
	pub use crate::facebook_pages::*;
	#[cfg(feature = "instagram")]
	pub use crate::instagram::*;
	#[cfg(feature = "messenger")]
	pub use crate::messenger::*;
	pub use crate::plugin::*;
	pub use crate::reader::*;
	#[cfg(feature = "whatsapp")]
	pub use crate::whatsapp::*;
}
