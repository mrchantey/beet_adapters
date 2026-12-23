//! Discord as Beet's `VendorThreads`: a bot's channels, threads and direct
//! messages, read and written in one shape with every other product's.
//!
//! - [`Discord`]: the tag of one bot's [`DiscordAccount`], landing its
//!   `VendorThreads` and a feed of its `posts`, told of over the gateway.
//! - [`DiscordCommands`]: a router's routes answered as slash commands and `!`
//!   commands, each request carrying its [`DiscordArrival`].
//! - [`discord_types`]: the wire, builders and extension traits over
//!   `twilight-model`, and every rest api call as a typed request the
//!   [`DiscordHttpClient`] sends.
//!
//! Twilight types are imported from `twilight_model` directly, the prelude
//! bringing in the handful a route most often names, never `Message`, which
//! would shadow bevy's.
//!
//! [`Discord`]: prelude::Discord
//! [`DiscordAccount`]: prelude::DiscordAccount
//! [`DiscordArrival`]: prelude::DiscordArrival
//! [`DiscordCommands`]: prelude::DiscordCommands
//! [`DiscordHttpClient`]: prelude::DiscordHttpClient
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod account;
mod actions;
mod client;
mod commands;
mod discord_bot;
pub mod discord_types;
mod extra;
mod gateway;
mod link;
mod markup;
#[cfg(test)]
mod mock;
mod plugin;
mod posts;
mod product;
mod reader;
mod vendor_threads;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::account::*;
	pub use crate::actions::*;
	pub use crate::client::*;
	pub use crate::commands::*;
	pub use crate::discord_bot::*;
	pub use crate::discord_types::CommandExt;
	pub use crate::discord_types::*;
	pub use crate::extra::*;
	pub(crate) use crate::gateway::*;
	pub(crate) use crate::link::*;
	pub(crate) use crate::markup::*;
	pub use crate::plugin::*;
	pub(crate) use crate::posts::*;
	pub use crate::product::*;
	pub(crate) use crate::reader::*;
	pub(crate) use crate::vendor_threads::*;
	pub use twilight_model::application::interaction::Interaction;
	pub use twilight_model::channel::Channel;
	pub use twilight_model::id::Id;
	pub use twilight_model::id::marker::ChannelMarker;
	pub use twilight_model::id::marker::UserMarker;
	pub use twilight_model::user::User;
}
