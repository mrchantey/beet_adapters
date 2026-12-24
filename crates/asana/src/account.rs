//! [`AsanaAccount`], a user of Asana by a token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of Asana, signed in with a personal access token, which reaches
/// whatever they do.
///
/// ```bsx
/// <AsanaAccount bx:ref="asana" name="workshop" secret="WORKSHOP_ASANA"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<AsanaAccount>)]
pub struct AsanaAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl AsanaAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://app.asana.com/api/1.0/";
}

impl VendorAccountProvider for AsanaAccount {
	fn vendor(&self) -> &'static str { Asana::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [personal access tokens](https://developers.asana.com/docs/personal-access-token).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Asana::ID, Url::parse(Self::BASE)?, auth, AsanaReader)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let request =
				Request::get("users/me").with_param("opt_fields", "name");
			let user = api
				.send("read user", request, Resend::Safe)
				.await?
				.json::<WireData<WireNamed>>()?
				.data;
			VendorAccountIdentity {
				id: Some(user.gid),
				name: Some(user.name),
			}
			.xok()
		})
	}
}
