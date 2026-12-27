//! The folders, searches and messages of a mailbox.
use beet::exports::bytes::Bytes;
use beet::prelude::*;

vendor_ids! {
	/// Replaced by a move.
	pub struct MailId;
	/// A message not yet sent, as the mailbox keeps it.
	pub struct DraftId;
	/// The vendor's own grouping of a mail and its replies, never a Beet thread.
	pub struct MailThreadId;
	pub struct FolderId;
}

/// An RFC 5322 `Message-ID` without its angle brackets.
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	PartialOrd,
	Ord,
	Hash,
	Reflect,
	StringPrimitive,
	Serialize,
	Deserialize,
)]
#[serde(try_from = "SmolStr", into = "SmolStr")]
pub struct MailMessageId(SmolStr);

impl MailMessageId {
	/// Reads one with or without its brackets. Errors where it is empty or
	/// holds a space or a line break, which would forge a header.
	pub fn parse(id: &str) -> Result<Self> {
		let id = id.trim();
		let id = id
			.strip_prefix('<')
			.and_then(|id| id.strip_suffix('>'))
			.unwrap_or(id);
		if id.is_empty()
			|| id.chars().any(|char| {
				char.is_whitespace()
					|| char.is_control()
					|| matches!(char, '<' | '>')
			}) {
			bevybail!("`{id}` is no `Message-ID`");
		}
		Self(id.into()).xok()
	}
}

/// Whom a mail is from or to, as its header writes them: an address, and a name
/// beside it that anybody may claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct MailboxAddress {
	#[serde(default)]
	pub name: Option<SmolStr>,
	pub address: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MailFolder {
	pub id: FolderId,
	/// The names from the root, ie `["Notifications", "GitHub"]`.
	pub path: Vec<SmolStr>,
	/// `None` for a person's own.
	pub role: Option<FolderRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum FolderRole {
	Inbox,
	Archive,
	Drafts,
	Sent,
	Junk,
	Trash,
	Unknown(SmolStr),
}

/// In a route `inbox` is a role and `id:Label_7` an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum FolderRef {
	Role(FolderRole),
	Id(FolderId),
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum MailMark {
	Read,
	Flagged,
}

/// Conditions a message must all meet, matched as the product matches words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default)]
pub struct MailSearch {
	/// `None` is everywhere but Junk and Trash, Inbox by default.
	pub folder: Option<FolderRef>,
	pub from: Option<SmolStr>,
	pub to: Option<SmolStr>,
	pub subject: Option<SmolStr>,
	pub text: Option<SmolStr>,
	pub unread: bool,
	pub received: Option<TimeRange>,
}

impl Default for MailSearch {
	fn default() -> Self {
		Self {
			folder: Some(FolderRef::Role(FolderRole::Inbox)),
			from: None,
			to: None,
			subject: None,
			text: None,
			unread: false,
			received: None,
		}
	}
}

/// Where a message is and how it is marked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MailState {
	pub id: MailId,
	pub thread: Option<MailThreadId>,
	/// Every folder holding it, one but on Gmail.
	pub folders: Vec<FolderId>,
	pub received: Timestamp,
	pub read: bool,
	pub flagged: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MailSummary {
	pub state: MailState,
	pub message_id: Option<MailMessageId>,
	pub from: Vec<MailboxAddress>,
	pub to: Vec<MailboxAddress>,
	pub subject: String,
	pub preview: Option<String>,
}

/// A message as the vendor holds it, not yet read.
#[derive(Debug, Clone)]
pub struct MimeMail {
	pub state: MailState,
	pub mime: Bytes,
}

/// A whole message a mailbox holds, parsed by the core.
#[derive(Debug, Clone)]
pub struct MailboxMessage {
	pub state: MailState,
	pub message_id: Option<MailMessageId>,
	/// The mail thread so far, oldest first.
	pub references: Vec<MailMessageId>,
	pub from: Vec<MailboxAddress>,
	pub reply_to: Vec<MailboxAddress>,
	pub to: Vec<MailboxAddress>,
	pub cc: Vec<MailboxAddress>,
	pub subject: String,
	/// The date its sender wrote, which nobody checks.
	pub date: Option<Timestamp>,
	pub text: Option<String>,
	/// Untrusted markup, never rendered as is.
	pub html: Option<String>,
	pub attachments: Vec<MailAttachment>,
}

#[derive(Debug, Clone)]
pub struct MailAttachment {
	pub filename: Option<SmolStr>,
	/// Named by the html that shows it, `None` for one only attached.
	pub content_id: Option<SmolStr>,
	pub media: MediaBytes,
}

/// A message to send or to keep as a draft.
#[derive(Debug, Clone)]
pub struct OutgoingMail {
	pub from: MailboxAddress,
	pub to: Vec<MailboxAddress>,
	pub cc: Vec<MailboxAddress>,
	pub bcc: Vec<MailboxAddress>,
	pub subject: String,
	pub text: String,
	pub html: Option<String>,
	pub attachments: Vec<MailAttachment>,
	pub reply: Option<ReplyContext>,
}

/// The mail an [`OutgoingMail`] answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ReplyContext {
	pub mail: MailId,
	pub thread: Option<MailThreadId>,
	pub message_id: Option<MailMessageId>,
	pub references: Vec<MailMessageId>,
}

