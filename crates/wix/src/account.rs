//! [`WixAccount`], one site by an account's key.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One Wix site, reached by an
/// [API key](https://dev.wix.com/docs/overview/auth-permissions/authentication-methods)
/// of the account it is in, which may do what was ticked as it was made.
///
/// ```bsx
/// <WixAccount bx:ref="site" name="site" secret="SITE_WIX"
/// 	site="6f3a1c52-0d4e-4b8a-9c71-2e5d8f60ab14"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<WixAccount>)]
pub struct WixAccount {
	/// What a command calls it, ie `site`.
	pub name: SmolStr,
	/// The name of the secret holding the API key.
	pub secret: SmolStr,
	/// The site's id, the part of its dashboard's address after `/dashboard/`,
	/// a key being of an account and not of a site.
	pub site: SmolStr,
}

impl WixAccount {
	/// What every address of the API is under.
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://www.wixapis.com")
	}

	/// `api` as it asks of this
	/// [one site](https://dev.wix.com/docs/api-reference/articles/authentication/rest-api-authentication).
	pub(crate) fn sited(&self, api: ApiClient) -> ApiClient {
		api.with_header("wix-site-id", self.site.trim())
	}
}

impl VendorAccountProvider for WixAccount {
	fn vendor(&self) -> &'static str { Wix::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The key alone, with no `Bearer` before it.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: default(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let api = ApiClient::new(Wix::ID, Self::base()?, auth, WixReader);
		self.sited(api).xok()
	}

	/// The site the key was asked of, by its
	/// [properties](https://dev.wix.com/docs/api-reference/business-management/site-properties/properties/get-site-properties).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		#[derive(Deserialize)]
		struct WireSite {
			properties: WireProperties,
		}
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireProperties {
			site_display_name: Option<SmolStr>,
			business_name: Option<SmolStr>,
		}
		let id = SmolStr::from(self.site.trim());
		Box::pin(async move {
			let properties = api
				.send(
					"read site",
					Request::get("site-properties/v4/properties"),
					Resend::Safe,
				)
				.await?
				.json::<WireSite>()?
				.properties;
			VendorAccountIdentity {
				id: Some(id),
				name: WireText::read(properties.site_display_name)
					.or(WireText::read(properties.business_name)),
			}
			.xok()
		})
	}
}
