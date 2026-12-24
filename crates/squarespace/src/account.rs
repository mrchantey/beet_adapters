//! [`SquarespaceAccount`], one site by a key of its own.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One Squarespace site, reached by an
/// [API key](https://developers.squarespace.com/commerce-apis/authentication-and-permissions)
/// made in its settings, which may do what was ticked as it was made.
///
/// ```bsx
/// <SquarespaceAccount bx:ref="site" name="site" secret="SITE_SQUARESPACE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SquarespaceAccount>)]
pub struct SquarespaceAccount {
	/// What a command calls it, ie `site`.
	pub name: SmolStr,
	/// The name of the secret holding the API key.
	pub secret: SmolStr,
}

impl SquarespaceAccount {
	/// What every address of the API is under.
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://api.squarespace.com")
	}

	/// A request that does not say what sends it is
	/// [refused](https://developers.squarespace.com/commerce-apis/making-requests).
	pub(crate) fn named(api: ApiClient) -> ApiClient {
		api.with_header("user-agent", "beet_adapters")
	}
}

impl VendorAccountProvider for SquarespaceAccount {
	fn vendor(&self) -> &'static str { Squarespace::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Squarespace::ID, Self::base()?, auth, SquarespaceReader)
			.xmap(Self::named)
			.xok()
	}

	/// The site the key is of, which any key may read.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let site = WireSite::read(&api).await?;
			VendorAccountIdentity {
				id: Some(site.id),
				name: site.title,
			}
			.xok()
		})
	}
}
