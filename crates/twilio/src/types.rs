//! What the Conversations API holds, as far as it is read.
use beet::prelude::*;

/// <https://www.twilio.com/docs/conversations-classic/api/conversation-resource>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioConversation {
	pub sid: SmolStr,
	#[serde(default)]
	pub friendly_name: Option<SmolStr>,
	#[serde(with = "timestamp_iso8601")]
	pub date_created: Timestamp,
}

/// <https://www.twilio.com/docs/conversations-classic/api/conversation-message-resource>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioMessage {
	pub sid: SmolStr,
	#[serde(default)]
	pub author: Option<SmolStr>,
	#[serde(default)]
	pub body: Option<String>,
	#[serde(default)]
	pub media: Option<Vec<TwilioMedia>>,
	/// The one of the conversation who said it, `None` for a program that is
	/// not in it.
	#[serde(default)]
	pub participant_sid: Option<SmolStr>,
	#[serde(with = "timestamp_iso8601")]
	pub date_created: Timestamp,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioMedia {
	pub sid: SmolStr,
	#[serde(default)]
	pub content_type: Option<SmolStr>,
	#[serde(default)]
	pub filename: Option<SmolStr>,
	#[serde(default)]
	pub size: Option<u64>,
}

/// <https://www.twilio.com/docs/conversations-classic/api/conversation-participant-resource>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioParticipant {
	pub sid: SmolStr,
	/// Of somebody in the account's own chat.
	#[serde(default)]
	pub identity: Option<SmolStr>,
	#[serde(default)]
	pub messaging_binding: Option<TwilioBinding>,
}

/// How somebody not in the account's own chat is written to.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioBinding {
	/// Whose it is, ie `+15558675310` or `whatsapp:+15558675310`.
	#[serde(default)]
	pub address: Option<SmolStr>,
	/// The account's own that they write to.
	#[serde(default)]
	pub proxy_address: Option<SmolStr>,
}

/// <https://www.twilio.com/docs/conversations-classic/api/participant-conversation-resource>
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TwilioMembership {
	pub conversation_sid: SmolStr,
	pub conversation_state: SmolStr,
	#[serde(default)]
	pub conversation_friendly_name: Option<SmolStr>,
	#[serde(default)]
	pub participant_messaging_binding: Option<TwilioBinding>,
}

impl TwilioParticipant {
	/// Whoever is written to outside of Twilio, who keeps what they were sent.
	pub fn texted(&self) -> Option<&str> {
		match self.identity {
			Some(_) => None,
			None => self.messaging_binding.as_ref()?.address.as_deref(),
		}
	}

	/// What a message of theirs has as its author.
	pub fn author(&self) -> &str {
		self.identity
			.as_deref()
			.or_else(|| self.texted())
			.unwrap_or(&self.sid)
	}
}
