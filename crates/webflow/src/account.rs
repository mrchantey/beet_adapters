//! [`WebflowAccount`], a site at Webflow by a token of its own.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A site at Webflow by its
/// [site token](https://developers.webflow.com/data/reference/authentication/site-token),
/// which does there what it was given as an administrator made it.
///
/// ```bsx
/// <WebflowAccount bx:ref="studio" name="studio" secret="STUDIO_WEBFLOW"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<WebflowAccount>)]
pub struct WebflowAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl WebflowAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.webflow.com/v2";

	/// By [List Sites](https://developers.webflow.com/data/reference/sites/list),
	/// which answers all of them at once.
	async fn sites(api: ApiClient) -> Result<Vec<WireSite>> {
		api.send("list sites", Request::get("sites"), Resend::Safe)
			.await?
			.json::<WireSites>()?
			.sites
			.xok()
	}
}

impl VendorAccountProvider for WebflowAccount {
	fn vendor(&self) -> &'static str { Webflow::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Webflow::ID,
			Url::parse(Self::BASE)?,
			auth,
			WebflowReader,
		)
		.xok()
	}

	/// The site, since whose token it is only an app is told.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			match Self::sites(api).await?.into_iter().next() {
				Some(site) => VendorAccountIdentity {
					id: Some(site.id),
					name: Some(site.display_name),
				},
				None => default(),
			}
			.xok()
		})
	}

	/// A site, of which a token reaches one.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			Self::sites(api)
				.await?
				.into_iter()
				.map(|site| Tenant {
					id: site.id,
					name: site.display_name,
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}
}
