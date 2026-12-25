//! [`MailClient`], the mail contract's handle.
use crate::prelude::*;
// named, since beet's prelude holds others
use crate::prelude::Mail;
use crate::prelude::MailProvider;
use beet::prelude::*;

contract_handle! {
	/// One mailbox, whichever product keeps it.
	pub struct MailClient(MailProvider, MailAbility);

	fn folders() -> Vec<MailFolder>;
	fn get_mime(id: MailId) -> Option<MimeMail>;
	fn find(folder: FolderRef, message_id: MailMessageId) -> Option<MailId>;
	fn mark(id: MailId, mark: MailMark, on: bool) -> ();
	fn move_to(id: MailId, from: FolderRef, to: FolderRef) -> MailId;
	fn thread(thread: MailThreadId) -> Vec<MailSummary>, needs Threads;
}

impl MailClient {
	/// The whole message, parsed, without marking it read.
	pub async fn read(&self, id: MailId) -> Result<Option<Mail>> {
		self.get_mime(id).await?.map(Mail::parse).transpose()
	}

	/// [`MailProvider::list`], a search naming no folder needing
	/// [`MailAbility::SearchEverywhere`].
	pub fn list(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Reply<Paged<MailSummary>> {
		if search.folder.is_none()
			&& let Err(err) = self.require(MailAbility::SearchEverywhere)
		{
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider.list(search, page)
	}

	/// [`MailProvider::send`], once for each token.
	pub fn send(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<MailMessageId> {
		if let Err(err) = self.require(MailAbility::Send) {
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"mail/send",
			token,
			mail.digest(),
			move |token| provider.send(mail, token),
			|id| vec![id.to_string().into()],
			Self::sent_as,
		)
	}

	/// [`MailProvider::create_draft`], once for each token.
	pub fn create_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<DraftId> {
		if let Err(err) = self.require(MailAbility::Drafts) {
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"mail/draft",
			token,
			mail.digest(),
			move |token| provider.create_draft(mail, token),
			|id| vec![id.to_string().into()],
			|ids| {
				Box::pin(async move {
					DraftId::parse(
						ids.first().map(SmolStr::as_str).unwrap_or_default(),
					)
				})
			},
		)
	}

	/// [`MailProvider::send_draft`], once for each token, which needs
	/// [`MailAbility::Send`] too.
	pub fn send_draft(
		&self,
		draft: DraftId,
		token: CallToken,
	) -> Reply<MailMessageId> {
		if let Err(err) = self
			.require(MailAbility::Drafts)
			.and_then(|()| self.require(MailAbility::Send))
		{
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"mail/send-draft",
			token,
			draft.clone(),
			move |token| provider.send_draft(draft, token),
			|id| vec![id.to_string().into()],
			Self::sent_as,
		)
	}

	/// What a receipt says a mail was sent as.
	fn sent_as(ids: Vec<SmolStr>) -> Reply<MailMessageId> {
		Box::pin(async move {
			MailMessageId::parse(
				ids.first().map(SmolStr::as_str).unwrap_or_default(),
			)
		})
	}
}

impl Contract for MailClient {
	const PREFIX: &'static str = "mail";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<MailFolders>("mail/folders"),
			Verb::read::<MailList>("mail/list"),
			Verb::read::<MailRead>("mail/read"),
			Verb::read::<MailReadAttachment>("mail/attachment"),
			Verb::read::<MailReadThread>("mail/thread"),
			Verb::write::<MailSetMark>("mail/mark"),
			Verb::write::<MailMove>("mail/move"),
			Verb::write::<MailDraft>("mail/draft"),
			Verb::shared::<MailSend>("mail/send")
				.and(VerbLabel::Permanent)
				.shows(super::mail_verbs::describe_mail),
			Verb::shared::<MailSendDraft>("mail/send-draft")
				.and(VerbLabel::Permanent),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}
