//! What Google Chat writes, by its
//! [reference](https://developers.google.com/workspace/chat/api/reference/rest).
use super::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Google's names as the contract's ids.
pub(super) struct ChatIds;

impl ChatIds {
	/// A space, or one thread of it.
	pub fn thread(space: &str, thread: Option<&str>) -> Result<VendorThreadId> {
		match thread {
			Some(thread) => VendorThreadId::from_parts(&[space, thread]),
			None => VendorThreadId::from_parts(&[space]),
		}
	}
	/// The space of a thread, and which of its threads.
	pub fn place(id: &VendorThreadId) -> Result<(SmolStr, Option<SmolStr>)> {
		let mut parts = id.parts().into_iter();
		match (parts.next(), parts.next(), parts.next()) {
			(Some(space), thread, None) => (space, thread).xok(),
			_ => {
				bevybail!("`{id}` is no thread of Google Chat's, ie `AAQA1b2`")
			}
		}
	}
	pub fn actor(user: &str) -> Result<ActorId> {
		VendorActor::id(GoogleChat::ID, user)
	}
	/// The person `actor` is, by their id or address.
	pub fn user(actor: &ActorId) -> Result<SmolStr> {
		let user = VendorActor::vendor_id(GoogleChat::ID, actor)?;
		let is_plain = user
			.chars()
			.all(|char| char.is_ascii_alphanumeric() || "@._+-".contains(char));
		match is_plain && user != "all" {
			true => user.xok(),
			false => bevybail!("`{actor}` is nobody in Google Chat"),
		}
	}
	/// The last part of a name, ie `AAQA1b2` of `spaces/AAQA1b2`.
	pub fn last(name: &str) -> &str { name.rsplit('/').next().unwrap_or(name) }
	pub fn time(time: &str) -> Result<Timestamp> {
		Timestamp::parse_iso8601(time)
			.ok_or_else(|| bevyhow!("`{time}` is no time of Google's"))
	}
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces>
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatSpace {
	pub name: SmolStr,
	pub display_name: Option<SmolStr>,
	#[serde(default)]
	pub space_type: SmolStr,
	/// Whether it is between a person and one bot.
	#[serde(default)]
	pub single_user_bot_dm: bool,
	/// When its last message was made.
	pub last_active_time: Option<String>,
}

impl ChatSpace {
	pub fn id(&self) -> &str { ChatIds::last(&self.name) }
	pub fn is_direct(&self) -> bool { self.space_type == "DIRECT_MESSAGE" }
	pub fn kind(&self) -> VendorThreadKind {
		match self.space_type.as_str() {
			"SPACE" => VendorThreadKind::Channel,
			"GROUP_CHAT" => VendorThreadKind::Group,
			"DIRECT_MESSAGE" => VendorThreadKind::Direct,
			other => VendorThreadKind::Unknown(other.into()),
		}
	}
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/User>
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatUser {
	pub name: SmolStr,
	/// Only of a member, or somebody the account has met.
	pub display_name: Option<SmolStr>,
	#[serde(default)]
	pub r#type: SmolStr,
}

impl ChatUser {
	pub fn id(&self) -> &str { ChatIds::last(&self.name) }
	pub fn is_bot(&self) -> bool { self.r#type == "BOT" }
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages>
///
/// The payload of an event about one gone since is empty, so every field may be
/// missing.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ChatMessage {
	pub name: SmolStr,
	pub sender: Option<ChatUser>,
	pub create_time: String,
	/// Of one that was edited.
	pub last_update_time: Option<String>,
	pub delete_time: Option<String>,
	pub text: String,
	/// The text with its marks, in the syntax asked for.
	pub formatted_text: String,
	/// What stands for its cards.
	pub fallback_text: String,
	pub annotations: Vec<ChatAnnotation>,
	pub thread: Option<ChatNamed>,
	/// Whether it is in a thread beneath another, and not in the space itself.
	pub thread_reply: bool,
	pub attachment: Vec<ChatAttachment>,
	pub attached_gifs: Vec<ChatGif>,
	pub quoted_message_metadata: Option<ChatQuote>,
}

impl ChatMessage {
	pub fn id(&self) -> &str { ChatIds::last(&self.name) }
	pub fn thread_id(&self) -> Option<&str> {
		self.thread
			.as_ref()
			.map(|thread| ChatIds::last(&thread.name))
			.filter(|thread| !thread.is_empty())
	}
	/// The thread it is in, where that is not the space itself.
	pub fn beneath(&self) -> Option<&str> {
		self.thread_id().filter(|_| self.thread_reply)
	}
	/// Whether it holds anything said.
	pub fn is_said(&self) -> bool {
		self.sender.is_some()
			&& self.delete_time.is_none()
			&& !(self.text.is_empty()
				&& self.fallback_text.is_empty()
				&& self.attachment.is_empty()
				&& self.attached_gifs.is_empty())
	}
	/// Its latest version, by which it is quoted.
	pub fn version(&self) -> &str {
		self.last_update_time
			.as_deref()
			.unwrap_or(&self.create_time)
	}
	/// The message it quotes, never one it forwards.
	pub fn quoted(&self) -> Option<&str> {
		self.quoted_message_metadata
			.as_ref()
			.filter(|quote| quote.quote_type != "FORWARD")
			.map(|quote| ChatIds::last(&quote.name))
	}
	/// The people it mentions.
	pub fn mentioned(&self) -> impl Iterator<Item = &ChatUser> {
		self.annotations
			.iter()
			.filter_map(|annotation| annotation.user_mention.as_ref())
			.filter_map(|mention| mention.user.as_ref())
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct ChatNamed {
	#[serde(default)]
	pub name: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct ChatGif {
	#[serde(default)]
	pub uri: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatQuote {
	pub name: SmolStr,
	#[serde(default)]
	pub quote_type: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatAnnotation {
	pub user_mention: Option<ChatMention>,
	pub custom_emoji_metadata: Option<ChatEmojiMetadata>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct ChatMention {
	pub user: Option<ChatUser>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatEmojiMetadata {
	pub custom_emoji: Option<ChatEmoji>,
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/customEmojis>
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatEmoji {
	#[serde(default)]
	pub name: SmolStr,
	/// Between colons, ie `:smiley-cat:`.
	pub emoji_name: Option<SmolStr>,
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages.attachments>
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatAttachment {
	pub content_name: Option<SmolStr>,
	pub content_type: Option<String>,
	pub attachment_data_ref: Option<ChatDataRef>,
	pub drive_data_ref: Option<ChatDriveRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatDataRef {
	pub resource_name: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatDriveRef {
	pub drive_file_id: SmolStr,
}

impl ChatAttachment {
	/// What the reference of a file kept in Drive begins with.
	pub const DRIVE: &'static str = "drive:";

	pub fn vendor_file(&self) -> VendorFile {
		let reference = match (&self.attachment_data_ref, &self.drive_data_ref)
		{
			(_, Some(drive)) => {
				format!("{}{}", Self::DRIVE, drive.drive_file_id).into()
			}
			(Some(data), None) => {
				data.resource_name.clone().unwrap_or_default()
			}
			(None, None) => default(),
		};
		VendorFile {
			reference,
			name: self.content_name.clone(),
			media_type: self
				.content_type
				.as_deref()
				.filter(|media_type| !media_type.is_empty())
				.map(MediaType::from_content_type),
			// no field says it
			size: None,
		}
	}
}

/// A page of [`ChatSpace`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatSpaces {
	#[serde(default)]
	pub spaces: Vec<ChatSpace>,
	pub next_page_token: Option<String>,
}

/// A page of [`ChatMessage`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatMessages {
	#[serde(default)]
	pub messages: Vec<ChatMessage>,
	pub next_page_token: Option<String>,
}

/// A page of who is in a space.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatMembers {
	#[serde(default)]
	pub memberships: Vec<ChatMembership>,
	pub next_page_token: Option<String>,
}

/// One person or bot, a Google Group having no `member`.
#[derive(Debug, Deserialize)]
pub(super) struct ChatMembership {
	pub member: Option<ChatUser>,
}

/// A page of [`ChatEvent`], the oldest first.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatEvents {
	#[serde(default)]
	pub space_events: Vec<ChatEvent>,
	pub next_page_token: Option<String>,
}

/// <https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.spaceEvents>
///
/// Several of one kind close together come as one of its batch type.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ChatEvent {
	pub event_time: String,
	message_created_event_data: Option<ChatEventData>,
	message_updated_event_data: Option<ChatEventData>,
	message_deleted_event_data: Option<ChatEventData>,
	message_batch_created_event_data: ChatEventBatch,
	message_batch_updated_event_data: ChatEventBatch,
	message_batch_deleted_event_data: ChatEventBatch,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ChatEventData {
	message: ChatMessage,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ChatEventBatch {
	messages: Vec<ChatEventData>,
}

/// What happened to a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChatEventKind {
	Created,
	Updated,
	Deleted,
}

impl ChatEventKind {
	pub const ALL: [&'static str; 3] = [
		"google.workspace.chat.message.v1.created",
		"google.workspace.chat.message.v1.updated",
		"google.workspace.chat.message.v1.deleted",
	];
}

impl ChatEvent {
	/// Each message it tells of, those gone since left out.
	pub fn into_messages(self) -> Vec<(ChatEventKind, ChatMessage)> {
		[
			(
				ChatEventKind::Created,
				self.message_created_event_data,
				self.message_batch_created_event_data,
			),
			(
				ChatEventKind::Updated,
				self.message_updated_event_data,
				self.message_batch_updated_event_data,
			),
			(
				ChatEventKind::Deleted,
				self.message_deleted_event_data,
				self.message_batch_deleted_event_data,
			),
		]
		.into_iter()
		.flat_map(|(kind, one, batch)| {
			one.into_iter()
				.chain(batch.messages)
				.map(move |data| (kind, data.message))
		})
		.filter(|(_, message)| !message.name.is_empty())
		.collect()
	}
}
