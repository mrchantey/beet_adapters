#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod account;
mod acts;
mod client;
mod feeds;
#[cfg(test)]
mod mock;
mod plugin;
mod posts;
mod product;
mod reader;
mod types;
mod verbs;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::posts::*;
	pub use crate::product::*;
	pub use crate::reader::*;
	pub use crate::verbs::*;
}
