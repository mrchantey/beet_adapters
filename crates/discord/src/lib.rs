//! Discord as a beet server: each message and slash command is a request to
//! the router beneath a [`DiscordServer`], answered back into Discord.
//!
//! - [`discord_types`]: the wire, custom types, builders and extension traits
//!   over `twilight-model`, and every rest api call as a typed request.
//! - [`discord_io`]: the gateway connection and [`DiscordHttpClient`].
//! - the server: [`DiscordServer`], its [`DiscordBot`], the [`DiscordArrival`]
//!   each request carries and the [`SlashCommands`] its routes become.
//!
//! Twilight types are imported from `twilight_model` directly, the prelude
//! bringing in the handful a route most often names, never `Message`, which
//! would shadow bevy's.
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

mod actions;
pub mod discord_io;
pub mod discord_types;
mod extra;
mod plugin;
mod server;

/// Exports the most commonly used items.
pub mod prelude {
	pub use crate::actions::*;
	pub use crate::discord_io::*;
	pub use crate::discord_types::CommandExt;
	pub use crate::discord_types::*;
	pub use crate::extra::*;
	pub use crate::plugin::*;
	pub use crate::server::message_ext;
	pub use crate::server::*;
	pub use twilight_model::application::interaction::Interaction;
	pub use twilight_model::channel::Channel;
	pub use twilight_model::id::Id;
	pub use twilight_model::id::marker::ChannelMarker;
	pub use twilight_model::id::marker::UserMarker;
	pub use twilight_model::user::User;
}
