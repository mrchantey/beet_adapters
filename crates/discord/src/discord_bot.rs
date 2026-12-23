//! [`DiscordBot`], who a [`DiscordAccount`] is.
use crate::prelude::*;
use beet::prelude::*;
use twilight_model::user::CurrentUser;

/// The bot a [`Discord`] tag is signed in as, inserted on the tag once its
/// gateway is ready, so a route reads it off the tag its [`DiscordArrival`]
/// came by.
#[derive(Debug, Clone, Component)]
pub struct DiscordBot {
	/// The bot's own user.
	user_id: Id<UserMarker>,
	/// The bot's username, not unique.
	name: SmolStr,
	/// When this run first heard who it is.
	connected: Instant,
}

impl DiscordBot {
	/// The bot `user` is, connected now.
	pub fn new(user: &CurrentUser) -> Self {
		Self {
			user_id: user.id,
			name: user.name.as_str().into(),
			connected: Instant::now(),
		}
	}

	/// The bot's own user.
	pub fn user_id(&self) -> Id<UserMarker> { self.user_id }
	/// The bot's username, not unique.
	pub fn name(&self) -> &str { &self.name }
	/// When this run first heard who it is, its gateway being ready then.
	pub fn connected(&self) -> Instant { self.connected }

	/// Whether `channel` is named after the bot, ie `#my-bot`, the channel
	/// it answers every message in.
	pub fn owns_channel(&self, channel: &Channel) -> bool {
		channel
			.name
			.as_deref()
			.is_some_and(|name| name.eq_ignore_ascii_case(&self.name))
	}
}
