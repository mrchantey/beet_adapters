//! [`FacebookPages`], the tag.
use super::social::*;
use super::video::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The Facebook Page a [`MetaAccount`]'s token is of, on [`SocialClient`].
///
/// ```bsx
/// <FacebookPages account=$entity:garden verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<FacebookPages>)]
pub struct FacebookPages {
	/// The [`MetaAccount`] holding the Page's own access token.
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl ProductTag for FacebookPages {
	const ID: &'static str = "facebook_pages";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By the requirements of each edge, ie
	/// [Page photos](https://developers.facebook.com/docs/graph-api/reference/page/photos/).
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "pages_show_list pages_read_engagement";
		const POST: &str =
			"pages_show_list pages_read_engagement pages_manage_posts";
		[
			("social/list", READ),
			("social/status", READ),
			("social/publish", POST),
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
		let api = |mount: &ProductMount, base: &str| {
			mount.api(Url::parse(base)?, Audience::Account, MetaReader)
		};
		let graph = api(mount, MetaAccount::BASE)?;
		let videos = FacebookVideos::new(api(mount, FacebookVideos::BASE)?);
		mount.contract(SocialClient::new(FacebookSocial { graph, videos }))
	}
}
