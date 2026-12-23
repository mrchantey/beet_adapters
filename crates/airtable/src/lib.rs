#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod base;
mod feed;
mod field;
mod hook;
#[cfg(test)]
mod mock;
mod plugin;
mod product;
mod reader;
mod tables;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
