//! What the conversations of a Page or an Instagram account answer.
use crate::graph::*;
use beet::prelude::*;

/// The fields asked for of a
/// [Conversation](https://developers.facebook.com/docs/graph-api/reference/conversation),
/// which is between the business and one person.
#[derive(Deserialize)]
pub(crate) struct Conversation {
	pub id: SmolStr,
	/// When the last message was added.
	#[serde(deserialize_with = "GraphTime::deserialize")]
	pub updated_time: Timestamp,
	pub participants: Option<GraphPage<InboxPerson>>,
	/// The newest first.
	pub messages: Option<GraphPage<InboxMessage>>,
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
			InboxMessage::FIELDS
		)
	}
}

/// A person, a Page or an Instagram account. Its `email` is never read.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "PersonFields")]
pub(crate) struct InboxPerson {
	/// The business's own id, or a person's for this business alone.
	pub id: SmolStr,
	/// Their username on Instagram.
	pub name: Option<SmolStr>,
}

#[derive(Deserialize)]
struct PersonFields {
	id: Option<SmolStr>,
	/// What the owner of an Instagram token is known by in its conversations,
	/// its `id` being for the app alone
	/// ([Get started](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/get-started#fields)).
	user_id: Option<SmolStr>,
	name: Option<SmolStr>,
	username: Option<SmolStr>,
}

impl TryFrom<PersonFields> for InboxPerson {
	type Error = &'static str;
	fn try_from(fields: PersonFields) -> Result<Self, Self::Error> {
		Ok(Self {
			id: fields.user_id.or(fields.id).ok_or("a person has no id")?,
			name: fields.username.or(fields.name),
		})
	}
}

/// Who a token is of, in a list of one where the documentation of Instagram's
/// has it so.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum InboxOwner {
	Listed { data: Vec<InboxPerson> },
	Alone(InboxPerson),
}

impl InboxOwner {
	pub fn into_person(self) -> Result<InboxPerson> {
		match self {
			Self::Alone(person) => person.xok(),
			Self::Listed { data } => data
				.into_iter()
				.next()
				.ok_or_else(|| bevyhow!("the token is of nobody")),
		}
	}
}

/// The fields asked for of a
/// [Message](https://developers.facebook.com/docs/graph-api/reference/message),
/// each left out where it is empty.
#[derive(Deserialize)]
pub(crate) struct InboxMessage {
	pub id: SmolStr,
	#[serde(deserialize_with = "GraphTime::deserialize")]
	pub created_time: Timestamp,
	pub from: Option<InboxPerson>,
	#[serde(default)]
	pub message: String,
	pub reply_to: Option<InboxQuote>,
	pub attachments: Option<GraphPage<InboxAttachment>>,
	pub shares: Option<GraphPage<InboxShare>>,
}

#[derive(Deserialize)]
pub(crate) struct InboxQuote {
	/// `None` for what is no message, ie a story.
	pub mid: Option<SmolStr>,
}

impl InboxMessage {
	/// The fields of a share are named, as it is answered without any
	/// otherwise.
	pub const FIELDS: &'static str = "id,created_time,from,message,reply_to,\
		attachments,shares{name,type,url}";
}

/// A file of a message, or a sticker.
#[derive(Deserialize)]
pub(crate) struct InboxAttachment {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
	/// Documented for a Page's
	/// [`attachments` edge](https://developers.facebook.com/docs/graph-api/reference/message/attachments),
	/// and not among what the message's own field, which is read, lists.
	pub mime_type: Option<SmolStr>,
	/// As `mime_type`.
	pub size: Option<u64>,
	file_url: Option<Url>,
	image_data: Option<InboxPicture>,
	video_data: Option<InboxPicture>,
}

#[derive(Deserialize)]
struct InboxPicture {
	url: Option<Url>,
	#[serde(default)]
	render_as_sticker: bool,
}

impl InboxAttachment {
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
pub(crate) struct InboxShare {
	pub name: Option<SmolStr>,
	#[serde(rename = "type")]
	kind: Option<SmolStr>,
	url: Option<Url>,
}

impl InboxShare {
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
