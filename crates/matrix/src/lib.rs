#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod client;
mod link;
mod markup;
#[cfg(test)]
mod mock;
mod plugin;
mod posts;
mod product;
mod reader;
mod threads;
mod types;
mod verbs;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::client::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::types::MatrixInvite;
	pub use crate::verbs::*;
}
