#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

#[cfg(feature = "gmail")]
pub mod gmail;
mod plugin;

/// Exports the most commonly used items.
pub mod prelude {
	#[cfg(feature = "gmail")]
	pub use crate::gmail::*;
	pub use crate::plugin::*;
}
