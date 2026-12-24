//! [`CalendlyAccount`], one person's own access token.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A [personal access token](https://developer.calendly.com/docs/authentication/how-to-authenticate-with-personal-access-tokens)
/// a person made for themselves, reaching what they do.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<CalendlyAccount>)]
pub struct CalendlyAccount {
	/// What a command calls it, ie `work`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl CalendlyAccount {
	pub(crate) const BASE: &'static str = "https://api.calendly.com";

	/// Whose token it is.
	pub(crate) async fn user(api: &ApiClient) -> Result<WireUser> {
		api.send("get the user", Request::get("users/me"), Resend::Safe)
			.await?
			.json::<WireResource<WireUser>>()?
			.resource
			.xok()
	}
}

impl VendorAccountProvider for CalendlyAccount {
	fn vendor(&self) -> &'static str { "calendly" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			"calendly",
			Url::parse(Self::BASE)?,
			auth,
			CalendlyReader,
		)
		.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = Self::user(&api).await?;
			VendorAccountIdentity {
				id: Some(user.uri.id()?.into()),
				name: Some(user.name),
			}
			.xok()
		})
	}
}
