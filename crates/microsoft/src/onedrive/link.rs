//! [`DriveLink`], what the handle, the feed and the socket of a tag share.
use super::types::*;
use crate::graph::*;
use crate::graph_drive::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The client and which drive it is of.
#[derive(Clone)]
pub(super) struct DriveLink {
	pub api: GraphApi,
	drive: GraphDrive,
}

impl DriveLink {
	/// The most a page holds that is asked for.
	pub const PAGE: &'static str = "200";

	/// As [`GraphDrive::new`].
	pub fn new(api: GraphApi, site: Option<&str>) -> Result<Self> {
		Self {
			drive: GraphDrive::new(api.clone(), site)?,
			api,
		}
		.xok()
	}

	pub fn describe(&self) -> String {
		match self.drive.site() {
			Some(site) => format!("sharepoint files of {site}"),
			None => "onedrive files".into(),
		}
	}

	/// The path of the drive.
	pub async fn drive(&self) -> Result<Url> { self.drive.path().await }

	/// The path of a folder.
	pub async fn folder(&self, folder: &FileFolder) -> Result<Url> {
		let drive = self.drive().await?;
		match folder {
			FileFolder::Root => drive.push("root"),
			FileFolder::Id(id) => drive.push("items").push(id.as_str()),
		}
		.xok()
	}

	/// The path of an item.
	pub async fn item(&self, id: &FileId) -> Result<Url> {
		self.drive().await?.push("items").push(id.as_str()).xok()
	}

	/// The path of what `folder` holds by `name`, which a colon after it lets
	/// go on
	/// ([Addressing driveItems](https://learn.microsoft.com/en-us/graph/onedrive-addressing-driveitems)).
	pub async fn child(&self, folder: &FileFolder, name: &str) -> Result<Url> {
		let drive = self.drive().await?;
		match folder {
			FileFolder::Root => drive.push("root:"),
			FileFolder::Id(id) => drive.push("items").push(format!("{id}:")),
		}
		.push(name)
		.xok()
	}

	/// The item at `path`, `None` where there is none.
	pub async fn find(&self, path: Url) -> Result<Option<DriveItem>> {
		let request =
			Request::get(path).with_param("$select", DriveItem::FIELDS);
		self.api.find("get item", request).await
	}

	pub async fn get(&self, id: &FileId) -> Result<DriveItem> {
		let request = Request::get(self.item(id).await?)
			.with_param("$select", DriveItem::FIELDS);
		self.api.read("get item", request).await
	}

	/// The bytes of a file, by an address Graph sends us on to
	/// ([Download driveItem content](https://learn.microsoft.com/en-us/graph/api/driveitem-get-content)).
	pub async fn bytes(&self, item: &DriveItem) -> Result<MediaBytes> {
		let path = self.item(&FileId::parse(&item.id)?).await?;
		let request = Request::get(path.push("content"));
		let body = self.api.ask("read file", request).await?.body;
		MediaBytes::new(item.media_type(), body).xok()
	}
}
