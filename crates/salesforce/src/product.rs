//! [`Salesforce`], the contacts of an org.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The contacts of an org through the `contacts/` verbs, as the user signed in
/// may see and change them, ie
/// `<Salesforce account=$entity:salesforce verbs=["contacts"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Salesforce>)]
pub struct Salesforce {
	/// The [`SalesforceAccount`] it signs in with.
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

impl Salesforce {
	/// As many at once as the least org allows
	/// [requests of 20 seconds](https://developer.salesforce.com/docs/atlas.en-us.salesforce_app_limits_cheatsheet.meta/salesforce_app_limits_cheatsheet/salesforce_app_limits_platform_api.htm),
	/// no limit being told of shorter ones but a day's.
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 300,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Salesforce {
	const ID: &'static str = "salesforce";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// One [scope](https://developer.salesforce.com/docs/atlas.en-us.mobile_sdk.meta/mobile_sdk/oauth_scope_parameter_values.htm)
	/// for everything, none being narrower.
	fn scopes() -> Vec<ScopeNeed> {
		[
			"contacts/list",
			"contacts/updated",
			"contacts/get",
			"contacts/find",
			"contacts/create",
			"contacts/update",
			"watch/contacts",
		]
		.into_iter()
		.map(|used_by| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse("api"), ScopeSet::parse("full")],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let base = mount.vendor::<SalesforceAccount>()?.base()?;
		let api = mount.api(base, Audience::Account, SalesforceReader)?;
		let client = SalesforceClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
		};
		mount.contract(ContactBook::new(client.clone()))?;
		mount.feed(client);
		OK
	}
}
