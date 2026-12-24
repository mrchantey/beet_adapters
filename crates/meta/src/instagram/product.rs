//! [`Instagram`], the tag.
use super::social::*;
use crate::inbox::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An Instagram professional account: its posts as a [`SocialClient`], and what
/// people write to it as [`VendorThreads`], one for each person.
///
/// ```bsx
/// <Instagram account=$entity:garden verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Instagram>)]
pub struct Instagram {
	/// The [`MetaAccount`] holding a system user's token, which the Instagram
	/// account is shared with.
	#[entities]
	pub account: Entity,
	/// The Instagram account by username or id, needed where several are shared
	/// with the token.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is: what people
	/// write to the account.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask, a minute where it is not said. A webhook has it asked
	/// at once.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Instagram {
	pub(super) const INBOX: InboxPlatform = InboxPlatform {
		product: Self::ID,
		name: "Instagram",
		object: "instagram",
		// "Webhooks for Instagram is not supported. Instagram webhooks must be
		// configured using the App Dashboard"
		// (https://developers.facebook.com/docs/graph-api/reference/v27.0/app/subscriptions)
		dashboard: Some(
			"Use cases, Manage messaging & content on Instagram, Customize, \
			 API setup with Unified login, Configure webhooks",
		),
		// "Message text must be UTF-8 and be a 1000 bytes or less"
		// (https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-instagram-login/messaging-api)
		text_limit: TextLimit {
			bytes: 1_000,
			..TextLimit::UNLIMITED
		},
		largest_file: None,
		messaging_type: None,
		// two calls a second is the one limit a conversation has
		interval: Duration::from_secs(60),
	};
}

impl ProductTag for Instagram {
	const ID: &'static str = "instagram";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	/// By the [permissions](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login/permissions)
	/// of Unified Login.
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "instagram_basic";
		const PUBLISH: &str = "instagram_basic instagram_content_publish";
		const MESSAGES: &str = "instagram_basic instagram_manage_messages";
		[
			("social/list", READ),
			("social/status", READ),
			("social/publish", PUBLISH),
			("vendor-threads/list", MESSAGES),
			("vendor-threads/history", MESSAGES),
			("vendor-threads/actors", MESSAGES),
			("vendor-threads/file", MESSAGES),
			("vendor-threads/send", MESSAGES),
			("vendor-threads/mark-read", MESSAGES),
			("watch/posts", MESSAGES),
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
		let tenant = mount.tenant()?;
		let inbox = MetaInbox::new(&Self::INBOX, mount, graph, Some(tenant))?;
		let files = LinkedFiles::signed(mount)?;
		mount.feed(InboxPosts(inbox.clone()));
		if let Some(hook) = InboxHook::new(mount, &inbox)? {
			mount.hook(hook);
		}
		mount.contract(SocialClient::new(InstagramSocial(inbox.clone())))?;
		mount.contract(VendorThreads::new(InboxThreads { inbox, files }))
	}
}
