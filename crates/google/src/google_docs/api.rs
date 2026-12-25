//! [`GoogleDocsApi`], every request the adapter makes.
use super::acts::*;
use super::comments::*;
use super::passage::*;
use super::product::*;
use super::types::*;
use super::verbs::*;
use super::write::*;
use crate::editor::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The documents one person reaches.
#[derive(Clone, Component)]
pub(super) struct GoogleDocsApi {
	/// `docs.googleapis.com`, held to what one person may read.
	pub read: ApiClient,
	/// The same, held to what one person may write.
	pub write: ApiClient,
	/// `www.googleapis.com`, whose Drive api alone lists and copies.
	pub drive: DriveEditor,
	pub account: VendorAccount,
}

impl GoogleDocsApi {
	/// The path of a document.
	fn path(document: &GoogleDocId) -> Url {
		Url::coerce("v1/documents").push(document.as_str())
	}

	/// A document whole, `suggestions` being how a change nobody has accepted
	/// is shown
	/// ([get](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/get)).
	async fn get(
		&self,
		action: &'static str,
		document: &GoogleDocId,
		suggestions: &str,
		comments: &str,
	) -> Result<WireDocument> {
		let request = Request::get(Self::path(document))
			// the first tab alone otherwise
			.with_param("includeTabsContent", "true")
			// otherwise by what the person may do
			.with_param("suggestionsViewMode", suggestions)
			.with_param("commentsViewMode", comments);
		self.read.send(action, request, Resend::Safe).await?.json()
	}

	/// As a reader has it, without what is only suggested.
	pub async fn read(&self, document: &GoogleDocId) -> Result<WireDocument> {
		self.get(
			"read document",
			document,
			"PREVIEW_WITHOUT_SUGGESTIONS",
			"COMMENTS_VIEW_MODE_OMITTED",
		)
		.await
	}

	/// As a write goes by, whose indexes count what is suggested.
	async fn open(&self, document: &GoogleDocId) -> Result<WireDocument> {
		self.get(
			"read document",
			document,
			"SUGGESTIONS_INLINE",
			"COMMENTS_VIEW_MODE_OMITTED",
		)
		.await
	}

	/// With its comments, which come only with its suggestions
	/// ([Suggestions](https://developers.google.com/workspace/docs/api/how-tos/suggestions)).
	pub async fn commented(
		&self,
		document: &GoogleDocId,
	) -> Result<WireDocument> {
		self.get(
			"read comments",
			document,
			"SUGGESTIONS_INLINE",
			"COMMENTS_VIEW_MODE_INCLUDED",
		)
		.await
	}

	/// Its title and its revision, and none of its words.
	pub async fn heading(
		&self,
		document: &GoogleDocId,
	) -> Result<WireDocument> {
		let request = Request::get(Self::path(document))
			.with_param("fields", "documentId,title,revisionId");
		self.read
			.send("read title", request, Resend::Safe)
			.await?
			.json()
	}

