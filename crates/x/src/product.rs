//! [`XPosts`], the tag.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of an [`XAccount`], on [`SocialClient`].
///
/// X bills each call, a post with a link over ten times one without
/// ([Pricing](https://docs.x.com/x-api/getting-started/pricing)).
///
/// ```bsx
/// <XPosts account=$entity:garden verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<XPosts>)]
pub struct XPosts {
	/// Whose posts they are.
	#[entities]
	pub account: Entity,
	/// The most characters of a post, as X counts them,
	/// [`LONGEST_TEXT`](Self::LONGEST_TEXT) by default and up to 25,000 for an
	/// account with X Premium.
	#[reflect(default)]
	pub longest_text: Option<u32>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl XPosts {
	/// "At most 280 characters unless the account has X Premium"
	/// ([Create Post](https://docs.x.com/x-api/posts/create-post)).
	pub const LONGEST_TEXT: u32 = 280;
	/// The 900 listings, and posts read, in 15 minutes
	/// ([Rate limits](https://docs.x.com/x-api/fundamentals/rate-limits)).
	/// What is allowed less often, ie a removal or reading who is signed in, X
	/// throttles until a time it names.
	const PACE: Pace = Pace {
		per_minute: 60,
		..Pace::UNLIMITED
	};
}

impl ProductTag for XPosts {
	const ID: &'static str = "x";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By the reference of each call, ie
	/// [Create Post](https://docs.x.com/x-api/posts/create-post).
	fn scopes() -> Vec<ScopeNeed> {
		[
			("social/list", "tweet.read users.read"),
			("social/status", "tweet.read users.read"),
			// one published before is read again
			("social/publish", "media tweet.read tweet.write users.read"),
			// one whose answer was lost is looked for
			("social/remove", "tweet.read tweet.write users.read"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let base = Url::parse(XAccount::BASE)?;
		let api = mount.api(base, Audience::Account, XReader)?;
		let api = XApi {
			api: mount.paced(api, Self::PACE)?,
		};
		mount.contract(SocialClient::new(XSocial {
			api,
			longest_text: self.longest_text.unwrap_or(Self::LONGEST_TEXT)
				as usize,
		}))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn keeps_the_limit_of_a_user() { XPosts::PACE.per_minute.xpect_eq(60); }
}
