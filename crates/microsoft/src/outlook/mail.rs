//! [`OutlookMail`], an Outlook mailbox on the core's mail contract.
use super::files::*;
use super::folder::*;
use super::search::*;
use super::types::*;
use crate::graph::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailProvider;

/// One mailbox.
#[derive(Clone)]
pub(super) struct OutlookMail {
	pub api: GraphApi,
	pub files: OutlookFiles,
}

impl OutlookMail {
	/// The largest MIME one request takes, in base64 the 4 MB Graph states for
	/// one
	/// ([Create message](https://learn.microsoft.com/en-us/graph/api/user-post-messages)).
	pub const LARGEST: usize = 3 * 1024 * 1024;
	/// Mail of a thread on each page.
	const PAGE: usize = 100;

	/// # Errors
	/// Errors with [`MailError::TooLarge`] past `limit`.
	pub fn check_size(limit: usize, found: usize) -> Result {
		match found <= limit {
			true => OK,
			false => Err(MailError::TooLarge { limit, found }.into()),
		}
	}

	/// A mail in MIME, which Graph takes in base64 as text
	/// ([Send MIME](https://learn.microsoft.com/en-us/graph/outlook-send-mime-message)).
	fn post_mime(path: Url, mime: &[u8]) -> Request {
		Request::post(path)
			.with_header_raw("Content-Type", "text/plain")
			.with_body(BASE64_STANDARD.encode(mime))
	}

	fn get(id: &str, select: &str) -> Request {
		Request::get(GraphApi::me(["messages", id]))
			.with_param("$select", select)
	}
}

impl ProductProvider for OutlookMail {
	fn id(&self) -> &'static str { "outlook" }
	fn describe(&self) -> String { "outlook".into() }
}

impl MailProvider for OutlookMail {
	fn lacks(&self, _: MailAbility) -> Option<&'static str> { None }

	fn folders(&self) -> Reply<Vec<MailFolder>> {
		let this = self.clone();
		Box::pin(async move { OutlookFolder::list(&this.api).await })
	}

