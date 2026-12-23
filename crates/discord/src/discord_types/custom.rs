//! Types that don't exist in twilight-model.
//!
//! These are specific to our implementation and cover outbound message bodies
//! and the [`IntoDiscordRequest`] trait that bridges typed request structs with
//! [`DiscordHttpClient`].

use beet::prelude::*;
use twilight_model::id::Id;
use twilight_model::id::marker::ChannelMarker;
use twilight_model::id::marker::GuildMarker;
use twilight_model::id::marker::MessageMarker;

// ---------------------------------------------------------------------------
// DiscordRequest / RequestBody
// ---------------------------------------------------------------------------

/// A fully-specified Discord REST API request, ready for
/// [`DiscordHttpClient`] to sign and send.
#[derive(Debug)]
pub struct DiscordRequest {
	pub method: HttpMethod,
	/// Path relative to the API base URL, e.g. `"channels/123/messages"`.
	pub path: String,
	/// What an error says was asked, a token left out,
	/// e.g. `"POST /channels/123/messages"`.
	pub action: String,
	pub body: RequestBody,
}

/// The body payload of a [`DiscordRequest`].
#[derive(Debug)]
pub enum RequestBody {
	/// No body (typical for GET / DELETE).
	None,
	/// A JSON-encoded body.
	Json(serde_json::Value),
	/// A JSON-encoded body and the files beside it, sent as a form.
	Form(Multipart),
}

// ---------------------------------------------------------------------------
// IntoDiscordRequest trait
// ---------------------------------------------------------------------------

/// Types that can be converted into a Discord REST API request.
///
/// The account's token is added by [`DiscordHttpClient::send`].
///
/// # Examples
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_discord::prelude::*;
/// # use twilight_model::channel::message::Message;
/// # use twilight_model::id::marker::*;
/// # async fn send(http: DiscordHttpClient, channel_id: Id<ChannelMarker>, some_message_id: Id<MessageMarker>) -> Result {
/// // CreateMessage stores the channel_id and body fields.
/// let msg = CreateMessage::new(channel_id)
///     .content("Hello!")
///     .reply_to(some_message_id);
///
/// let response: Message = http.send(msg).await?;
/// # Ok(())
/// # }
/// ```
pub trait IntoDiscordRequest {
	/// The type returned in the response body (e.g. `Message`, `()`, …).
	type Output: DeserializeOwned;

	/// Build the [`DiscordRequest`] from this value.
	fn into_discord_request(self) -> Result<DiscordRequest>;

	/// Whether Discord may be asked again when its answer was lost, where the
	/// request knows better than its method: a `POST` acts each time.
	fn resend(&self) -> Option<Resend> { None }

	/// Read the response body as [`Self::Output`].
	fn parse_response(response: &ApiResponse) -> Result<Self::Output> {
		response.json()
	}
}

// ---------------------------------------------------------------------------
// Helper functions (DRY utilities for IntoDiscordRequest impls)
// ---------------------------------------------------------------------------

/// Serialize a value into a [`RequestBody::Json`].
pub fn json_body<T: Serialize>(value: &T) -> Result<RequestBody> {
	RequestBody::Json(serde_json::to_value(value)?).xok()
}

/// Percent-encode a unicode emoji for use in reaction URLs.
/// Custom emoji in `name:id` format are returned as-is.
pub fn url_encode_emoji(emoji: &str) -> String {
	if emoji.contains(':') {
		// Custom emoji — no encoding needed.
		emoji.to_string()
	} else {
		use std::fmt::Write;
		let mut encoded = String::new();
		for byte in emoji.as_bytes() {
			write!(encoded, "%{:02X}", byte).unwrap();
		}
		encoded
	}
}

// ---------------------------------------------------------------------------
// Outbound message reference (used by CreateMessage body)
// ---------------------------------------------------------------------------

/// Simplified message reference for outbound messages.
///
/// Uses typed `Id<T>` markers for compile-time safety.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateMessageReference {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub message_id: Option<Id<MessageMarker>>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub channel_id: Option<Id<ChannelMarker>>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub guild_id: Option<Id<GuildMarker>>,
	#[serde(default)]
	pub fail_if_not_exists: bool,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
	use super::*;

	#[beet::test]
	fn json_body_serializes_value() {
		let body = json_body(&serde_json::json!({"content": "hi"})).unwrap();
		match body {
			RequestBody::Json(v) => {
				assert_eq!(v["content"], "hi");
			}
			_ => panic!("expected Json variant"),
		}
	}

	#[beet::test]
	fn url_encode_emoji_unicode() {
		// "👍" is U+1F44D → UTF-8 bytes: F0 9F 91 8D
		let encoded = url_encode_emoji("👍");
		assert_eq!(encoded, "%F0%9F%91%8D");
	}

	#[beet::test]
	fn url_encode_emoji_custom() {
		let encoded = url_encode_emoji("blobcat:123456789");
		assert_eq!(encoded, "blobcat:123456789");
	}

	#[beet::test]
	fn create_message_reference_serializes() {
		let reference = CreateMessageReference {
			message_id: Some(Id::new(12345)),
			channel_id: None,
			guild_id: None,
			fail_if_not_exists: false,
		};
		let json = serde_json::to_string(&reference).unwrap();
		assert!(json.contains("\"message_id\":\"12345\""));
		assert!(!json.contains("channel_id"));
		assert!(!json.contains("guild_id"));
	}
}
