//! [`KlaviyoAccount`], a Klaviyo account by a private key of its own.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Klaviyo account, signed in with a private API key, which reaches what the
/// scopes chosen as it was made allow.
///
/// ```bsx
/// <KlaviyoAccount bx:ref="klaviyo" name="studio" secret="STUDIO_KLAVIYO"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<KlaviyoAccount>)]
pub struct KlaviyoAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl KlaviyoAccount {
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://a.klaviyo.com/api/")
	}

	/// `api` asking in the one
	/// [revision](https://developers.klaviyo.com/en/docs/api_versioning_and_deprecation_policy)
	/// these types are written from.
	pub(crate) fn revised(api: ApiClient) -> ApiClient {
		api.with_header("revision", "2026-10-15")
			.with_header("accept", KlaviyoClient::JSON_API)
	}
}

impl VendorAccountProvider for KlaviyoAccount {
	fn vendor(&self) -> &'static str { Klaviyo::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [its authentication](https://developers.klaviyo.com/en/docs/authenticate_).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: "Klaviyo-API-Key ".into(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Klaviyo::ID, Self::base()?, auth, KlaviyoReader)
			.xmap(Self::revised)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			// a key is of one account, the only one listed
			let account = api
				.send("read account", Request::get("accounts"), Resend::Safe)
				.await?
				.json::<WirePage<WireAccount>>()?
				.data
				.into_iter()
				.next();
			VendorAccountIdentity {
				name: account.as_ref().map(|account| {
					account
						.attributes
						.contact_information
						.organization_name
						.clone()
				}),
				id: account.map(|account| account.id),
			}
			.xok()
		})
	}
}
