//! [`PeerTube`], the tag.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use crate::social::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A channel of a [`PeerTubeAccount`], on [`SocialClient`].
///
/// ```bsx
/// <PeerTube account=$entity:garden channel="garden_talks" verbs=["social", "social/publish"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<PeerTube>)]
pub struct PeerTube {
	/// The account the channel is of.
	#[entities]
	pub account: Entity,
	/// The channel's name, ie the `garden_talks` of
	/// `https://videos.example.org/c/garden_talks`, and not what it is shown as.
	pub channel: SmolStr,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl PeerTube {
	/// Fifty calls in ten seconds, where a platform's admin has not said
	/// otherwise
	/// ([Rate limits](https://docs.joinpeertube.org/api-rest-reference/api.html#rate-limits)).
	const PACE: Pace = Pace {
		per_second: 5,
		..Pace::UNLIMITED
	};

	/// The [name](https://docs.joinpeertube.org/api-rest-reference/api/models/usernamechannel.html)
	/// of a channel of the account's own platform, any other's having its host
	/// after an `@`.
	fn is_channel(name: &str) -> bool {
		(1..=50).contains(&name.len())
			&& name.chars().any(|char| char != '.')
			&& name.chars().all(|char| {
				char.is_ascii_alphanumeric()
					|| matches!(char, '-' | '_' | '.' | ':')
			})
	}
}

impl ProductTag for PeerTube {
	const ID: &'static str = "peertube";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	/// A password has none: it does whatever its owner may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		if !Self::is_channel(&self.channel) {
			bevybail!(
				"`{}` is no channel's name, ie the `garden_talks` of \
				 `https://videos.example.org/c/garden_talks`",
				self.channel
			);
		}
		let base = mount.vendor::<PeerTubeAccount>()?.base()?;
		let api = mount.api(base, Audience::Account, PeerTubeReader)?;
		let api = PeerTubeApi {
			api: mount.paced(api, Self::PACE)?,
			channel: self.channel.clone(),
		};
		mount.contract(SocialClient::new(PeerTubeSocial { api }))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn tells_a_channel_by_its_name() {
		for name in ["garden_talks", "Garden.Talks-2", "a"] {
			PeerTube::is_channel(name).xpect_true();
		}
		for name in [
			"",
			"..",
			"Garden talks",
			"garden_talks@videos.example.org",
			"c/garden_talks",
		] {
			PeerTube::is_channel(name).xpect_false();
		}
	}

	#[beet::test]
	fn keeps_a_platforms_limit() { PeerTube::PACE.per_second.xpect_eq(5); }
}
