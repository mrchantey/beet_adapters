//! [`RaiselyAccount`], one campaign.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One campaign on Raisely, by the
/// [key](https://developers.raisely.com/docs/authentication-1) it has, which
/// does whatever an administrator may.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<RaiselyAccount>)]
pub struct RaiselyAccount {
	/// What a command calls it, ie `run`.
	pub name: SmolStr,
	/// The campaign's uuid, shown beside its key.
	pub campaign: SmolStr,
	/// The name of the secret holding the campaign's API key.
	pub secret: SmolStr,
	/// The name of the secret a webhook added by hand was given, one made here
	/// having its own.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireCampaign {
	uuid: SmolStr,
	name: SmolStr,
}

impl RaiselyAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.raisely.com/v3";

	/// The campaign's id, refused where it is an address or a path to another.
	pub(crate) fn campaign(&self) -> Result<SmolStr> {
		let is_id = !self.campaign.is_empty()
			&& self
				.campaign
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '-');
		match is_id {
			true => self.campaign.clone().xok(),
			false => bevybail!(
				"`campaign` is the uuid Raisely shows beside the key, under \
				 Settings, API & Webhooks"
			),
		}
	}
}

impl VendorAccountProvider for RaiselyAccount {
	fn vendor(&self) -> &'static str { Raisely::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Raisely::ID,
			Url::parse(Self::BASE)?,
			auth,
			RaiselyReader,
		)
		.xok()
	}

	/// The campaign, once the key has been
	/// [proven](https://developers.raisely.com/reference/getauthenticate.md),
	/// anybody being shown a campaign. The administrator a key stands for is
	/// not named, being only the first there is.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let campaign = self.campaign();
		Box::pin(async move {
			let campaign = campaign?;
			api.send("check key", Request::get("authenticate"), Resend::Safe)
				.await?;
			let found = api
				.send(
					"get campaign",
					Request::get(format!("campaigns/{campaign}")),
					Resend::Safe,
				)
				.await?
				.json::<WireData<WireCampaign>>()?
				.data;
			// a path finds one too, and names no donation's
			if found.uuid != campaign {
				bevybail!(
					"the campaign `{campaign}` has the uuid `{}`: name it by \
					 that",
					found.uuid
				);
			}
			VendorAccountIdentity {
				id: Some(found.uuid),
				name: Some(found.name),
				..default()
			}
			.xok()
		})
	}
}
