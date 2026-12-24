//! [`CampaignMonitorAccount`], a Campaign Monitor account by its API key.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A Campaign Monitor account, signed in with
/// [its API key](https://help.campaignmonitor.com/articles/Knowledge/api-keys),
/// which reaches every client it has.
///
/// ```bsx
/// <CampaignMonitorAccount bx:ref="campaign_monitor" name="studio" secret="STUDIO_CAMPAIGN_MONITOR"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<CampaignMonitorAccount>)]
pub struct CampaignMonitorAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl CampaignMonitorAccount {
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://api.createsend.com/api/v3.3/")
	}

	async fn clients(
		api: &ApiClient,
		action: &'static str,
	) -> Result<Vec<Tenant>> {
		api.send(action, Request::get("clients.json"), Resend::Safe)
			.await?
			.json::<Vec<WireClient>>()?
			.into_iter()
			.map(|client| Tenant {
				id: client.id,
				name: client.name,
			})
			.collect::<Vec<_>>()
			.xok()
	}
}

impl VendorAccountProvider for CampaignMonitorAccount {
	fn vendor(&self) -> &'static str { CampaignMonitor::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The key as a user name, by
	/// [its guide](https://www.campaignmonitor.com/api/v3-3/getting-started/).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::BasicUsername).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			CampaignMonitor::ID,
			Self::base()?,
			auth,
			CampaignMonitorReader,
		)
		.xok()
	}

	/// The one client of an account with one. Nothing names an account itself
	/// but its people.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let mut clients = Self::clients(&api, "read account").await?;
			match clients.len() {
				1 => {
					let Tenant { id, name } = clients.remove(0);
					VendorAccountIdentity {
						id: Some(id),
						name: Some(name),
					}
				}
				_ => VendorAccountIdentity {
					id: None,
					name: None,
				},
			}
			.xok()
		})
	}

	/// A client, whose lists and campaigns are its own.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move { Self::clients(&api, "list clients").await })
	}
}
