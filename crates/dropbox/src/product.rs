//! [`Dropbox`], the tag.
use crate::client::*;
use crate::drive::*;
use crate::feed::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The files of a [`DropboxAccount`] on [`FileDrive`].
///
/// ```bsx
/// <Dropbox account=$entity:office verbs=["files", "files/create"]
/// 	watch=["files"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Dropbox>)]
pub struct Dropbox {
	/// The [`DropboxAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// Whether the root is that of the person's team, holding their own folder
	/// and the team's beside it, rather than their own folder. The same for a
	/// team that has no such space, and for a person in none.
	#[reflect(default)]
	pub team_space: bool,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `files` for what changes anywhere the app may see.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default where it does not
	/// wait to be told.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Dropbox {
	const METADATA: &'static str = "files.metadata.read";
	const READ: &'static str = "files.content.read";
	const WRITE: &'static str = "files.content.write";
}

impl ProductTag for Dropbox {
	const ID: &'static str = "dropbox";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the page of each route names its one, a write looking at what is
	/// there too.
	fn scopes() -> Vec<ScopeNeed> {
		let look: &[&str] = &[Self::METADATA];
		let change: &[&str] = &[Self::METADATA, Self::WRITE];
		[
			("files/get", look),
			("files/list", look),
			("files/find", look),
			("files/search", look),
			("files/read", &[Self::READ]),
			("files/export", &[Self::METADATA, Self::READ]),
			("files/create", change),
			("files/create-folder", change),
			("files/replace", change),
			("files/trash", change),
			("files/move", change),
			("watch/files", look),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::from_iter(scopes.iter().copied())],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<DropboxAccount>()?;
		let client = DropboxClient::new(mount, self.team_space)?;
		mount.contract(FileDrive::new(DropboxFiles {
			client: client.clone(),
		}))?;
		mount.feed(DropboxFeed::new(client));
		OK
	}
}
