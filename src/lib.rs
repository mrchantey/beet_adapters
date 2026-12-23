#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

pub use beet_adapters_core as core;
#[cfg(feature = "discord")]
pub use beet_adapters_discord as discord;
#[cfg(feature = "gmail")]
pub use beet_adapters_google as google;
#[cfg(feature = "xero")]
pub use beet_adapters_xero as xero;

mod plugin;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::core::prelude::*;
	#[cfg(feature = "discord")]
	pub use crate::discord::prelude::*;
	#[cfg(feature = "gmail")]
	pub use crate::google::prelude::*;
	pub use crate::plugin::*;
	#[cfg(feature = "xero")]
	pub use crate::xero::prelude::*;
}
