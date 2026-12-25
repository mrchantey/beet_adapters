#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod alerts;
mod client;
mod departures;
#[cfg(test)]
mod mock;
mod places;
mod plugin;
mod product;
mod reader;
mod time;
mod trips;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::alerts::*;
	pub use crate::client::*;
	pub use crate::departures::*;
	pub use crate::places::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::time::*;
	pub use crate::trips::*;
}
