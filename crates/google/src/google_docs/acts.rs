//! Each act of [`GoogleDocsApi`], done once for each token.
//!
//! Google takes no key with a request, so one whose reply was lost is never
//! sent again, and its token answers as it was left.
use super::api::*;
use super::comments::*;
use super::product::*;
use super::verbs::*;
use crate::editor::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Whether words are changed where they stand, or a change is suggested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplaceMode {
	Edit,
	Suggest,
}

impl ReplaceMode {
	/// Google's own
	/// [WriteMode](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/batchUpdate#writemode).
	pub fn as_wire(&self) -> &'static str {
		match self {
			Self::Edit => "EDIT",
			Self::Suggest => "SUGGEST",
		}
	}

	fn act(&self) -> &'static str {
		match self {
			Self::Edit => "google_docs/replace",
			Self::Suggest => "google_docs/suggest",
		}
	}
}

impl GoogleDocsApi {
	/// The api of the product nearest `caller`, and the receipts of its acts.
	pub async fn with_receipts(
		caller: &AsyncEntity,
	) -> Result<(Self, CallReceipts)> {
		let api = ProductMount::own_of::<Self>(caller).await?;
		let receipts = CallReceipts::nearest(
			caller.clone(),
			GoogleDocs::ID,
			api.account.name(),
		);
		(api, receipts).xok()
	}

	/// The token of an act, minted where none is given.
	pub fn token(given: Option<SmolStr>) -> CallToken {
		given.map_or_else(CallToken::mint, CallToken::new)
	}

	/// [`create`](Self::create).
	pub fn create_once(
		&self,
		receipts: &CallReceipts,
		title: String,
		draft: EditorDraft,
		token: CallToken,
	) -> Reply<GoogleDocWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_docs/create",
			token,
			(title.clone(), draft.clone()),
			move |_| Box::pin(async move { api.create(&title, &draft).await }),
			GoogleDocWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`copy`](Self::copy).
	pub fn copy_once(
		&self,
		receipts: &CallReceipts,
		document: GoogleDocId,
		title: SmolStr,
		token: CallToken,
	) -> Reply<GoogleDocWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_docs/copy",
			token,
			(document.clone(), title.clone()),
			move |_| Box::pin(async move { api.copy(&document, &title).await }),
			GoogleDocWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`append`](Self::append).
	pub fn append_once(
		&self,
		receipts: &CallReceipts,
		document: GoogleDocId,
		tab: Option<SmolStr>,
		revision: Option<SmolStr>,
		draft: EditorDraft,
		token: CallToken,
	) -> Reply<GoogleDocWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_docs/append",
			token,
			(
				document.clone(),
				tab.clone(),
				revision.clone(),
				draft.clone(),
			),
			move |_| {
				Box::pin(async move {
					let (tab, revision) = (tab.as_deref(), revision.as_deref());
					api.append(&document, tab, revision, &draft).await
				})
			},
			GoogleDocWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`replace`](Self::replace).
	pub fn replace_once(
		&self,
		receipts: &CallReceipts,
		document: GoogleDocId,
		input: GoogleDocsReplaceInput,
		mode: ReplaceMode,
		token: CallToken,
	) -> Reply<GoogleDocReplaced> {
		let (api, reader) = (self.clone(), self.clone());
		let input = GoogleDocsReplaceInput {
			token: None,
			..input
		};
		CallReceipts::once(
			Some(receipts),
			mode.act(),
			token,
			(document.clone(), input.clone()),
			move |_| {
				Box::pin(
					async move { api.replace(&document, &input, mode).await },
				)
			},
			|made| {
				[
					made.id.as_str().into(),
					made.revision.clone().unwrap_or_default(),
				]
				.into_iter()
				.chain(
					made.replaced
						.iter()
						.map(|count| SmolStr::from(count.to_string())),
				)
				.collect()
			},
			move |mut ids| {
				Box::pin(async move {
					if ids.len() < 2 {
						bevybail!("its receipt names no document");
					}
					let replaced = ids
						.split_off(2)
						.iter()
						.map(|count| count.parse::<usize>())
						.collect::<Result<Vec<_>, _>>()?;
					let GoogleDocWritten {
						id,
						title,
						url,
						revision,
					} = reader.written(ids).await?;
					GoogleDocReplaced {
						id,
						title,
						url,
						revision,
						replaced,
					}
					.xok()
				})
			},
		)
	}

	/// [`comment`](Self::comment).
	pub fn comment_once(
		&self,
		receipts: &CallReceipts,
		document: GoogleDocId,
		input: GoogleDocsCommentInput,
		token: CallToken,
	) -> Reply<GoogleDocCommented> {
		let api = self.clone();
		let input = GoogleDocsCommentInput {
			token: None,
			..input
		};
		CallReceipts::once(
			Some(receipts),
			"google_docs/comment",
			token,
			(document.clone(), input.clone()),
			move |_| {
				Box::pin(async move { api.comment(&document, &input).await })
			},
			|made| {
				core::iter::once(made.comment.clone())
					.chain(made.reply.clone())
					.collect()
			},
			|ids| {
				Box::pin(async move {
					let mut ids = ids.into_iter();
					let comment = ids.next().ok_or_else(|| {
						bevyhow!("its receipt names no comment")
					})?;
					GoogleDocCommented {
						comment,
						reply: ids.next(),
					}
					.xok()
				})
			},
		)
	}

	/// What an act told of before had written, its document as it is now.
	async fn written(&self, ids: Vec<SmolStr>) -> Result<GoogleDocWritten> {
		let [id, revision] = ids.as_slice() else {
			bevybail!("its receipt names no document");
		};
		let id = GoogleDocId::parse(id)?;
		GoogleDocWritten {
			url: id.url(),
			title: self.heading(&id).await?.title,
			id,
			revision: Some(revision.clone())
				.filter(|revision| !revision.is_empty()),
		}
		.xok()
	}
}

impl GoogleDocWritten {
	fn ids(&self) -> Vec<SmolStr> {
		vec![
			self.id.as_str().into(),
			self.revision.clone().unwrap_or_default(),
		]
	}
}
