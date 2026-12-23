#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod account;
mod client;
mod due;
mod feed;
mod hook;
#[cfg(test)]
mod mock;
mod plugin;
mod product;
mod reader;
mod tasks;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
