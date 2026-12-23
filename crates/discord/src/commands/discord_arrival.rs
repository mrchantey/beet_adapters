//! [`DiscordArrival`], what a command's request came from.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use twilight_model::channel::message::Message;
use twilight_model::id::marker::GuildMarker;

/// What the request of a [`DiscordCommands`] arrived from, stamped into its
/// [`extensions`](Request::extensions), so a route answering it reads the
/// channel, guild and author, and reaches Discord by the tag. A request built
/// in process carries none.
#[derive(Debug, Clone)]
pub struct DiscordArrival {
	tag: AsyncEntity,
	command: DiscordCommand,
}

/// What Discord sent.
#[derive(Debug, Clone)]
pub enum DiscordCommand {
	/// A message, opening with the prefix.
	Message(Arc<Message>),
	/// An interaction, a slash command.
	Interaction(Arc<Interaction>),
}

impl DiscordArrival {
	/// The arrival of `command` by the [`Discord`] of `tag`.
	pub fn new(tag: AsyncEntity, command: DiscordCommand) -> Self {
		Self { tag, command }
	}

	/// `request` carrying this arrival, replacing any it carried.
	pub fn stamp(self, mut request: Request) -> Request {
		request.extensions.insert(self);
		request
	}

	/// The arrival `request` carries, `None` for one no [`DiscordCommands`]
	/// made.
	pub fn of(request: &Request) -> Option<&Self> {
		request.extensions.get::<Self>()
	}

	/// The arrival `request` carries.
	///
	/// ## Errors
	///
	/// Errors when no [`DiscordCommands`] made it, naming `route`.
	pub fn expect<'a>(request: &'a Request, route: &str) -> Result<&'a Self> {
		Self::of(request).ok_or_else(|| {
			bevyhow!("`{route}` answers only a command given in Discord")
		})
	}

	/// The [`Discord`] it came by, holding its [`DiscordHttpClient`] and its
	/// [`DiscordBot`].
	pub fn tag(&self) -> &AsyncEntity { &self.tag }

	/// What Discord sent.
	pub fn command(&self) -> &DiscordCommand { &self.command }

	/// The channel it arrived in.
	pub fn channel_id(&self) -> Option<Id<ChannelMarker>> {
		match &self.command {
			DiscordCommand::Message(message) => Some(message.channel_id),
			DiscordCommand::Interaction(interaction) => {
				interaction.channel.as_ref().map(|channel| channel.id)
			}
		}
	}

	/// The guild it arrived in, `None` for a direct message.
	pub fn guild_id(&self) -> Option<Id<GuildMarker>> {
		match &self.command {
			DiscordCommand::Message(message) => message.guild_id,
			DiscordCommand::Interaction(interaction) => interaction.guild_id,
		}
	}

	/// Who sent it.
	pub fn author(&self) -> Option<&User> {
		match &self.command {
			DiscordCommand::Message(message) => Some(&message.author),
			DiscordCommand::Interaction(interaction) => interaction.author(),
		}
	}
}
