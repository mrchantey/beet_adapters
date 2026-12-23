#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod appointments;
mod bookings;
mod catalog;
mod contacts;
mod feed;
mod hook;
#[cfg(test)]
mod mock;
mod orders;
mod payments;
mod plugin;
mod product;
mod reader;
mod staff;
mod types;
mod verbs;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::verbs::*;
}
