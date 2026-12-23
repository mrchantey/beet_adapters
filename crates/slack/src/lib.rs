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
mod socket;
mod types;
mod vendor_threads;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::client::*;
	pub(crate) use crate::link::*;
	pub(crate) use crate::markup::*;
	pub use crate::plugin::*;
	pub(crate) use crate::posts::*;
	pub use crate::product::*;
	pub(crate) use crate::reader::*;
	pub(crate) use crate::socket::*;
	pub(crate) use crate::types::*;
	pub(crate) use crate::vendor_threads::*;
}
