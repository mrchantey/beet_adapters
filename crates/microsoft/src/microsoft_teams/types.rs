//! What Graph writes of chats, channels and what is said in them, as its
//! [chat](https://learn.microsoft.com/en-us/graph/api/resources/chat),
//! [channel](https://learn.microsoft.com/en-us/graph/api/resources/channel) and
//! [chatMessage](https://learn.microsoft.com/en-us/graph/api/resources/chatmessage)
//! have it.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The person signed in.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TeamsMe {
	pub id: SmolStr,
	pub display_name: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsChat {
	pub id: SmolStr,
	/// What a group is called, none on a chat of two.
	pub topic: Option<SmolStr>,
	/// `oneOnOne`, `group` or `meeting`.
	pub chat_type: SmolStr,
	/// Only where it is expanded, and not always then.
	pub members: Option<Vec<TeamsMember>>,
	pub last_message_preview: Option<TeamsPreview>,
	pub viewpoint: Option<TeamsViewpoint>,
}

impl TeamsChat {
	pub const DIRECT: &'static str = "oneOnOne";

	pub fn is_direct(&self) -> bool { self.chat_type == Self::DIRECT }

	pub fn kind(&self) -> VendorThreadKind {
		match self.chat_type.as_str() {
			Self::DIRECT => VendorThreadKind::Direct,
			"group" | "meeting" => VendorThreadKind::Group,
			other => VendorThreadKind::Unknown(other.into()),
		}
	}

	/// When something was last said in it, `None` where nothing was.
	pub fn spoken(&self) -> Option<Timestamp> {
		TeamsMessage::time(
			&self.last_message_preview.as_ref()?.created_date_time,
		)
	}
}

/// The last message of a chat.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsPreview {
	pub created_date_time: Option<SmolStr>,
}

/// How a chat stands for the person signed in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsViewpoint {
	pub last_message_read_date_time: Option<SmolStr>,
}

/// Somebody in a chat or a channel.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsMember {
	/// Of the person, `id` being that of the membership. None for one who is
	/// no user, ie joined by telephone.
	pub user_id: Option<SmolStr>,
	pub display_name: Option<SmolStr>,
	pub tenant_id: Option<SmolStr>,
}

/// A team, or a channel of one.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsPlaceName {
	pub id: SmolStr,
	pub display_name: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsMessage {
	/// Unique within its chat, its channel or the replies it is one of.
	pub id: SmolStr,
	/// `message`, else something nobody said, ie `systemEventMessage`.
	pub message_type: SmolStr,
	pub created_date_time: Option<SmolStr>,
	/// Moved by an edit, a deletion and a reaction alike.
	pub last_modified_date_time: Option<SmolStr>,
	pub last_edited_date_time: Option<SmolStr>,
	pub deleted_date_time: Option<SmolStr>,
	/// The title of a channel's post.
	pub subject: Option<String>,
	pub from: Option<TeamsFrom>,
	pub body: TeamsBody,
	/// Kept as they are, an edit writing them again.
	pub attachments: Option<Vec<serde_json::Value>>,
	pub mentions: Option<Vec<TeamsMention>>,
	/// Those beneath a channel's post, only where they are expanded.
	pub replies: Option<Vec<TeamsMessage>>,
	#[serde(rename = "replies@odata.nextLink")]
	pub more_replies: Option<SmolStr>,
}

impl TeamsMessage {
	pub fn time(text: &Option<SmolStr>) -> Option<Timestamp> {
		text.as_deref().and_then(Timestamp::parse_rfc3339)
	}

	/// Whether somebody said it and it still stands, a message deleted being
	/// listed still, without its words.
	pub fn is_said(&self) -> bool {
		self.is_message() && self.deleted_date_time.is_none()
	}

	/// Whether somebody said it, however it stands now.
	pub fn is_message(&self) -> bool {
		self.message_type == "message"
			&& self.from.as_ref().is_some_and(|from| from.who().is_some())
	}

	/// The id of the person who said it, `None` for an app's.
	pub fn user(&self) -> Option<&SmolStr> {
		self.from.as_ref()?.user.as_ref()?.id.as_ref()
	}

	pub fn created(&self) -> Option<Timestamp> {
		Self::time(&self.created_date_time)
	}

