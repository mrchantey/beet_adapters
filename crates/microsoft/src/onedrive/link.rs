//! [`DriveLink`], what the handle, the feed and the socket of a tag share.
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

/// The client and which drive it is of.
#[derive(Clone)]
pub(super) struct DriveLink {
	pub api: GraphApi,
	/// Whose library it is, the drive being the person's own where `None`.
	site: Option<DriveSite>,
	/// The library's drive, asked for once a run.
	found: Arc<OnceLock<SmolStr>>,
}

/// A SharePoint site by its address, ie
/// `https://contoso.sharepoint.com/sites/garden`.
#[derive(Clone)]
struct DriveSite {
	host: SmolStr,
	path: Vec<SmolStr>,
}

impl DriveSite {
	/// The method naming the site at an address
	/// ([Get a site by path](https://learn.microsoft.com/en-us/graph/api/site-getbypath)).
	fn url(&self) -> Url {
		match self.path.is_empty() {
			true => Url::coerce("sites").push(self.host.clone()),
			false => self.path.iter().fold(
				Url::coerce("sites").push(format!("{}:", self.host)),
				|url, segment| url.push(segment.clone()),
			),
		}
	}
}

impl DriveLink {
	/// The most a page holds that is asked for.
	pub const PAGE: &'static str = "200";

	/// The library of the site at `site`, else the person's own drive.
	///
	/// # Errors
	/// Errors where `site` is no address.
	pub fn new(api: GraphApi, site: Option<&str>) -> Result<Self> {
		let site = site
			.map(|site| {
				let url = Url::parse_absolute(site)?;
				let Some(host) = url.host() else {
					bevybail!("the site `{site}` has no host");
				};
				DriveSite {
					host: host.into(),
					path: url.path().clone(),
				}
				.xok()
			})
			.transpose()?;
		Self {
			api,
			site,
			found: default(),
		}
		.xok()
	}

	pub fn describe(&self) -> String {
		match &self.site {
			Some(site) => {
				format!(
					"sharepoint files of {}/{}",
					site.host,
					site.path.join("/")
				)
			}
			None => "onedrive files".into(),
		}
	}

	/// The path of the drive.
	pub async fn drive(&self) -> Result<Url> {
		let Some(site) = &self.site else {
			return Url::coerce("me/drive").xok();
		};
		if self.found.get().is_none() {
			let id = |request: Request| request.with_param("$select", "id");
			// 1. the site, whose address is no path of its drive
			let request = id(Request::get(site.url()));
			let site = self.api.read::<GraphId>("get site", request).await?.id;
			// 2. the library it opens with
			let path = Url::coerce("sites").push(site).push("drive");
			let request = id(Request::get(path));
			let drive =
				self.api.read::<GraphId>("get drive", request).await?.id;
			self.found.get_or_init(|| drive);
		}
		let drive = self.found.get().cloned().unwrap_or_default();
		Url::coerce("drives").push(drive).xok()
	}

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

	/// What a vendor's refusal was, `None` for an error of another kind.
	pub fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		Self::refusal(err).is_some_and(|failure| failure.kind == kind)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the examples of <https://learn.microsoft.com/en-us/graph/api/site-getbypath>.
	#[beet::test]
	fn a_site_is_asked_for_by_its_address() {
		let url = |path: &[&str]| {
			DriveSite {
				host: "contoso.sharepoint.com".into(),
				path: path.iter().copied().map(SmolStr::new).collect(),
			}
			.url()
			.to_string()
		};
		url(&["teams", "1drvteam"])
			.as_str()
			.xpect_eq("sites/contoso.sharepoint.com:/teams/1drvteam");
		url(&[]).as_str().xpect_eq("sites/contoso.sharepoint.com");
	}
}
