#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod account;
mod articles;
mod catalog;
mod contacts;
mod feed;
mod forms;
#[cfg(test)]
mod mock;
mod orders;
mod payments;
mod plugin;
mod product;
mod question;
mod reader;
mod types;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
