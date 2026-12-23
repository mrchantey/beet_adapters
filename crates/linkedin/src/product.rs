//! [`LinkedInPage`] and [`LinkedInProfile`], the tags.
use crate::client::*;
use crate::prelude::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of an organization's page, on [`SocialClient`]. LinkedIn vets
/// whoever's app does this.
///
/// ```bsx
/// <LinkedInPage account=$entity:garden organization="2414183"
/// 	verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<LinkedInPage>)]
pub struct LinkedInPage {
	/// The [`LinkedInAccount`] of one of the page's administrators.
	#[entities]
	pub account: Entity,
	/// The number of the page, in the address of its admin view.
	pub organization: SmolStr,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

/// The posts of the person signed in, on [`SocialClient`]. Any app may publish
/// one and none may read them, so `social/list` is refused.
///
/// ```bsx
/// <LinkedInProfile account=$entity:ann verbs=["social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<LinkedInProfile>)]
pub struct LinkedInProfile {
	/// The [`LinkedInAccount`] of the person.
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

/// What each verb needs, all of the scopes beside it.
fn needs(needs: &[(&'static str, &str)]) -> Vec<ScopeNeed> {
	needs
		.iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
}

impl ProductTag for LinkedInPage {
	const ID: &'static str = LinkedInAccount::VENDOR;
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By [Permissions](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api#permissions).
	fn scopes() -> Vec<ScopeNeed> {
		const READ: &str = "r_organization_social";
		const WRITE: &str = "w_organization_social";
		needs(&[
			("social/list", READ),
			("social/status", READ),
			// one published before is read again
			(
				"social/publish",
				"r_organization_social w_organization_social",
			),
			("social/remove", WRITE),
		])
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let organization = self.organization.as_str();
		if organization.is_empty()
			|| !organization.bytes().all(|byte| byte.is_ascii_digit())
		{
			bevybail!(
				"`organization` is the number of a LinkedIn page, ie \
				 `2414183`, and not `{organization}`"
			);
		}
		let author = LinkedInAuthor::Page(self.organization.clone());
		let client = LinkedInClient::new(mount)?;
		mount.contract(SocialClient::new(LinkedInSocial::new(client, author)))
	}
}

impl ProductTag for LinkedInProfile {
	const ID: &'static str = LinkedInAccount::VENDOR;
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// A post says who writes it, and only OpenID Connect says who that is.
	fn scopes() -> Vec<ScopeNeed> {
		needs(&[
			("social/publish", "openid profile w_member_social"),
			("social/remove", "w_member_social"),
		])
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let client = LinkedInClient::new(mount)?;
		let author = LinkedInAuthor::Member;
		mount.contract(SocialClient::new(LinkedInSocial::new(client, author)))
	}
}
