#![doc = include_str!("../README.md")]
// a page opens no connection, and what only one would use is still checked there
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod api;
mod command;
mod feed;
mod folder;
mod headers;
mod ids;
mod mail;
#[cfg(test)]
mod mock;
mod plugin;
mod product;
mod reader;
mod reply;
mod search;
mod server;
mod submission;
mod transport;
#[cfg(not(target_arch = "wasm32"))]
mod wire;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::reader::*;
}
