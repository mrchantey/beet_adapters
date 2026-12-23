//! The wire types, each the fields the adapter reads of
//! [Dropbox's](https://github.com/dropbox/dropbox-api-spec/blob/main/files.stone).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What there is at a path, told apart by its `.tag`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = ".tag", rename_all = "snake_case")]
pub(crate) enum WireItem {
	File(WireFile),
	Folder(WireFolder),
	/// Something that is there no longer, said without its id.
	Deleted {
		path_lower: Option<SmolStr>,
	},
	#[serde(other)]
	Other,
}

/// `FileMetadata`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireFile {
	pub id: SmolStr,
	pub name: SmolStr,
	/// None of what is not mounted, ie in a shared folder not yet added.
	pub path_lower: Option<SmolStr>,
	pub rev: SmolStr,
	pub size: u64,
	pub server_modified: SmolStr,
	/// By [`ContentHash`](crate::content_hash::ContentHash).
	pub content_hash: Option<SmolStr>,
	#[serde(default = "WireFile::downloads")]
	pub is_downloadable: bool,
	pub export_info: Option<WireExport>,
}

/// `FolderMetadata`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireFolder {
	pub id: SmolStr,
	pub name: SmolStr,
	pub path_lower: Option<SmolStr>,
}

/// `ExportInfo`, what a document with no bytes may be had as.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireExport {
	pub export_as: Option<SmolStr>,
	#[serde(default)]
	pub export_options: Option<Vec<SmolStr>>,
}

/// What a folder made or an item moved is told in.
#[derive(Deserialize)]
pub(crate) struct WireMade<T> {
	pub metadata: T,
}

/// A page of a listing, its entries read apart where one may not read.
#[derive(Deserialize)]
pub(crate) struct WireList<T> {
	pub entries: Vec<T>,
	/// Where to go on, there being more now or not.
	pub cursor: SmolStr,
	pub has_more: bool,
}

#[derive(Deserialize)]
pub(crate) struct WireFound {
	pub matches: Vec<WireMatch>,
	pub cursor: Option<SmolStr>,
	pub has_more: bool,
}

#[derive(Deserialize)]
pub(crate) struct WireMatch {
	pub metadata: WireMatched,
}

/// `MetadataV2`.
#[derive(Deserialize)]
#[serde(tag = ".tag", rename_all = "snake_case")]
pub(crate) enum WireMatched {
	Metadata {
		metadata: WireItem,
	},
	#[serde(other)]
	Other,
}

#[derive(Deserialize)]
pub(crate) struct WireRevisions {
	pub is_deleted: bool,
	pub entries: Vec<WireFile>,
}

#[derive(Deserialize)]
pub(crate) struct WireCursor {
	pub cursor: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireWaited {
	/// How many seconds to leave Dropbox alone before waiting again.
	pub backoff: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct WireSession {
	pub session_id: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireAccount {
	pub account_id: SmolStr,
	pub email: SmolStr,
	pub root_info: WireRoot,
}

#[derive(Deserialize)]
pub(crate) struct WireRoot {
	/// The team's space for a member of a team having one, else their own.
	pub root_namespace_id: SmolStr,
}

impl WireFile {
	fn downloads() -> bool { true }

	/// By its name, Dropbox keeping no type.
	pub fn media_type(&self) -> MediaType {
		MediaType::from_path(self.name.as_str())
	}

	/// What it may be exported as, each by Dropbox's own word for it.
	pub fn exports(&self) -> Vec<(MediaType, &SmolStr)> {
		let mut exports = Vec::new();
		let words = self.export_info.iter().flat_map(|info| {
			info.export_as
				.iter()
				.chain(info.export_options.iter().flatten())
		});
		for word in words {
			let format = match word.as_str() {
				"plain_text" => MediaType::Text,
				word => MediaType::from_extension(word),
			};
			let is_new = !exports.iter().any(|(other, _)| *other == format);
			if is_new && format != MediaType::Bytes {
				exports.push((format, word));
			}
		}
		exports
	}

	pub fn entry(&self, parent: Option<FileFolder>) -> Result<FileEntry> {
		FileEntry {
			id: FileId::parse(&self.id)?,
			name: self.name.clone(),
			parent,
			created: None,
			modified: self.modified(),
			link: None,
			kind: match self.is_downloadable {
				true => FileKind::File {
					size: self.size,
					media_type: self.media_type(),
					version: FileVersion::parse(&self.rev)?,
				},
				false => FileKind::VendorDocument {
					exports: self
						.exports()
						.into_iter()
						.map(|(format, _)| format)
						.collect(),
				},
			},
		}
		.xok()
	}

	pub fn modified(&self) -> Option<Timestamp> {
		Timestamp::parse_rfc3339(&self.server_modified)
	}
}

impl WireItem {
	pub fn id(&self) -> Option<&SmolStr> {
		match self {
			Self::File(file) => Some(&file.id),
			Self::Folder(folder) => Some(&folder.id),
			Self::Deleted { .. } | Self::Other => None,
		}
	}

	/// The path of the folder it is in, empty for the root.
	pub fn folder_path(&self) -> Option<&str> {
		match self {
			Self::File(file) => file.path_lower.as_deref(),
			Self::Folder(folder) => folder.path_lower.as_deref(),
			Self::Deleted { .. } | Self::Other => None,
		}?
		.rsplit_once('/')
		.map(|(folder, _)| folder)
	}

	/// None for what is there no longer, or is of a kind not known.
	pub fn entry(
		&self,
		parent: Option<FileFolder>,
	) -> Result<Option<FileEntry>> {
		match self {
			Self::File(file) => file.entry(parent)?.xsome(),
			Self::Folder(folder) => FileEntry {
				id: FileId::parse(&folder.id)?,
				name: folder.name.clone(),
				parent,
				created: None,
				modified: None,
				link: None,
				kind: FileKind::Folder,
			}
			.xsome(),
			Self::Deleted { .. } | Self::Other => None,
		}
		.xok()
	}
}