	/// When it was last changed in any way.
	pub fn modified(&self) -> Option<Timestamp> {
		Self::time(&self.last_modified_date_time).max(self.created())
	}

	/// When it or a reply beneath it was last changed.
	pub fn chain_modified(&self) -> Option<Timestamp> {
		self.replies
			.iter()
			.flatten()
			.map(Self::modified)
			.fold(self.modified(), Option::max)
	}

	pub fn attached(&self) -> impl Iterator<Item = TeamsAttachment> {
		self.attachments
			.iter()
			.flatten()
			// one that will not read is not of a kind known here
			.filter_map(|attachment| {
				TeamsAttachment::deserialize(attachment).ok()
			})
	}
}

/// Who said something, one of them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct TeamsFrom {
	pub user: Option<TeamsIdentity>,
	pub application: Option<TeamsIdentity>,
	pub device: Option<TeamsIdentity>,
}

impl TeamsFrom {
	pub fn who(&self) -> Option<&TeamsIdentity> {
		[&self.user, &self.application, &self.device]
			.into_iter()
			.flatten()
			.find(|identity| identity.id.is_some())
	}
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsIdentity {
	pub id: Option<SmolStr>,
	pub display_name: Option<SmolStr>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsBody {
	/// `text` or `html`.
	pub content_type: SmolStr,
	pub content: Option<String>,
}

impl TeamsBody {
	pub fn content(&self) -> &str { self.content.as_deref().unwrap_or("") }
	pub fn is_html(&self) -> bool { self.content_type != "text" }
}

/// Whom `<at id="0">` in a body names.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsMention {
	pub id: i64,
	pub mentioned: Option<TeamsFrom>,
}

impl TeamsMention {
	/// The person named, `None` for a channel, a tag or an app.
	pub fn user(&self) -> Option<&TeamsIdentity> {
		self.mentioned.as_ref()?.user.as_ref()
	}
}

/// What `<attachment id="..">` in a body stands for
/// ([chatMessageAttachment](https://learn.microsoft.com/en-us/graph/api/resources/chatmessageattachment)).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TeamsAttachment {
	pub id: Option<SmolStr>,
	pub content_type: Option<SmolStr>,
	pub content_url: Option<SmolStr>,
	/// Json for a kind that holds more.
	pub content: Option<String>,
	pub name: Option<SmolStr>,
}

impl TeamsAttachment {
	/// A link to a file kept elsewhere.
	pub const FILE: &'static str = "reference";
	/// A message of the same chat, answered.
	const QUOTED: &'static str = "messageReference";
	/// A message of any other, passed on.
	const FORWARDED: &'static str = "forwardedMessageReference";

	fn is_of(&self, kind: &str) -> bool {
		self.content_type.as_deref() == Some(kind)
	}

	/// The url and name of the file it is.
	pub fn file(&self) -> Option<(&SmolStr, Option<&SmolStr>)> {
		self.content_url
			.as_ref()
			.filter(|_| self.is_of(Self::FILE))
			.map(|url| (url, self.name.as_ref()))
	}

	fn held<T: DeserializeOwned>(&self, kind: &str) -> Option<T> {
		self.content
			.as_deref()
			.filter(|_| self.is_of(kind))
			.and_then(|content| serde_json::from_str(content).ok())
	}

	/// The message it answers.
	pub fn quoted(&self) -> Option<TeamsQuoted> { self.held(Self::QUOTED) }

	/// The body of the message it passes on.
	pub fn forwarded(&self) -> Option<String> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Forwarded {
			original_message_content: Option<String>,
		}
		self.held::<Forwarded>(Self::FORWARDED)?
			.original_message_content
	}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TeamsQuoted {
	pub message_id: SmolStr,
	#[serde(default)]
	pub message_sender: Option<TeamsFrom>,
}

/// A file or folder in OneDrive or SharePoint
/// ([driveItem](https://learn.microsoft.com/en-us/graph/api/resources/driveitem)).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TeamsDriveItem {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
	/// Holds the GUID a message names it by.
	pub e_tag: Option<SmolStr>,
	pub web_dav_url: Option<SmolStr>,
	pub parent_reference: Option<TeamsDriveParent>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TeamsDriveParent {
	pub drive_id: Option<SmolStr>,
}
