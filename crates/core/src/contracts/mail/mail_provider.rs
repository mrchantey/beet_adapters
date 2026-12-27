//! [`MailboxProvider`], what a mail adapter writes.
use crate::prelude::*;
use beet::prelude::*;

/// Moves MIME and mailbox state. The handle builds and parses the messages.
///
/// A send is `Resend::Once` for every product, its lost reply settled by
/// [`find`](Self::find) in Sent.
pub trait MailboxProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: MailAbility) -> Option<&'static str>;

	/// Parents before children.
	fn folders(&self) -> Reply<Vec<MailFolder>>;
	/// Newest first.
	fn list(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Reply<Paged<MailSummary>>;
	/// Must not mark it read.
	fn get_mime(&self, id: MailId) -> Reply<Option<MimeMail>>;
	fn find(
		&self,
		folder: FolderRef,
		message_id: MailMessageId,
	) -> Reply<Option<MailId>>;
	fn mark(&self, id: MailId, mark: MailMark, on: bool) -> Reply;
	/// Out of `from` and into `to`, any other folder unchanged, answering the
	/// id to use from now on.
	fn move_to(
		&self,
		id: MailId,
		from: FolderRef,
		to: FolderRef,
	) -> Reply<MailId>;

	// by ability

	/// Oldest first.
	fn thread(&self, thread: MailThreadId) -> Reply<Vec<MailSummary>> {
		let _ = thread;
		Unsupported::reply(self, MailAbility::Threads)
	}
	fn send(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let _ = (mail, token);
		Unsupported::reply(self, MailAbility::Send)
	}
	fn create_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<DraftId> {
		let _ = (mail, token);
		Unsupported::reply(self, MailAbility::Drafts)
	}
	/// As it now stands, a person's edits included.
	fn send_draft(
		&self,
		draft: DraftId,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let _ = (draft, token);
		Unsupported::reply(self, MailAbility::Drafts)
	}
}

/// What not every mail product has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum MailAbility {
	Send,
	/// Keeps one, and sends it where it has [`Self::Send`].
	Drafts,
	Threads,
	/// A [`MailSearch`] naming no folder.
	SearchEverywhere,
}

/// What only mail can answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MailError {
	/// No folder of this role that mail may be moved into or out of.
	#[error("this mailbox has no `{role}` folder mail may be moved through")]
	NoFolder { role: FolderRole },
	#[error("a mail of {found} bytes is past the product's {limit}")]
	TooLarge { limit: usize, found: usize },
}
