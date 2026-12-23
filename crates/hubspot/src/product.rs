//! [`HubSpot`], the subscription types, marketing emails and contacts of an
//! account.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The subscription types and marketing emails of an account through the
/// `newsletter/` verbs, and its people through `contacts/`, ie
/// `<HubSpot account=$entity:hubspot verbs=["contacts"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<HubSpot>)]
pub struct HubSpot {
	/// The [`HubSpotAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `contacts` alone.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl HubSpot {
	/// Five together and 300 a minute, which averages the five a second
	/// [searching](https://developers.hubspot.com/docs/api-reference/latest/crm/search-the-crm)
	/// allows and half of what the
	/// [least plan](https://developers.hubspot.com/docs/developer-tooling/platform/usage-guidelines)
	/// does, though neither is held to over a shorter span.
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 300,
		..Pace::UNLIMITED
	};
}

impl ProductTag for HubSpot {
	const ID: &'static str = "hubspot";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// Those of a key are chosen where it is made, and nothing tells which it
	/// has.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			HubSpotAccount::base()?,
			Audience::Account,
			HubSpotReader,
		)?;
		let client = HubSpotClient::new(
			mount.paced(api, Self::PACE)?,
			mount.account()?.clone(),
		);
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.feed(client.changed_contacts());
		OK
	}
}
