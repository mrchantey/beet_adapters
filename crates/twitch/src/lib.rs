#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod channels;
mod chat;
mod client;
mod clips;
mod feeds;
#[cfg(test)]
mod mock;
mod plugin;
mod product;
mod reader;
mod schedule;
mod socket;
mod threads;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::channels::*;
	pub use crate::chat::*;
	pub use crate::client::*;
	pub use crate::clips::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::schedule::*;
	pub use crate::threads::*;
	pub use crate::types::*;
}
