//! [`Messenger`], the tag.
use super::hook::*;
use super::link::*;
use super::posts::*;
use super::vendor_threads::*;
use crate::files::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What people write to the Facebook Page a [`MetaAccount`]'s token is of, as
/// [`VendorThreads`], one for each person.
///
/// ```bsx
/// <Messenger account=$entity:garden watch=["posts"] {PostArrivals}/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Messenger>)]
pub struct Messenger {
	/// The [`MetaAccount`] holding the Page's own access token.
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask, ten minutes where it is not said. A registered webhook
	/// has it asked at once.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Messenger {
	const ID: &'static str = "messenger";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By the requirements of the
	/// [Conversations API](https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations#before-you-start)
	/// and the [Message](https://developers.facebook.com/docs/graph-api/reference/message)
	/// node.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str =
			"pages_manage_metadata pages_read_engagement pages_messaging";
		const SEND: &str = "pages_messaging";
		[
			("vendor-threads/list", READ),
			("vendor-threads/history", READ),
			("vendor-threads/actors", READ),
			(
				"vendor-threads/file",
				"pages_manage_metadata pages_messaging",
			),
			("vendor-threads/send", SEND),
			("vendor-threads/mark-read", SEND),
			("watch/posts", READ),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<MetaAccount>()?;
		let graph = mount.api(
			Url::parse(MetaAccount::BASE)?,
			Audience::Account,
			MetaReader,
		)?;
		let link = MessengerLink::new(
			graph.clone(),
			mount.paced(graph, MessengerLink::PACE)?,
			mount.account()?.name(),
		);
		mount.feed(MessengerPosts(link.clone()));
		let hook =
			MetaHook::new(mount, MessengerHook::OBJECT, MessengerHook::FIELD)?;
		if let Some(hook) = hook {
			mount.hook(MessengerHook {
				link: link.clone(),
				hook,
			});
		}
		let files = MetaFiles::new(mount)?;
		mount.contract(VendorThreads::new(MessengerThreads { link, files }))
	}
}
