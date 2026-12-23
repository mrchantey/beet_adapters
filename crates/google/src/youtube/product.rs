//! [`YouTube`], the tag.
use super::api::*;
use super::social::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The YouTube channel of a [`GoogleAccount`], on [`SocialClient`].
///
/// ```bsx
/// <YouTube account=$entity:garden verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<YouTube>)]
pub struct YouTube {
	/// The account signed in as the channel.
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl YouTube {
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/youtube.readonly";
	const UPLOAD: &'static str =
		"https://www.googleapis.com/auth/youtube.upload";
	const MANAGE: &'static str = "https://www.googleapis.com/auth/youtube";
	const FORCE_SSL: &'static str =
		"https://www.googleapis.com/auth/youtube.force-ssl";
}

impl ProductTag for YouTube {
	const ID: &'static str = "youtube";
	/// The [Developer Policies](https://developers.google.com/youtube/terms/developer-policies),
	/// III.E.4: "no longer than 30 calendar days".
	const KEPT: Option<Duration> = Some(Duration::from_secs(30 * 24 * 60 * 60));
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// As the reference lists them for each method, ie
	/// [videos.insert](https://developers.google.com/youtube/v3/docs/videos/insert).
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&[&str]] =
			&[&[Self::READONLY], &[Self::MANAGE], &[Self::FORCE_SSL]];
		[
			("social/list", read),
			("social/status", read),
			// one published before is read again
			("social/publish", &[
				&[Self::UPLOAD, Self::READONLY] as &[&str],
				&[Self::MANAGE],
				&[Self::FORCE_SSL],
			]),
			("social/remove", &[&[Self::MANAGE], &[Self::FORCE_SSL]]),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = mount.api(
			Url::parse(YouTubeApi::BASE)?,
			Audience::Account,
			YouTubeReader,
		)?;
		mount.contract(SocialClient::new(YouTubeSocial {
			api: YouTubeApi { api },
		}))
	}
}
