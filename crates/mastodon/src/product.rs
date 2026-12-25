//! [`Mastodon`], the tag.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of a [`MastodonAccount`], on [`SocialClient`].
///
/// ```bsx
/// <Mastodon account=$entity:garden verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Mastodon>)]
pub struct Mastodon {
	/// Whose posts they are.
	#[entities]
	pub account: Entity,
	/// The most characters of a post where the server's admin has set another
	/// limit, [`LONGEST_TEXT`](Self::LONGEST_TEXT) by default.
	#[reflect(default)]
	pub longest_text: Option<u32>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl Mastodon {
	/// The most characters of a post, "by default"
	/// ([Posting](https://docs.joinmastodon.org/user/posting/#text)).
	pub const LONGEST_TEXT: u32 = 500;
	/// 300 calls in five minutes
	/// ([Rate limits](https://docs.joinmastodon.org/api/rate-limits/#per-account)).
	const PACE: Pace = Pace {
		per_minute: 60,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Mastodon {
	const ID: &'static str = "mastodon";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By [OAuth scopes](https://docs.joinmastodon.org/api/oauth-scopes/).
	fn scopes() -> Vec<ScopeNeed> {
		[
			// whose posts to list is asked first
			("social/list", "profile read:statuses"),
			("social/status", "read:statuses"),
			// one published before is read again
			("social/publish", "read:statuses write:media write:statuses"),
			// one whose answer was lost is looked for
			("social/remove", "read:statuses write:statuses"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		if self.longest_text == Some(0) {
			bevybail!(
				"`longest_text` is the characters a post may have, ie 500"
			);
		}
		let base = mount.vendor::<MastodonAccount>()?.base()?;
		let api = mount.api(base, Audience::Account, MastodonReader)?;
		let api = MastodonApi {
			api: mount.paced(api, Self::PACE)?,
		};
		mount.contract(SocialClient::new(MastodonSocial {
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
	fn keeps_the_limit_of_an_account() {
		Mastodon::PACE.per_minute.xpect_eq(60);
	}
}
