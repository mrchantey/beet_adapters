#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod account;
mod board;
mod client;
mod column;
mod feed;
mod hook;
#[cfg(test)]
mod mock;
mod plugin;
mod product;
mod reader;
mod tables;
mod tasks;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
