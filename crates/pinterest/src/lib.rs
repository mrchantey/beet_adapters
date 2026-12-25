#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod boards;
mod client;
#[cfg(test)]
mod mock;
mod pins;
mod plugin;
mod product;
mod reader;
mod social;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::boards::*;
	pub use crate::client::*;
	pub use crate::pins::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
