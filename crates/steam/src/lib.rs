#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod account;
mod client;
mod feeds;
#[cfg(test)]
mod mock;
mod people;
mod play;
mod plugin;
mod product;
mod reader;
mod types;
mod verbs;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::people::*;
	pub use crate::play::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::verbs::*;
}
