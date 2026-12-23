//! [`DiscordArrival`], what a request a [`DiscordServer`] dispatched came from.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use twilight_model::channel::message::Message;
use twilight_model::id::marker::GuildMarker;

/// What a request a [`DiscordServer`] dispatched arrived from, stamped into
/// its [`extensions`](Request::extensions), so a route answering it reads the
/// channel, guild and author. A request built in process carries none.
#[derive(Debug, Clone)]
pub enum DiscordArrival {
	/// A message, a prefixed command or a conversation.
	Message(Arc<Message>),
	/// An interaction, a slash command.
	Interaction(Arc<Interaction>),
}

impl DiscordArrival {
	/// `request` carrying this arrival, replacing any it carried.
	pub fn stamp(self, mut request: Request) -> Request {
		request.extensions.insert(self);
		request
	}

	/// The arrival `request` carries, `None` for one no [`DiscordServer`]
	/// dispatched.
	pub fn of(request: &Request) -> Option<&Self> {
		request.extensions.get::<Self>()
	}

	/// The arrival `request` carries.
	///
	/// ## Errors
	///
	/// Errors when no [`DiscordServer`] dispatched it, naming `route`.
	pub fn expect<'a>(request: &'a Request, route: &str) -> Result<&'a Self> {
		Self::of(request).ok_or_else(|| {
			bevyhow!(
				"`{route}` answers only requests a DiscordServer dispatched"
			)
		})
	}

	/// The channel it arrived in.
	pub fn channel_id(&self) -> Option<Id<ChannelMarker>> {
		match self {
			Self::Message(message) => Some(message.channel_id),
			Self::Interaction(interaction) => {
				interaction.channel.as_ref().map(|channel| channel.id)
			}
		}
	}

	/// The guild it arrived in, `None` for a direct message.
	pub fn guild_id(&self) -> Option<Id<GuildMarker>> {
		match self {
			Self::Message(message) => message.guild_id,
			Self::Interaction(interaction) => interaction.guild_id,
		}
	}

	/// Who sent it.
	pub fn author(&self) -> Option<&User> {
		match self {
			Self::Message(message) => Some(&message.author),
			Self::Interaction(interaction) => interaction.author(),
		}
	}
}
