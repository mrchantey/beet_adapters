//! What a Page's conversations answer.
use crate::graph::*;
use beet::prelude::*;

/// The fields asked for of a
/// [Conversation](https://developers.facebook.com/docs/graph-api/reference/conversation),
/// which is between a Page and one person.
#[derive(Deserialize)]
pub(super) struct Conversation {
	pub id: SmolStr,
	/// When the last message was added.
	#[serde(deserialize_with = "GraphTime::deserialize")]
	pub updated_time: Timestamp,
	pub participants: Option<GraphPage<MessengerPerson>>,
	/// The newest first.
	pub messages: Option<GraphPage<MessengerMessage>>,
}

impl Conversation {
	pub const FIELDS: &'static str = "id,updated_time,participants";
	/// How far back a message is told of: "you can only get details about the
	/// 20 most recent messages in the conversation"
	/// ([Conversations API](https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations#get-information-about-a-message)).
	pub const TOLD: usize = 20;

	/// [`FIELDS`](Self::FIELDS) and every message told of, in one call by
	/// [field expansion](https://developers.facebook.com/docs/graph-api/guides/field-expansion).
	pub fn fields_with_messages() -> String {
		format!(
			"{},messages.limit({}){{{}}}",
			Self::FIELDS,
			Self::TOLD,
			MessengerMessage::FIELDS
		)
	}
}

/// A person or a Page. Its `email` is never read.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct MessengerPerson {
	/// The Page's id, or a person's for this Page alone.
	pub id: SmolStr,
	pub name: Option<SmolStr>,
}

/// The fields asked for of a
/// [Message](https://developers.facebook.com/docs/graph-api/reference/message),
/// each left out where it is empty.
#[derive(Deserialize)]
pub(super) struct MessengerMessage {
	pub id: SmolStr,
	#[serde(deserialize_with = "GraphTime::deserialize")]
	pub created_time: Timestamp,
	pub from: Option<MessengerPerson>,
	#[serde(default)]
	pub message: String,
	pub reply_to: Option<MessengerQuote>,
	pub attachments: Option<GraphPage<MessengerAttachment>>,
	pub shares: Option<GraphPage<MessengerShare>>,
}

#[derive(Deserialize)]
pub(super) struct MessengerQuote {
	pub mid: SmolStr,
}

impl MessengerMessage {
	/// The fields of a share are named, as it is answered without any
	/// otherwise.
	pub const FIELDS: &'static str = "id,created_time,from,message,reply_to,\
		attachments,shares{name,type,url}";
}

/// A file of a message, or a sticker.
#[derive(Deserialize)]
pub(super) struct MessengerAttachment {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
	/// On no page, and read where it is there.
	pub mime_type: Option<SmolStr>,
	/// On no page either.
	pub size: Option<u64>,
	file_url: Option<Url>,
	image_data: Option<MessengerPicture>,
	video_data: Option<MessengerPicture>,
}

#[derive(Deserialize)]
struct MessengerPicture {
	url: Option<Url>,
	#[serde(default)]
	render_as_sticker: bool,
}

impl MessengerAttachment {
	/// Where it is for now, `None` for what is no file, ie a template.
	pub fn url(&self) -> Option<&Url> {
		self.file_url.as_ref().or_else(|| {
			[&self.image_data, &self.video_data]
				.into_iter()
				.flatten()
				.find_map(|picture| picture.url.as_ref())
		})
	}

	pub fn is_sticker(&self) -> bool {
		self.image_data
			.as_ref()
			.is_some_and(|picture| picture.render_as_sticker)
	}
}

/// Something shared from elsewhere, ie a reel.
#[derive(Deserialize)]
pub(super) struct MessengerShare {
	pub name: Option<SmolStr>,
	#[serde(rename = "type")]
	kind: Option<SmolStr>,
	url: Option<Url>,
}

impl MessengerShare {
	/// What a share with an address is of, a sticker being a share too.
	const KINDS: [&'static str; 4] = ["post", "reel", "ig_post", "ig_reel"];

	pub fn url(&self) -> Option<&Url> {
		self.url.as_ref().filter(|_| {
			self.kind
				.as_deref()
				.is_some_and(|kind| Self::KINDS.contains(&kind))
		})
	}
}
