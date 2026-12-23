#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

pub use beet_adapters_core as core;
#[cfg(feature = "discord")]
pub use beet_adapters_discord as discord;

mod plugin;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::core::prelude::*;
	#[cfg(feature = "discord")]
	pub use crate::discord::prelude::*;
	pub use crate::plugin::*;
}
