//! [`GmailMail`], a Gmail mailbox on the core's mail contract.
use super::api::*;
use super::folder::*;
use super::search::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailProvider;

/// One mailbox.
#[derive(Clone)]
pub(super) struct GmailMail {
	pub api: GmailApi,
}

/// What a draft is made of beside its MIME.
#[derive(Serialize)]
struct GmailNewDraft {
	message: GmailNewMessage,
}

impl GmailMail {
	/// Mail on one page, each its own request.
	const PAGE: usize = 25;

	async fn modify(
		&self,
		action: &'static str,
		id: &MailId,
		change: GmailModify,
	) -> Result<GmailMessage> {
		let path = GmailApi::path(["messages", id.as_str(), "modify"]);
		let request = Request::post(path).with_json_body(&change)?;
		// labels end the same however often they are set
		self.api.change(action, request).await
	}

	/// What Gmail is told of `mail` beside its MIME.
	fn about(mail: &OutgoingMail) -> GmailNewMessage {
		GmailNewMessage {
			thread_id: mail
				.reply
				.as_ref()
				.and_then(|reply| reply.thread.as_ref())
				.map(|thread| thread.as_str().into()),
		}
	}
}

impl ProductProvider for GmailMail {
	fn id(&self) -> &'static str { "gmail" }
	fn describe(&self) -> String { "gmail".into() }
}

impl MailProvider for GmailMail {
	fn lacks(&self, _: MailAbility) -> Option<&'static str> { None }

	/// Every label that is a folder
	/// ([labels.list](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.labels/list)).
	fn folders(&self) -> Reply<Vec<MailFolder>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(GmailApi::path(["labels"]));
			let GmailLabels { labels } =
				this.api.read("list labels", request).await?;
			GmailFolder::list(
				labels
					.iter()
					.map(|label| (label.id.as_str(), label.name.as_str())),
			)
		})
	}

	/// A list holds ids alone, so each mail is read for its headers, and one
	/// gone by then is left out. What arrived outside the range asked for is
	/// dropped here, so a page may be empty.
	fn list(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Reply<Paged<MailSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let asked = GmailSearch::new(&search)?;
			let found =
				this.api.list(&asked, page.as_ref(), Self::PAGE).await?;
			let ids = found.messages.into_iter().map(|mail| mail.id).collect();
			let mut items = this.api.summaries(ids).await?;
			if let Some(range) = search.received {
				items.retain(|mail| range.contains(mail.state.received));
			}
			Paged {
				items,
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// The format `raw`
	/// ([messages.get](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/get)),
	/// which changes no label, `UNREAD` being one.
	fn get_mime(&self, id: MailId) -> Reply<Option<MimeMail>> {
		let this = self.clone();
		Box::pin(async move {
			let path = GmailApi::path(["messages", id.as_str()]);
			let request = Request::get(path).with_param("format", "raw");
			this.api
				.find::<GmailMessage>("get mail", request)
				.await?
				.map(GmailMessage::mime)
				.transpose()
		})
	}

	fn find(
		&self,
		folder: FolderRef,
		message_id: MailMessageId,
	) -> Reply<Option<MailId>> {
		let this = self.clone();
		Box::pin(async move {
			let search = GmailSearch::of(&GmailFolder::new(&folder)?)
				.with_message_id(&message_id);
			this.api
				.list(&search, None, 1)
				.await?
				.messages
				.first()
				.map(|mail| MailId::parse(&mail.id))
				.transpose()
		})
	}

	fn mark(&self, id: MailId, mark: MailMark, on: bool) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (label, is_added) = match mark {
				MailMark::Read => (GmailFolder::UNREAD, !on),
				MailMark::Flagged => (GmailFolder::STARRED, on),
			};
			let labels = vec![SmolStr::new(label)];
			let change = match is_added {
				true => GmailModify {
					add_label_ids: labels,
					..default()
				},
				false => GmailModify {
					remove_label_ids: labels,
					..default()
				},
			};
			this.modify("mark mail", &id, change).await?;
			OK
		})
	}

	/// One change of labels, Trash and Spam being labels as any other, so it
	/// happens whole or not at all and the id stays.
	fn move_to(
		&self,
		id: MailId,
		from: FolderRef,
		to: FolderRef,
	) -> Reply<MailId> {
		let this = self.clone();
		Box::pin(async move {
			let from = GmailFolder::movable(&from)?;
			let to = GmailFolder::movable(&to)?;
			let labels = |folder: &GmailFolder| {
				folder.label().map(SmolStr::new).into_iter().collect()
			};
			if from != to {
				let change = GmailModify {
					add_label_ids: labels(&to),
					remove_label_ids: labels(&from),
				};
				this.modify("move mail", &id, change).await?;
			}
			id.xok()
		})
	}

	fn thread(&self, thread: MailThreadId) -> Reply<Vec<MailSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let path = GmailApi::path(["threads", thread.as_str()]);
			let request = GmailApi::with_headers(Request::get(path));
			let GmailThread { messages } =
				this.api.read("get thread", request).await?;
			let mut mails = messages
				.into_iter()
				.map(GmailMessage::summary)
				.collect::<Result<Vec<_>>>()?;
			mails.sort_by_key(|mail| mail.state.received);
			mails.xok()
		})
	}

	/// By `messages.send`
	/// ([Send mail](https://developers.google.com/workspace/gmail/api/guides/sending)),
	/// which takes `Bcc` as a header. Joining a thread needs its id, the
	/// headers [`OutgoingMail::to_mime`] writes, and its subject.
	fn send(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move {
			let request = GmailApi::upload(
				"messages/send",
				&Self::about(&mail),
				&mail.to_mime(&token)?,
			)?;
			this.api
				.act::<GmailMessage>("send mail", request, "look in Sent")
				.await?;
			mail.message_id(&token)
		})
	}

	/// By `drafts.create`
	/// ([Drafts](https://developers.google.com/workspace/gmail/api/guides/drafts)).
	fn create_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<DraftId> {
		let this = self.clone();
		Box::pin(async move {
			let request = GmailApi::upload(
				"drafts",
				&GmailNewDraft {
					message: Self::about(&mail),
				},
				&mail.to_mime(&token)?,
			)?;
			let draft = this
				.api
				.act::<GmailDraft>("create draft", request, "look in Drafts")
				.await?;
			DraftId::parse(&draft.id)
		})
	}

	/// Read first for the `Message-ID` it goes under, which an edit may have
	/// changed, so what might fail does so before anything is sent.
	fn send_draft(&self, draft: DraftId, _: CallToken) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move {
			let path = GmailApi::path(["drafts", draft.as_str()]);
			let request = Request::get(path).with_param("format", "metadata");
			let message_id = this
				.api
				.read::<GmailDraft>("get draft", request)
				.await?
				.message
				.map(GmailMessage::summary)
				.transpose()?
				.and_then(|mail| mail.message_id)
				.ok_or_else(|| {
					bevyhow!(
						"the draft `{draft}` has no `Message-ID` to be sent \
						 under"
					)
				})?;
			let request = Request::post(GmailApi::path(["drafts", "send"]))
				.with_json_body(&serde_json::json!({ "id": draft }))?;
			this.api
				.act::<GmailMessage>("send draft", request, "look in Sent")
				.await?;
			message_id.xok()
		})
	}
}
