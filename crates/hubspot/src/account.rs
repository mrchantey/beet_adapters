//! [`HubSpotAccount`], a HubSpot account by a service key of its own.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A HubSpot account, signed in with a service key, which reaches what the
/// scopes chosen for it allow.
///
/// ```bsx
/// <HubSpotAccount bx:ref="hubspot" name="studio" secret="STUDIO_HUBSPOT"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<HubSpotAccount>)]
pub struct HubSpotAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl HubSpotAccount {
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://api.hubapi.com/")
	}
}

impl VendorAccountProvider for HubSpotAccount {
	fn vendor(&self) -> &'static str { HubSpot::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [service keys](https://developers.hubspot.com/docs/apps/developer-platform/build-apps/authentication/account-service-keys),
	/// the token of an app of the account's own being sent alike.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(HubSpot::ID, Self::base()?, auth, HubSpotReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let url = HubSpotClient::path("account-info", &["details"])?;
			let account = api
				.send("read account", Request::get(url), Resend::Safe)
				.await?
				.json::<WireAccount>()?;
			VendorAccountIdentity {
				id: SmolStr::from(account.portal_id.to_string()).xsome(),
				name: account.portal_name,
			}
			.xok()
		})
	}
}
