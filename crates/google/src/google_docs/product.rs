//! [`GoogleDocs`], the tag.
use super::api::*;
use super::comments::*;
use super::verbs::*;
use crate::editor::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The documents of a [`GoogleAccount`], their words read and written as
/// Markdown.
///
/// ```bsx
/// <GoogleDocs account=$entity:office
/// 	verbs=["google_docs/list", "google_docs/read", "google_docs/suggest"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleDocs>)]
pub struct GoogleDocs {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl GoogleDocs {
	const ALL: &'static str = "https://www.googleapis.com/auth/documents";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/documents.readonly";
	const DRIVE: &'static str = "https://www.googleapis.com/auth/drive";
	const DRIVE_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.readonly";
	const DRIVE_METADATA: &'static str =
		"https://www.googleapis.com/auth/drive.metadata";
	const DRIVE_METADATA_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.metadata.readonly";
	/// Reaches no document but those an app made or was handed.
	const DRIVE_FILE: &'static str =
		"https://www.googleapis.com/auth/drive.file";
}

impl ProductTag for GoogleDocs {
	const ID: &'static str = "google_docs";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// As the reference lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&str] = &[
			Self::READONLY,
			Self::ALL,
			Self::DRIVE_FILE,
			Self::DRIVE_READONLY,
			Self::DRIVE,
		];
		let write: &[&str] = &[Self::ALL, Self::DRIVE_FILE, Self::DRIVE];
		[
			("google_docs/list", &[
				Self::DRIVE_METADATA_READONLY,
				Self::DRIVE_METADATA,
				Self::DRIVE_FILE,
				Self::DRIVE_READONLY,
				Self::DRIVE,
			] as &[&str]),
			("google_docs/read", read),
			("google_docs/comments", read),
			("google_docs/create", write),
			// Drive's to do, which takes no scope of the Docs api
			("google_docs/copy", &[Self::DRIVE_FILE, Self::DRIVE]),
			("google_docs/append", write),
			("google_docs/replace", write),
			("google_docs/suggest", write),
			("google_docs/comment", write),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|scope| [*scope].into_iter().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. what one person has a minute
		// (<https://developers.google.com/workspace/docs/api/limits>)
		mount.vendor::<GoogleAccount>()?;
		let docs = |per_minute| -> Result<ApiClient> {
			let api =
				GoogleAccount::client(mount, "https://docs.googleapis.com/")?;
			mount.paced(api, Pace {
				at_once: 4,
				per_minute,
				..Pace::UNLIMITED
			})
		};
		let (read, write) = (docs(300)?, docs(60)?);
		let drive =
			GoogleAccount::client(mount, "https://www.googleapis.com/")?;
		mount.own(GoogleDocsApi {
			read,
			write,
			drive: DriveEditor {
				api: drive,
				kind: "document",
			},
			account: mount.account()?.clone(),
		});

		// 2. what is asked of them
		mount.verb(Verb::read::<GoogleDocsList>("google_docs/list"));
		mount.verb(Verb::read::<GoogleDocsRead>("google_docs/read/:document"));
		mount.verb(Verb::read::<GoogleDocsComments>(
			"google_docs/comments/:document",
		));
		mount.verb(
			Verb::write::<GoogleDocsCreate>("google_docs/create")
				.shows(GoogleDocsCreate::describe),
		);
		mount.verb(
			Verb::shared::<GoogleDocsCopy>("google_docs/copy/:document")
				.shows(GoogleDocsCopy::describe),
		);
		mount.verb(
			Verb::shared::<GoogleDocsAppend>("google_docs/append/:document")
				.shows(GoogleDocsAppend::describe),
		);
		mount.verb(
			Verb::shared::<GoogleDocsReplace>("google_docs/replace/:document")
				.shows(GoogleDocsReplace::describe),
		);
		mount.verb(
			Verb::shared::<GoogleDocsSuggest>("google_docs/suggest/:document")
				.shows(GoogleDocsSuggest::describe),
		);
		mount.verb(
			Verb::shared::<GoogleDocsComment>("google_docs/comment/:document")
				.shows(GoogleDocsComment::describe),
		);
		OK
	}
}