	/// One page of
	/// [List messages](https://learn.microsoft.com/en-us/graph/api/user-list-messages),
	/// its cursor the whole url of the next. What Graph cannot leave out is
	/// dropped here, so a page may be empty.
	fn list(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Reply<Paged<MailSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let asked = OutlookSearch::new(&search)?;
			let request = match &page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => asked.request(),
			};
			let found = this
				.api
				.read::<GraphPage<OutlookMessage>>("list mail", request)
				.await?;
			// the whole mailbox holds what was thrown away
			let bins = match search.folder {
				Some(_) => Vec::new(),
				None => OutlookFolder::bins(&this.api).await?,
			};
			Paged {
				items: found
					.value
					.into_iter()
					.filter(|mail| {
						mail.parent_folder_id
							.as_ref()
							.is_none_or(|folder| !bins.contains(folder))
					})
					.map(OutlookMessage::summary)
					.collect::<Result<Vec<_>>>()?
					.into_iter()
					.filter(|mail| asked.holds(&mail.state))
					.collect(),
				next: found.next.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// The mail's state, then
	/// [its MIME](https://learn.microsoft.com/en-us/graph/outlook-get-mime-message),
	/// neither marking it read.
	fn get_mime(&self, id: MailId) -> Reply<Option<MimeMail>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Self::get(id.as_str(), OutlookMessage::STATE);
			let found =
				this.api.find::<OutlookMessage>("get mail", request).await?;
			let Some(found) = found else {
				return None.xok();
			};
			let path = GraphApi::me(["messages", id.as_str(), "$value"]);
			let mime = this.api.ask("get mail", Request::get(path)).await;
			// deleted between the two
			let Some(mime) = GraphApi::found(mime)? else {
				return None.xok();
			};
			MimeMail {
				state: found.state()?,
				mime: mime.body,
			}
			.xsome()
			.xok()
		})
	}

	fn find(
		&self,
		folder: FolderRef,
		message_id: MailMessageId,
	) -> Reply<Option<MailId>> {
		let this = self.clone();
		Box::pin(async move {
			let folder = OutlookFolder::new(&folder)?;
			let id = GraphApi::quoted(&format!("<{message_id}>"));
			let request = Request::get(folder.path(["messages"]))
				.with_param("$filter", &format!("internetMessageId eq {id}"))
				.with_param("$select", "id")
				.with_param("$top", "1");
			// a page may be empty and not the last
			this.api
				.all::<GraphId>("find mail", request)
				.await?
				.first()
				.map(|mail| MailId::parse(&mail.id))
				.transpose()
		})
	}

	/// By [Update message](https://learn.microsoft.com/en-us/graph/api/message-update).
	fn mark(&self, id: MailId, mark: MailMark, on: bool) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let change = match mark {
				MailMark::Read => serde_json::json!({ "isRead": on }),
				MailMark::Flagged => {
					let status = match on {
						true => "flagged",
						false => "notFlagged",
					};
					serde_json::json!({ "flag": { "flagStatus": status } })
				}
			};
			let path = GraphApi::me(["messages", id.as_str()]);
			let request = Request::patch(path).with_json_body(&change)?;
			this.api.change::<GraphId>("mark mail", request).await?;
			OK
		})
	}

	/// By [Move message](https://learn.microsoft.com/en-us/graph/api/message-move).
	/// A mail is in one folder here, so moving one that is not in `from` would
	/// take it out of another, and is refused.
	fn move_to(
		&self,
		id: MailId,
		from: FolderRef,
		to: FolderRef,
	) -> Reply<MailId> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what may be moved through, as far as its name says
			let from = OutlookFolder::movable(&from)?;
			let to = OutlookFolder::movable(&to)?;
			OutlookFolder::check_movable(&this.api, &[&from, &to]).await?;
			// 2. whether it is there
			let request = Self::get(id.as_str(), "id,parentFolderId");
			let mail =
				this.api.read::<OutlookMessage>("get mail", request).await?;
			let place = from.id(&this.api).await?;
			if mail.parent_folder_id.as_ref() != Some(&place) {
				return Err(this.api.failure(
					"move mail",
					ApiFailureKind::NotFound,
					"the mail is not in the folder it is to be moved from",
				));
			}
			// 3. there
			let destination = to.id(&this.api).await?;
			if destination == place {
				return id.xok();
			}
			let path = GraphApi::me(["messages", id.as_str(), "move"]);
			let request =
				Request::post(path).with_json_body(&serde_json::json!({
					"destinationId": destination,
				}))?;
			// its id stays, so once there it is moved to where it is
			let moved =
				this.api.change::<GraphId>("move mail", request).await?;
			MailId::parse(&moved.id)
		})
	}

	/// Every mail of one `conversationId`, wherever it is. Graph would order
	/// them by nothing it does not also filter by, so they are sorted here.
	fn thread(&self, thread: MailThreadId) -> Reply<Vec<MailSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let filter = GraphApi::quoted(thread.as_str());
			let select = format!(
				"{},{}",
				OutlookMessage::STATE,
				OutlookMessage::HEADERS
			);
			let request = Request::get(GraphApi::me(["messages"]))
				.with_param("$filter", &format!("conversationId eq {filter}"))
				.with_param("$select", &select)
				.with_param("$top", &Self::PAGE.to_string());
			let mut mails = this
				.api
				.all::<OutlookMessage>("list thread", request)
				.await?
				.into_iter()
				.map(OutlookMessage::summary)
				.collect::<Result<Vec<_>>>()?;
			if mails.is_empty() {
				return Err(this.api.failure(
					"list thread",
					ApiFailureKind::NotFound,
					"no mail is in this thread",
				));
			}
			mails.sort_by_key(|mail| mail.state.received);
			mails.xok()
		})
	}

	/// By [Send mail](https://learn.microsoft.com/en-us/graph/api/user-sendmail),
	/// under the one scope that reads nothing. Graph's own reply in MIME is
	/// sent to whoever wrote the mail and not to those named, so an answer is
	/// sent as any mail, by the headers that thread it.
	fn send(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move {
			let mime = mail.to_mime(&token)?;
			Self::check_size(Self::LARGEST, mime.len())?;
			let request = Self::post_mime(GraphApi::me(["sendMail"]), &mime);
			this.api
				.act::<()>("send mail", request, "look in Sent")
				.await?;
			mail.message_id(&token)
		})
	}

	/// By [Create message](https://learn.microsoft.com/en-us/graph/api/user-post-messages),
	/// files too large to go with it put on it after.
	fn create_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<DraftId> {
		let this = self.clone();
		Box::pin(async move {
			let (mime, files) = OutlookFiles::split(mail, &token)?;
			let request = Self::post_mime(GraphApi::me(["messages"]), &mime);
			let draft = this
				.api
				.act::<GraphId>("create draft", request, "look in Drafts")
				.await?;
			this.files.attach(&draft.id, files).await?;
			DraftId::parse(&draft.id)
		})
	}

	/// By [Send message](https://learn.microsoft.com/en-us/graph/api/message-send).
	/// Read first for the `Message-ID` it goes under, and that it is not sent
	/// already, a draft's id being then that of the mail in Sent.
	fn send_draft(&self, draft: DraftId, _: CallToken) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move {
			let request =
				Self::get(draft.as_str(), "id,isDraft,internetMessageId");
			let OutlookDraft {
				is_draft,
				internet_message_id,
			} = this.api.read("get draft", request).await?;
			if !is_draft {
				bevybail!("`{draft}` is a draft no more: it was sent");
			}
			let message_id = internet_message_id
				.and_then(|id| MailMessageId::parse(&id).ok())
				.ok_or_else(|| {
					bevyhow!(
						"the draft `{draft}` has no `Message-ID` to be sent \
						 under"
					)
				})?;
			let path = GraphApi::me(["messages", draft.as_str(), "send"]);
			this.api
				.act::<()>("send draft", Request::post(path), "look in Sent")
				.await?;
			message_id.xok()
		})
	}
}
