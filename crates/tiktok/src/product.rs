//! [`TikTok`], the tag.
use crate::api::*;
use crate::prelude::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The posts of a [`TikTokAccount`], on [`SocialClient`].
///
/// ```bsx
/// <TikTok account=$entity:garden verbs=["social", "social/publish"]
/// 	visibility=Everyone comments=true/>
/// ```
///
/// What TikTok asks of whoever posts, and no [`SocialPost`] says, is said here
/// for every post, each off until it is turned on as TikTok's
/// [guidelines](https://developers.tiktok.com/doc/content-sharing-guidelines)
/// want it.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<TikTok>)]
pub struct TikTok {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// Who may see a post, which TikTok wants chosen: none is published until
	/// it is.
	#[reflect(default)]
	pub visibility: Option<TikTokVisibility>,
	/// Let others comment.
	#[reflect(default)]
	pub comments: bool,
	/// Let others make a Duet with a video.
	#[reflect(default)]
	pub duets: bool,
	/// Let others make a Stitch with a video.
	#[reflect(default)]
	pub stitches: bool,
	/// Let TikTok put music it recommends to photos.
	#[reflect(default)]
	pub music: bool,
	/// Label posts as promoting the account's own business.
	#[reflect(default)]
	pub own_brand: bool,
	/// Label posts as a paid partnership, promoting somebody else's.
	#[reflect(default)]
	pub paid_partnership: bool,
	/// Label posts as made with AI.
	#[reflect(default)]
	pub ai_generated: bool,
}

/// Who may see a post, some of which TikTok offers each account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect)]
pub enum TikTokVisibility {
	Everyone,
	/// The account's followers, offered to a private account.
	Followers,
	/// Those who follow the account and whom it follows.
	Friends,
	/// The account alone, all an app TikTok has not audited may post.
	Creator,
}

impl TikTokVisibility {
	/// As TikTok calls it.
	pub(crate) fn level(&self) -> &'static str {
		match self {
			Self::Everyone => "PUBLIC_TO_EVERYONE",
			Self::Followers => "FOLLOWER_OF_CREATOR",
			Self::Friends => "MUTUAL_FOLLOW_FRIENDS",
			Self::Creator => "SELF_ONLY",
		}
	}
}

impl ProductTag for TikTok {
	const ID: &'static str = "tiktok";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By [its scopes](https://developers.tiktok.com/doc/tiktok-api-scopes).
	fn scopes() -> Vec<ScopeNeed> {
		const LIST: &str = "video.list";
		const PUBLISH: &str = "video.publish";
		[
			("social/list", vec![LIST]),
			// one just published is asked after with the scope it was
			// published by, which a scene that publishes has
			("social/status", vec![LIST]),
			("social/publish", vec![PUBLISH, LIST]),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![scopes.into_iter().collect()],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<TikTokAccount>()?;
		let api = TikTokApi::new(mount)?;
		mount.contract(SocialClient::new(TikTokSocial {
			api,
			choices: self.clone(),
		}))
	}
}
