#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

#[cfg(test)]
mod mock;
mod names;
mod plugin;
mod product;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::names::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
}
