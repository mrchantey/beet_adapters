//! [`CampaignMonitor`], the lists and campaigns of one client.
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

pub use crate::client::CampaignMonitorClient;

/// The lists and campaigns of one client of an account through the
/// `newsletter/` verbs, ie
/// `<CampaignMonitor account=$entity:campaign_monitor verbs=["newsletter"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<CampaignMonitor>)]
pub struct CampaignMonitor {
	/// The [`CampaignMonitorAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The client by name or id, needed where the account has several.
	#[reflect(default)]
	pub client: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `subscriptions`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, fifteen minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for CampaignMonitor {
	const ID: &'static str = "campaign_monitor";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.client.as_deref() }
	/// A key has none: it does whatever its account may.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			CampaignMonitorAccount::base()?,
			Audience::Account,
			CampaignMonitorReader,
		)?;
		let client = CampaignMonitorClient::new(api, mount.tenant()?);
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(
			Verb::shared::<CampaignMonitorSendCampaign>(
				"campaign_monitor/send-campaign/:campaign",
			)
			.and(VerbLabel::Permanent)
			.shows(CampaignMonitorSendCampaign::describe),
		);
		mount.feed(client.changed_subscriptions());
		mount.hook(CampaignMonitorHook(client));
		OK
	}
}
