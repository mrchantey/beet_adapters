//! The wire types, each the fields the adapter reads of a resource of Graph's.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;

/// A [driveItem](https://learn.microsoft.com/en-us/graph/api/resources/driveitem),
/// each facet there only where the item is of that kind.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveItem {
	pub id: SmolStr,
	pub name: SmolStr,
	pub size: Option<u64>,
	/// Another whenever the bytes are. Never a folder's, and left out of what a
	/// search and a delta query of a SharePoint library tell.
	pub c_tag: Option<SmolStr>,
	pub created_date_time: Option<SmolStr>,
	pub last_modified_date_time: Option<SmolStr>,
	pub web_url: Option<SmolStr>,
	pub parent_reference: Option<DriveParent>,
	pub file: Option<DriveFile>,
	pub folder: Option<IgnoredAny>,
	pub package: Option<DrivePackage>,
	/// Of what is kept in another drive.
	pub remote_item: Option<IgnoredAny>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct DriveParent {
	/// None for the root itself.
	pub id: Option<SmolStr>,
}

/// The [file](https://learn.microsoft.com/en-us/graph/api/resources/file) facet.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveFile {
	pub mime_type: Option<SmolStr>,
}

/// The [package](https://learn.microsoft.com/en-us/graph/api/resources/package)
/// facet, ie a OneNote notebook.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct DrivePackage {
	#[serde(rename = "type")]
	pub kind: Option<SmolStr>,
}

/// What a delta query tells of an item.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriveChange {
	pub id: SmolStr,
	/// Another whenever anything of the item is.
	pub e_tag: Option<SmolStr>,
	pub last_modified_date_time: Option<SmolStr>,
	pub deleted: Option<IgnoredAny>,
	/// Of the folder all others are in alone.
	pub root: Option<IgnoredAny>,
}

impl DriveChange {
	pub const FIELDS: &'static str =
		"id,eTag,lastModifiedDateTime,deleted,root";

	/// What tells this change of the item from its last.
	pub fn version(&self) -> Option<&SmolStr> {
		self.e_tag
			.as_ref()
			.or(self.last_modified_date_time.as_ref())
	}
}

impl DriveItem {
	pub const FIELDS: &'static str = "id,name,size,cTag,createdDateTime,\
		lastModifiedDateTime,webUrl,parentReference,file,folder,package,\
		remoteItem";

	pub fn created(&self) -> Option<Timestamp> {
		Timestamp::parse_rfc3339(self.created_date_time.as_deref()?)
	}

	/// Whether it is told without what it is asked for alone with.
	pub fn is_partial(&self) -> bool {
		self.remote_item.is_none()
			&& self.file.is_some()
			&& (self.c_tag.is_none() || self.size.is_none())
	}

	pub fn media_type(&self) -> MediaType {
		self.file
			.as_ref()
			.and_then(|file| file.mime_type.as_deref())
			.map(MediaType::from_content_type)
			.unwrap_or(MediaType::Bytes)
	}

	/// A tag as a version, which holds no slash where the base64 of a personal
	/// drive's may.
	pub fn version(&self) -> Result<Option<FileVersion>> {
		self.c_tag
			.as_ref()
			.map(|tag| {
				FileVersion::parse(&tag.replace('%', "%25").replace('/', "%2F"))
			})
			.transpose()
	}

	/// The tag a version is of, as [`version`](Self::version) wrote it.
	pub fn tag(version: &FileVersion) -> String {
		version.as_str().replace("%2F", "/").replace("%25", "%")
	}

	pub fn kind(&self) -> Result<FileKind> {
		match (&self.remote_item, &self.file, &self.folder, &self.package) {
			(Some(_), ..) => FileKind::Unknown("shortcut".into()),
			(None, Some(_), ..) => match (self.version()?, self.size) {
				(Some(version), Some(size)) => FileKind::File {
					size,
					media_type: self.media_type(),
					version,
				},
				_ => bevybail!("`{}` is told without its version", self.id),
			},
			(None, None, Some(_), _) => FileKind::Folder,
			(None, None, None, Some(package)) => FileKind::Unknown(
				package.kind.clone().unwrap_or_else(|| "package".into()),
			),
			_ => FileKind::Unknown("item".into()),
		}
		.xok()
	}

	pub fn entry(self) -> Result<FileEntry> {
		let time = |time: &Option<SmolStr>| {
			time.as_deref().and_then(Timestamp::parse_rfc3339)
		};
		FileEntry {
			kind: self.kind()?,
			created: self.created(),
			modified: time(&self.last_modified_date_time),
			id: FileId::parse(&self.id)?,
			parent: self
				.parent_reference
				.and_then(|parent| parent.id)
				.map(|parent| FileId::parse(&parent).map(FileFolder::Id))
				.transpose()?,
			link: self
				.web_url
				.as_deref()
				.and_then(|link| Url::parse(link).ok()),
			name: self.name,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// One of each kind of drive, by
	/// <https://learn.microsoft.com/en-us/graph/api/resources/driveitem>.
	#[beet::test]
	fn a_tag_comes_back_from_its_version() {
		for tag in [
			"\"c:{153FA47D-18C9-4179-BE08-9879815A9F90},1\"",
			"aYzpFQUQ2ODZ/ERDM+3MDRF==",
			"100%2F/%25",
		] {
			let item = serde_json::from_value::<DriveItem>(
				serde_json::json!({ "id": "1", "name": "a", "cTag": tag }),
			)
			.unwrap();
			let version = item.version().unwrap().unwrap();
			DriveItem::tag(&version).as_str().xpect_eq(tag);
		}
	}
}
