#![doc = include_str!("../README.md")]
#[cfg(test)]
beet::test_main!();

mod atom;
mod client;
mod date;
mod document;
mod feed;
mod hook;
mod json_feed;
mod markup;
#[cfg(test)]
mod mock;

mod plugin;
mod product;
mod rss;
mod source;
mod text;
mod types;
mod verbs;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::client::*;
	pub use crate::plugin::*;
	pub use crate::product::*;
	pub use crate::types::*;
	pub use crate::verbs::*;
}
