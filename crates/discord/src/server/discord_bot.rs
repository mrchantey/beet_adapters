//! [`DiscordBot`], who a [`DiscordServer`] connected as.
use crate::prelude::*;
use beet::prelude::*;
use twilight_model::gateway::payload::incoming::Ready;
use twilight_model::id::marker::ApplicationMarker;

/// The bot a [`DiscordServer`] connected as, inserted on the server once
/// Discord is ready, so a route reads it through its ancestors.
#[derive(Debug, Clone, Component)]
pub struct DiscordBot {
	/// The bot's own user.
	user_id: Id<UserMarker>,
	/// The bot's username, not unique.
	name: String,
	/// The application the bot belongs to, which slash commands are
	/// registered for.
	application_id: Id<ApplicationMarker>,
	/// When the gateway was ready.
	connected: Instant,
}

impl DiscordBot {
	/// The bot `ready` names, connected now.
	pub fn new(ready: &Ready) -> Self {
		Self {
			user_id: ready.user.id,
			name: ready.user.name.clone(),
			application_id: ready.application.id,
			connected: Instant::now(),
		}
	}

	/// The bot's own user.
	pub fn user_id(&self) -> Id<UserMarker> { self.user_id }
	/// The bot's username, not unique.
	pub fn name(&self) -> &str { &self.name }
	/// The application the bot belongs to.
	pub fn application_id(&self) -> Id<ApplicationMarker> {
		self.application_id
	}
	/// When the gateway was ready.
	pub fn connected(&self) -> Instant { self.connected }

	/// Whether `channel` is named after the bot, ie `#my-bot`, the channel
	/// it answers every message in.
	pub fn owns_channel(&self, channel: &Channel) -> bool {
		channel
			.name
			.as_deref()
			.is_some_and(|name| name.eq_ignore_ascii_case(&self.name))
	}

	/// `content` with the bot's mentions removed and trimmed, the words
	/// addressed to it.
	pub fn strip_mention(&self, content: &str) -> String {
		content
			.replace(&format!("<@{}>", self.user_id), "")
			.replace(&format!("<@!{}>", self.user_id), "")
			.trim()
			.to_string()
	}
}

#[cfg(test)]
impl DiscordBot {
	/// A bot named `beetbot`, for tests.
	pub(crate) fn fixture() -> Self {
		Self {
			user_id: Id::new(42),
			name: "beetbot".into(),
			application_id: Id::new(7),
			connected: Instant::now(),
		}
	}

	/// A guild message by a person, for tests.
	pub(crate) fn message_fixture(
		content: &str,
	) -> twilight_model::channel::message::Message {
		serde_json::from_value(serde_json::json!({
			"id": "1001",
			"channel_id": "2002",
			"guild_id": "3003",
			"author": { "id": "4004", "username": "billy", "discriminator": "0", "avatar": null },
			"content": content,
			"timestamp": "2026-12-21T00:00:00.000000+00:00",
			"edited_timestamp": null,
			"tts": false,
			"mention_everyone": false,
			"mentions": [],
			"mention_roles": [],
			"attachments": [],
			"embeds": [],
			"pinned": false,
			"type": 0
		}))
		.unwrap()
	}

	/// This bot as a message's mention, for tests.
	pub(crate) fn mention_fixture(
		&self,
	) -> twilight_model::channel::message::Mention {
		serde_json::from_value(serde_json::json!({
			"id": self.user_id.to_string(),
			"username": self.name,
			"discriminator": "0",
			"avatar": null,
			"bot": true,
			"public_flags": 0
		}))
		.unwrap()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[beet::test]
	fn strips_both_mention_spellings() {
		DiscordBot::fixture()
			.strip_mention("<@42> hi <@!42>")
			.xpect_eq("hi");
	}
}
