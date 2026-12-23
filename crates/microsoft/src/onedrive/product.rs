//! [`OneDrive`], the tag.
use super::drive::*;
use super::feed::*;
use super::link::*;
use super::socket::*;
use super::upload::*;
use crate::graph::*;
use crate::graph_hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The files of a [`MicrosoftAccount`], or of a SharePoint site it may reach,
/// on [`FileDrive`].
///
/// A webhook on the drive of a work or school account, a site's among them,
/// takes `Files.Read.All`, which is asked for in the account's own `scopes`
/// ([Create subscription](https://learn.microsoft.com/en-us/graph/api/subscription-post-subscriptions#permissions)).
///
/// ```bsx
/// <OneDrive account=$entity:office verbs=["files", "files/create"]
/// 	watch=["files"]/>
/// <OneDrive account=$entity:office verbs=["files"]
/// 	site="https://contoso.sharepoint.com/sites/garden"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<OneDrive>)]
pub struct OneDrive {
	#[entities]
	pub account: Entity,
	/// The address of a SharePoint site, whose default library it is then.
	#[reflect(default)]
	pub site: Option<SmolStr>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `files` for what changes anywhere in the drive.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl OneDrive {
	const READ: &'static str = "Files.Read";
	const WRITE: &'static str = "Files.ReadWrite";
	/// Of everything the person may reach, others' files and sites among it.
	const READ_ALL: &'static str = "Files.Read.All";
	const WRITE_ALL: &'static str = "Files.ReadWrite.All";
	const READ_SITES: &'static str = "Sites.Read.All";
	const WRITE_SITES: &'static str = "Sites.ReadWrite.All";
	/// How long a subscription to a drive may stand, 42,300 minutes
	/// ([Subscription lifetime](https://learn.microsoft.com/en-us/graph/api/resources/subscription#subscription-lifetime)),
	/// counted short.
	const WATCHED_FOR: Duration = Duration::from_secs(42_000 * 60);
}

impl ProductTag for OneDrive {
	const ID: &'static str = "onedrive";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the page of each method lists them, the least first.
	fn scopes() -> Vec<ScopeNeed> {
		let change: &[&[&str]] =
			&[&[Self::WRITE], &[Self::WRITE_ALL], &[Self::WRITE_SITES]];
		let read: &[&[&str]] = &[
			&[Self::READ],
			&[Self::READ_ALL],
			&[Self::READ_SITES],
			&[Self::WRITE],
			&[Self::WRITE_ALL],
			&[Self::WRITE_SITES],
		];
		[
			("files/get", read),
			("files/list", read),
			("files/find", read),
			("files/search", read),
			("files/read", read),
			("files/create", change),
			("files/create-folder", change),
			("files/replace", change),
			("files/trash", change),
			("files/move", change),
			("watch/files", read),
		]
		.into_iter()
		.map(|(used_by, any_of)| MicrosoftAccount::need(used_by, any_of))
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<MicrosoftAccount>()?;
		let api = GraphApi::drive(mount)?;
		let link = DriveLink::new(api.clone(), self.site.as_deref())?;
		let uploads = DriveUploads::new(link.clone(), mount)?;
		mount.contract(FileDrive::new(OneDriveFiles {
			link: link.clone(),
			uploads,
		}))?;
		let root = link.clone();
		mount.hook(GraphHook {
			api,
			product: Self::ID,
			resource: OneDriveFeed::RESOURCE,
			watched: GraphWatched::new(move || {
				let link = root.clone();
				Box::pin(async move {
					let root = link.folder(&FileFolder::Root).await?;
					vec![root.to_string()].xok()
				})
			}),
			// the one kind a drive has
			change_type: "updated",
			longest: Self::WATCHED_FOR,
		});
		mount.socket(OneDriveSocket { link: link.clone() });
		mount.feed(OneDriveFeed { link });
		OK
	}
}
