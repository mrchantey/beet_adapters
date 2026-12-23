//! [`Messenger`], the tag.
use super::hook::*;
use crate::hook::*;
use crate::inbox::*;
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

impl Messenger {
	pub(super) const INBOX: InboxPlatform = InboxPlatform {
		product: Self::ID,
		name: "Messenger",
		owner_fields: "id,name",
		// "Message text (UTF-8, max 2000 characters)"
		// (https://developers.facebook.com/documentation/business-messaging/messenger-platform/reference/messenger-platform-send-api)
		text_limit: TextLimit {
			chars: 2_000,
			..TextLimit::UNLIMITED
		},
		// "up to 25 MB in size"
		// (https://developers.facebook.com/documentation/business-messaging/messenger-platform/send-messages/saving-assets#supported-asset-types)
		largest_file: Some(25 * 1024 * 1024),
		// a person wrote first, or there is no thread
		messaging_type: Some("RESPONSE"),
		// a Page has 200 calls a day for each person it may message, so asked
		// more often one with a single such person would run out, and could
		// send nothing either
		// (https://developers.facebook.com/documentation/business-messaging/messenger-platform/overview/rate-limiting#messenger-api)
		interval: Duration::from_secs(10 * 60),
	};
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
	/// node. Watching also installs the app on the Page, which needs
	/// `pages_show_list` too
	/// ([Page subscribed apps](https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps)).
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str =
			"pages_manage_metadata pages_read_engagement pages_messaging";
		const SEND: &str = "pages_messaging";
		const WATCH: &str = "pages_manage_metadata pages_read_engagement \
			pages_messaging pages_show_list";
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
			("watch/posts", WATCH),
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
		let inbox = MetaInbox::new(&Self::INBOX, mount, graph)?;
		mount.feed(InboxPosts(inbox.clone()));
		let hook =
			MetaHook::new(mount, MessengerHook::OBJECT, MessengerHook::FIELD)?;
		if let Some(hook) = hook {
			mount.hook(MessengerHook {
				inbox: inbox.clone(),
				hook,
			});
		}
		let files = LinkedFiles::signed(mount)?;
		mount.contract(VendorThreads::new(InboxThreads { inbox, files }))
	}
}
