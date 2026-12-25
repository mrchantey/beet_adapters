//! [`Line`], the product's tag.
use crate::hook::*;
use crate::link::*;
use crate::prelude::*;
use crate::reader::*;
use crate::threads::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The people and groups a LINE Official Account talks with, as
/// [`VendorThreads`].
///
/// ```bsx
/// <Line account=$entity:garden watch=["posts"] {PostArrivals}/>
/// ```
///
/// LINE only ever posts what is said, so watching `posts` wants a public
/// address, which `changes/register` gives it.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Line>)]
pub struct Line {
	/// The [`LineAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, ie `vendor-threads/send`, or `vendor-threads` for
	/// each of its reads.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// Send whatever follows within a minute of something said as LINE's reply
	/// to it, which its plan counts nothing for, where each push counts.
	///
	/// A reply takes no key that has it sent once, so one whose answer is lost
	/// is an unknown outcome and never sent again.
	#[reflect(default)]
	pub free_replies: bool,
}

impl Line {
	/// The one resource there is.
	pub(crate) const POSTS: &'static str = "posts";
}

impl ProductTag for Line {
	const ID: &'static str = "line";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	/// A channel's token has none, its account's plan and kind saying what it
	/// may do.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }
	fn land(&self, mount: &mut ProductMount) -> Result {
		let account = mount.vendor::<LineAccount>()?;
		let link = LineLink::new(mount, self.free_replies)?;
		let threads = LineThreads {
			link: link.clone(),
			content: mount.api(
				LineClient::files_base()?,
				Audience::Account,
				LineReader,
			)?,
			external: LinkedFiles::signed(mount)?,
		};
		mount.own(link.client().clone());
		mount.verb(Verb::read::<LineQuotaRead>("line/quota"));
		mount.hook(LineHook {
			link,
			secret: mount.secret(&account.secret),
		});
		mount.contract(VendorThreads::new(threads))
	}
}
