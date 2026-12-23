//! [`GoogleDriveFeed`], what changes in a drive.
use super::api::*;
use super::lock::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The files that change of all this account reaches
/// ([Changes](https://developers.google.com/workspace/drive/api/guides/manage-changes)).
#[derive(Clone)]
pub(super) struct GoogleDriveFeed {
	pub api: DriveApi,
	pub scope: FeedScope,
}

impl GoogleDriveFeed {
	pub const RESOURCE: &'static str = "files";
	/// The most a page may hold.
	const PAGE: &'static str = "1000";
	const FIELDS: &'static str = "nextPageToken,newStartPageToken,\
		changes(fileId,time,removed,file(name,trashed))";

	/// The method answering where changes are read from as of now.
	pub fn start_path() -> Url {
		DriveApi::path(["changes", "startPageToken"])
			.with_param("supportsAllDrives", "true")
	}

	/// None for what is no file of a person's.
	fn change(change: Json) -> Option<Change> {
		let id = change
			.get("fileId")
			.and_then(Json::as_str)
			.unwrap_or("file")
			.xmap(SmolStr::new);
		let change = match serde_json::from_value::<DriveChange>(change) {
			Ok(change) => change,
			Err(err) => {
				return Change::unread(
					Self::RESOURCE,
					id,
					format!("a {:?} error in a change", err.classify()),
				)
				.xsome();
			}
		};
		// a shared drive itself
		change.file_id.as_ref()?;
		let is_gone = change.removed
			|| change.file.as_ref().is_none_or(|file| file.trashed);
		if change
			.file
			.is_some_and(|file| DriveLock::is_name(&file.name))
		{
			return None;
		}
		match is_gone {
			true => Change {
				id: format!("{id}@{}/removed", change.time).into(),
				resource: Self::RESOURCE.into(),
				event: ChangeEvent::Removed { item: id },
				body: None,
			},
			false => Change::changed(Self::RESOURCE, id, change.time),
		}
		.xsome()
	}
}

impl ProductProvider for GoogleDriveFeed {
	fn id(&self) -> &'static str { "google_drive" }
	fn describe(&self) -> String { "google drive changes".into() }
}

impl ChangeFeedProvider for GoogleDriveFeed {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Acknowledges => Some("a cursor is all it keeps"),
			ChangeAbility::Waits => {
				Some("it pushes to a public address, as its hook has it")
			}
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> { self.scope.get() }
	fn interval(&self) -> Duration { Duration::from_secs(5 * 60) }

	fn start(&self) -> Reply<ChangeCursor> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Request::get(Self::start_path());
			api.send::<DriveStart>("start changes", request, Resend::Safe)
				.await?
				.start_page_token
				.xmap(ChangeCursor::new)
				.xok()
		})
	}

	/// A token does not expire
	/// ([ChangeList](https://developers.google.com/workspace/drive/api/reference/rest/v3/changes/list)).
	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let api = self.api.clone();
		Box::pin(async move {
			let request = Request::get(DriveApi::path(["changes"]))
				.with_param("pageToken", cursor.as_str())
				.with_param("pageSize", Self::PAGE)
				.with_param("fields", Self::FIELDS)
				.with_param("supportsAllDrives", "true")
				.with_param("includeItemsFromAllDrives", "true");
			let page = api
				.send::<DriveChangePage>("list changes", request, Resend::Safe)
				.await?;
			let more = page.next_page_token.is_some();
			let cursor = page
				.next_page_token
				.or(page.new_start_page_token)
				.ok_or_else(|| {
					bevyhow!(
						"the last page of changes says nothing to read on from"
					)
				})?;
			ChangePoll::Changes {
				changes: page
					.changes
					.into_iter()
					.filter_map(Self::change)
					.collect(),
				cursor: ChangeCursor::new(cursor),
				more,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		let api = self.api.clone();
		Box::pin(async move {
			let page = page.as_ref().map(PageCursor::as_str);
			let found = api.list(None, page).await?;
			Paged {
				items: found
					.files
					.into_iter()
					.filter(|file| !file.is_lock())
					.map(|file| file.id)
					.collect(),
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}
}