	/// The documents the account may see, those last changed first
	/// ([files.list](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list)).
	pub async fn list(
		&self,
		title: Option<&str>,
		page: Option<PageCursor>,
	) -> Result<Paged<GoogleDocEntry>> {
		let (files, next) = self.drive.list(title, page).await?;
		Paged {
			items: files
				.into_iter()
				.map(|file| {
					let id = GoogleDocId::parse(&file.id)?;
					GoogleDocEntry {
						url: id.url(),
						id,
						modified: file.modified(),
						title: file.name,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			next,
		}
		.xok()
	}

	/// Copy a document into the folder it is in, where the account can find
	/// that, and none of its comments
	/// ([files.copy](https://developers.google.com/workspace/drive/api/reference/rest/v3/files/copy)).
	pub async fn copy(
		&self,
		document: &GoogleDocId,
		title: &str,
	) -> Result<GoogleDocWritten> {
		// anything of Drive would be copied by its id
		self.heading(document).await?;
		let made = self.drive.copy(document.as_str(), title).await?;
		let id = GoogleDocId::parse(&made.id)?;
		GoogleDocWritten {
			url: id.url(),
			id,
			title: made.name,
			revision: None,
		}
		.xok()
	}

	/// A blank document of `title`, then `draft` in it
	/// ([create](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/create)).
	pub async fn create(
		&self,
		title: &str,
		draft: &EditorDraft,
	) -> Result<GoogleDocWritten> {
		// anything but its title would be ignored
		let request = Request::post("v1/documents")
			.with_json_body(&json!({ "title": title }))?;
		let made = self
			.write
			.send("create document", request, Resend::Once {
				look: "look for the document by its title",
			})
			.await?
			.json::<WireDocument>()?;
		let id = GoogleDocId::parse(&made.document_id)?;
		let written = match draft.is_empty() {
			true => made.revision_id.clone().xok(),
			// its reply does not say which tab there is
			false => match self.open_at(&id, None).await {
				Ok(opened) => self.append_to(&id, &opened, None, draft).await,
				Err(err) => Err(err),
			},
		};
		match written {
			Ok(revision) => GoogleDocWritten {
				url: id.url(),
				id,
				title: made.title,
				revision,
			}
			.xok(),
			Err(err) => Err(Self::in_part(
				format!("`{title}` was made as `{id}`, without all its words"),
				&err,
			)),
		}
	}

	/// Put `draft` in after everything in a tab.
	pub async fn append(
		&self,
		document: &GoogleDocId,
		tab: Option<&str>,
		revision: Option<&str>,
		draft: &EditorDraft,
	) -> Result<GoogleDocWritten> {
		let mut tries =
			WriteTries::new(GoogleDocs::ID, document.as_str(), revision);
		loop {
			let opened = self.open_at(document, revision).await?;
			match self.append_to(document, &opened, tab, draft).await {
				Ok(revision) => {
					return GoogleDocWritten {
						url: document.url(),
						id: document.clone(),
						title: opened.title,
						revision,
					}
					.xok();
				}
				Err(err) => {
					tries
						.or_moved(
							opened.revision_id.as_ref(),
							err,
							self.revision(document),
						)
						.await?
				}
			}
		}
	}

	/// The revision it has once `draft` is at the end of the tab, `opened`
	/// being how it stood.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where some of it was
	/// written, each table beginning a batch of its own.
	async fn append_to(
		&self,
		document: &GoogleDocId,
		opened: &WireDocument,
		tab: Option<&str>,
		draft: &EditorDraft,
	) -> Result<Option<SmolStr>> {
		let batches = DocsWriter::append(opened.tab(tab)?, &draft.blocks)?;
		let mut revision = opened.revision_id.clone();
		for (index, batch) in batches.into_iter().enumerate() {
			// each index is of a revision, so none is written without one
			let written = match revision {
				Some(revision) => {
					let revision = Some(revision);
					self.batch(
						"write document",
						document,
						batch,
						revision,
						"EDIT",
					)
					.await
				}
				None => Err(bevyhow!("Google gave no revision to go on from")),
			};
			revision = match written {
				Ok(written) => written.write_control.required_revision_id,
				Err(err) if index == 0 => return Err(err),
				Err(err) => {
					return Err(Self::in_part(
						format!(
							"`{document}` was written up to table {index} of \
							 what was given, and that table is empty"
						),
						&err,
					));
				}
			};
		}
		revision.xok()
	}

	/// Replace passages, each found again as the document stands. Whoever may only
	/// suggest is left for Google to say.
	pub async fn replace(
		&self,
		document: &GoogleDocId,
		input: &GoogleDocsReplaceInput,
		mode: ReplaceMode,
	) -> Result<GoogleDocReplaced> {
		let tab = input.tab.as_deref();
		let revision = input.revision.as_deref();
		let mut tries =
			WriteTries::new(GoogleDocs::ID, document.as_str(), revision);
		loop {
			// 1. each is where it is said to be, before anything is sent
			let opened = match mode {
				ReplaceMode::Edit => self.open_at(document, revision).await?,
				ReplaceMode::Suggest => self.open(document).await?.at(revision),
			};
			let passages = Passages::new(&opened, tab)?;
			for GoogleReplacement { find, every, .. } in &input.replacements {
				passages.find(find, *every)?;
			}
			passages.require_apart(&input.replacements)?;
			// 2. all of them or none
			let requests = input
				.replacements
				.iter()
				.map(|replacement| {
					let mut request = json!({
						"containsText": {
							"text": replacement.find,
							"matchCase": true,
							"searchByRegex": false,
						},
						"replaceText": replacement.text(),
					});
					// every tab, where none is named
					if let Some(tab) = tab {
						request["tabsCriteria"] = json!({ "tabIds": [tab] });
					}
					json!({ "replaceAllText": request })
				})
				.collect::<Vec<_>>();
			let written = self
				.batch(
					"replace text",
					document,
					requests,
					opened.revision_id.clone(),
					mode.as_wire(),
				)
				.await;
			let written = match written {
				Ok(written) => written,
				Err(err) => {
					tries
						.or_moved(
							opened.revision_id.as_ref(),
							err,
							self.revision(document),
						)
						.await?;
					continue;
				}
			};
			// 3. what Google says it changed
			let replaced = written
				.replies
				.iter()
				.map(|reply| reply.replace_all_text.occurrences_changed)
				.collect::<Vec<_>>();
			if let Some(missed) =
				GoogleReplacement::missed(&input.replacements, &replaced)
			{
				return Err(Self::in_part(
					format!(
						"Google replaced nothing for {}, and whatever else was \
						 asked for is done",
						missed
					),
					&"it counts none",
				));
			}
			return GoogleDocReplaced {
				url: document.url(),
				id: document.clone(),
				title: opened.title,
				revision: written.write_control.required_revision_id,
				replaced,
			}
			.xok();
		}
	}

	/// Write a comment on a passage, or an answer to one, `input` being one or
	/// the other.
	pub async fn comment(
		&self,
		document: &GoogleDocId,
		input: &GoogleDocsCommentInput,
	) -> Result<GoogleDocCommented> {
		if let Some(comment) = &input.reply_to {
			let mut post = json!({ "content": input.text });
			if input.resolve {
				post["commentAction"] = "RESOLVE".into();
			}
			let request = json!({ "addCommentReply": {
				"commentId": comment, "post": post,
			}});
			let written = self
				.batch("answer comment", document, vec![request], None, "EDIT")
				.await?;
			return GoogleDocCommented {
				comment: comment.clone(),
				reply: written
					.replies
					.into_iter()
					.next()
					.map(|reply| reply.add_comment_reply.post.post_id),
			}
			.xok();
		}
		let on = input.on.as_deref().unwrap_or_default();
		let mut tries =
			WriteTries::new(GoogleDocs::ID, document.as_str(), None);
		loop {
			let opened = self.open(document).await?;
			let range =
				Passages::new(&opened, input.tab.as_deref())?.only(on)?;
			let request = json!({ "insertComment": {
				"content": input.text, "range": range,
			}});
			// somebody who may comment and not edit is given no revision
			let revision = opened.revision_id.clone();
			match self
				.batch("comment", document, vec![request], revision, "EDIT")
				.await
			{
				Ok(written) => {
					let thread = written
						.replies
						.into_iter()
						.next()
						.unwrap_or_default()
						.insert_comment
						.comment_thread;
					return GoogleDocCommented {
						comment: thread.comment_id,
						reply: None,
					}
					.xok();
				}
				Err(err) => {
					tries
						.or_moved(
							opened.revision_id.as_ref(),
							err,
							self.revision(document),
						)
						.await?
				}
			}
		}
	}

	/// Make `requests` in order, all or none
	/// ([batchUpdate](https://developers.google.com/workspace/docs/api/reference/rest/v1/documents/batchUpdate)).
	async fn batch(
		&self,
		action: &'static str,
		document: &GoogleDocId,
		requests: Vec<Json>,
		revision: Option<SmolStr>,
		mode: &'static str,
	) -> Result<WireWritten> {
		let mut control = json!({ "writeMode": mode });
		if let Some(revision) = revision {
			control["requiredRevisionId"] = revision.as_str().into();
		}
		let path = Url::coerce("v1/documents")
			.push(&format!("{document}:batchUpdate"));
		let request = Request::post(path).with_json_body(&json!({
			"requests": requests, "writeControl": control,
		}))?;
		let written = self
			.write
			.send(action, request, Resend::Once {
				look: "read the document again",
			})
			.await?
			.json::<WireWritten>()?;
		// a comment or a suggestion may be lost where the rest was done
		if written.comment_update_state == "ALL_FAILED_UNKNOWN_REASON" {
			return Err(Self::error(
				action,
				ApiFailureKind::OutcomeUnknown,
				"Google could not keep the comment or the suggestion, and does \
				 not say why: read the document again",
			));
		}
		written.xok()
	}

	/// The document as a write goes by it, held to `revision` where one is
	/// named, of which Google is the judge.
	///
	/// # Errors
	/// Errors where the account may not edit it, which alone is given no
	/// revision.
	async fn open_at(
		&self,
		document: &GoogleDocId,
		revision: Option<&str>,
	) -> Result<WireDocument> {
		let opened = self.open(document).await?;
		if opened.revision_id.is_none() {
			return Err(Self::error(
				"write document",
				ApiFailureKind::Forbidden,
				format!("the account may read `{document}` and not edit it"),
			));
		}
		opened.at(revision).xok()
	}

	/// The revision it is at.
	async fn revision(
		&self,
		document: &GoogleDocId,
	) -> Result<Option<SmolStr>> {
		self.heading(document).await?.revision_id.xok()
	}

	/// The error of an act done in part, which asking again would do twice.
	fn in_part(done: String, err: &impl core::fmt::Display) -> BevyError {
		Self::error(
			"write document",
			ApiFailureKind::OutcomeUnknown,
			format!("{done}: {err}"),
		)
	}

	fn error(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: GoogleDocs::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
