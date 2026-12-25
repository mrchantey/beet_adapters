//! [`Matrix`], the product's tag.
use crate::link::*;
use crate::posts::*;
use crate::prelude::*;
use crate::reader::*;
use crate::threads::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The rooms, direct messages and threads of a Matrix account, as
/// [`VendorThreads`].
///
/// ```bsx
/// <Matrix account=$entity:garden watch=["posts"] {PostArrivals}/>
/// ```
///
/// Watching `posts` beneath a `<ChangeServer/>` holds a request open that the
/// homeserver answers as something is said, so no public address is needed.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Matrix>)]
pub struct Matrix {
	/// The [`MatrixAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, ie `vendor-threads/send`, or `vendor-threads` for
	/// each of its reads, and `matrix/join` among the product's own.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
}

impl ProductTag for Matrix {
	const ID: &'static str = "matrix";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	/// A token reaches all its account does, by
	/// <https://spec.matrix.org/latest/client-server-api/#scope>.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }
	fn land(&self, mount: &mut ProductMount) -> Result {
		let base = mount.vendor::<MatrixAccount>()?.base()?;
		let api = mount.api(base.clone(), Audience::Account, MatrixReader)?;
		let client = MatrixClient::new(api, base);
		let link = MatrixLink::new(client.clone(), mount.account()?.name());
		mount.own(client);
		mount.own(link.clone());
		mount.verb(Verb::read::<MatrixInvites>("matrix/invites"));
		mount.verb(
			Verb::shared::<MatrixJoin>("matrix/join")
				.shows(MatrixJoin::describe),
		);
		mount.verb(
			Verb::shared::<MatrixLeave>("matrix/leave/:thread")
				.shows(MatrixLeave::describe),
		);
		mount.feed(MatrixPosts(link.clone()));
		mount.contract(VendorThreads::new(MatrixThreads { link }))
	}
}
