#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod catalog;
mod client;
mod feed;
mod item;
mod library;
#[cfg(test)]
mod mock;
mod player;
mod playlists;
mod plugin;
mod product;
mod reader;
mod types;
mod uri;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::catalog::*;
	pub use crate::client::*;
	pub use crate::item::*;
	pub use crate::library::*;
	pub use crate::player::*;
	pub use crate::playlists::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::uri::*;
}