impl MailboxAddress {
	pub fn new(address: impl Into<SmolStr>) -> Self {
		Self {
			name: None,
			address: address.into(),
		}
	}
}

impl core::fmt::Display for MailboxAddress {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match &self.name {
			Some(name) => write!(f, "{name} <{}>", self.address),
			None => write!(f, "{}", self.address),
		}
	}
}

impl core::fmt::Display for FolderRole {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.write_str(match self {
			Self::Inbox => "inbox",
			Self::Archive => "archive",
			Self::Drafts => "drafts",
			Self::Sent => "sent",
			Self::Junk => "junk",
			Self::Trash => "trash",
			Self::Unknown(role) => role,
		})
	}
}

impl core::fmt::Display for FolderRef {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self {
			Self::Role(role) => write!(f, "{role}"),
			Self::Id(id) => write!(f, "id:{id}"),
		}
	}
}

impl core::str::FromStr for FolderRef {
	type Err = BevyError;
	fn from_str(text: &str) -> Result<Self> {
		if let Some(id) = text.strip_prefix("id:") {
			return Self::Id(FolderId::parse(id)?).xok();
		}
		Self::Role(match text {
			"inbox" => FolderRole::Inbox,
			"archive" => FolderRole::Archive,
			"drafts" => FolderRole::Drafts,
			"sent" => FolderRole::Sent,
			"junk" => FolderRole::Junk,
			"trash" => FolderRole::Trash,
			_ => bevybail!(
				"`{text}` is no folder: name a role, `inbox`, `archive`, \
				 `drafts`, `sent`, `junk` or `trash`, or an id from \
				 `mail/folders`, ie `id:Label_7`"
			),
		})
		.xok()
	}
}

impl core::str::FromStr for MailMark {
	type Err = BevyError;
	fn from_str(text: &str) -> Result<Self> {
		match text {
			"read" => Self::Read.xok(),
			"flagged" => Self::Flagged.xok(),
			_ => bevybail!("`{text}` is no mark: `read` or `flagged`"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn folder_refs_round_trip() {
		for text in ["inbox", "trash", "id:Label_7"] {
			text.parse::<FolderRef>()
				.unwrap()
				.to_string()
				.xpect_eq(text);
		}
		"Inbox!".parse::<FolderRef>().unwrap_err();
	}

	#[beet::test]
	fn message_ids_forge_no_header() {
		MailMessageId::parse("<a/b@example.com>")
			.unwrap()
			.as_str()
			.xpect_eq("a/b@example.com");
		MailMessageId::parse("a@b\r\nBcc: c@d").unwrap_err();
		MailMessageId::parse("<>").unwrap_err();
	}
}
