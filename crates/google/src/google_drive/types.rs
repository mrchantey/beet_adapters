//! The wire types, each the fields the adapter reads of a schema of the
//! [discovery document](https://www.googleapis.com/discovery/v1/apis/drive/v3/rest).
use super::lock::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// `File`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveFile {
	pub id: SmolStr,
	pub name: SmolStr,
	pub mime_type: SmolStr,
	/// None where this account cannot see the folder.
	#[serde(default)]
	pub parents: Vec<SmolStr>,
	#[serde(default)]
	pub trashed: bool,
	/// A number as text.
	pub size: Option<SmolStr>,
	/// Of files with bytes alone.
	pub head_revision_id: Option<SmolStr>,
	pub created_time: Option<SmolStr>,
	pub modified_time: Option<SmolStr>,
	pub web_view_link: Option<SmolStr>,
	/// By media type, of Google's own documents alone.
	#[serde(default)]
	pub export_links: HashMap<SmolStr, SmolStr>,
	/// Set by any app, and read by any.
	#[serde(default)]
	pub properties: HashMap<SmolStr, SmolStr>,
}

/// One page of `FileList`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveFilePage {
	#[serde(default)]
	pub files: Vec<DriveFile>,
	pub next_page_token: Option<SmolStr>,
	/// Where not every drive was searched.
	#[serde(default)]
	pub incomplete_search: bool,
}

/// `GeneratedIds`.
#[derive(Deserialize)]
pub(super) struct DriveIds {
	pub ids: Vec<SmolStr>,
}

/// `StartPageToken`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveStart {
	pub start_page_token: SmolStr,
}

/// One page of `ChangeList`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveChangePage {
	#[serde(default)]
	pub changes: Vec<serde_json::Value>,
	pub next_page_token: Option<SmolStr>,
	/// On the last page, for what changes after it.
	pub new_start_page_token: Option<SmolStr>,
}

/// `Change`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveChange {
	/// None for a change of a shared drive itself.
	pub file_id: Option<SmolStr>,
	pub time: SmolStr,
	#[serde(default)]
	pub removed: bool,
	pub file: Option<DriveChangedFile>,
}

#[derive(Deserialize)]
pub(super) struct DriveChangedFile {
	pub name: SmolStr,
	#[serde(default)]
	pub trashed: bool,
}

impl DriveFile {
	/// Asked for by name, Drive answering four fields where nothing is.
	pub const FIELDS: &'static str = "id,name,mimeType,parents,trashed,size,\
		headRevisionId,createdTime,modifiedTime,webViewLink,exportLinks,\
		properties";
	pub const FOLDER: &'static str = "application/vnd.google-apps.folder";

	pub fn is_folder(&self) -> bool { self.mime_type == Self::FOLDER }

	pub fn created(&self) -> Option<Timestamp> {
		Timestamp::parse_rfc3339(self.created_time.as_deref()?)
	}

	/// Whether it is one of the lock's own, which no listing shows.
	pub fn is_lock(&self) -> bool { DriveLock::is_name(&self.name) }

	pub fn kind(&self) -> Result<FileKind> {
		if self.is_folder() {
			return FileKind::Folder.xok();
		}
		if !self.export_links.is_empty() {
			let mut exports =
				self.export_links.keys().cloned().collect::<Vec<_>>();
			exports.sort();
			return FileKind::VendorDocument {
				exports: exports
					.iter()
					.map(|media_type| MediaType::from_content_type(media_type))
					.collect(),
			}
			.xok();
		}
		let size = self.size.as_ref().and_then(|size| size.parse::<u64>().ok());
		match (&self.head_revision_id, size) {
			(Some(revision), Some(size)) => FileKind::File {
				size,
				media_type: MediaType::from_content_type(&self.mime_type),
				version: FileVersion::parse(revision)?,
			},
			// ie a shortcut, a form or a map
			_ => FileKind::Unknown(
				self.mime_type
					.strip_prefix("application/vnd.google-apps.")
					.unwrap_or(&self.mime_type)
					.into(),
			),
		}
		.xok()
	}

	pub fn entry(self) -> Result<FileEntry> {
		let modified = self
			.modified_time
			.as_deref()
			.and_then(Timestamp::parse_rfc3339);
		FileEntry {
			kind: self.kind()?,
			created: self.created(),
			modified,
			id: FileId::parse(&self.id)?,
			parent: self
				.parents
				.first()
				.map(|parent| FileId::parse(parent).map(FileFolder::Id))
				.transpose()?,
			link: self
				.web_view_link
				.as_deref()
				.and_then(|link| Url::parse(link).ok()),
			name: self.name,
		}
		.xok()
	}
}
