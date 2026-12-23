//! [`Klaviyo`], the lists, campaigns and profiles of an account.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The lists and campaigns of an account through the `newsletter/` verbs, and
/// its profiles through `contacts/`, ie
/// `<Klaviyo account=$entity:klaviyo verbs=["newsletter"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Klaviyo>)]
pub struct Klaviyo {
	/// The [`KlaviyoAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The lists whose `subscriptions` to watch, by the ids
	/// `newsletter/audiences` lists. Left out, every list is.
	#[reflect(default)]
	pub audiences: Vec<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `subscriptions` and `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Klaviyo {
	/// What profiles and lists allow, by the
	/// [limits](https://developers.klaviyo.com/en/docs/rate_limits_and_error_handling)
	/// of each endpoint. Those of campaigns are fewer, and a reply says how
	/// long to wait where one is met.
	const PACE: Pace = Pace {
		at_once: 10,
		per_minute: 750,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Klaviyo {
	const ID: &'static str = "klaviyo";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// Those of a key are chosen where it is made, and nothing tells which it
	/// has.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			KlaviyoAccount::base()?,
			Audience::Account,
			KlaviyoReader,
		)?;
		let client = KlaviyoClient {
			api: KlaviyoAccount::revised(mount.paced(api, Self::PACE)?),
			account: mount.account()?.clone(),
			audiences: self
				.audiences
				.iter()
				.map(|id| AudienceId::parse(id))
				.collect::<Result<Vec<_>, _>>()?,
		};
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(
			Verb::shared::<KlaviyoSendCampaign>(
				"klaviyo/send-campaign/:campaign",
			)
			.and(VerbLabel::Permanent)
			.shows(KlaviyoSendCampaign::describe),
		);
		mount.feed(client.changed_subscriptions());
		mount.feed(client.changed_contacts());
		OK
	}
}
