//! [`EventbriteAccount`], a person's own token.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// An Eventbrite user by their
/// [private token](https://www.eventbrite.com/platform/api#/introduction/authentication),
/// which does whatever they may, in every organization they are of.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<EventbriteAccount>)]
pub struct EventbriteAccount {
	/// What a command calls it, ie `host`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl EventbriteAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://www.eventbriteapi.com/v3";
}

impl VendorAccountProvider for EventbriteAccount {
	fn vendor(&self) -> &'static str { Eventbrite::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Eventbrite::ID,
			Url::parse(Self::BASE)?,
			auth,
			EventbriteReader,
		)
		.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read user", Request::get("users/me/"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.name,
			}
			.xok()
		})
	}

	/// An organization, which owns events, venues and webhooks.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			let mut tenants = Vec::new();
			let mut cursor = None;
			loop {
				let request = WirePage::request(
					Request::get("users/me/organizations/"),
					cursor.as_ref(),
				);
				let page = api
					.send("list organizations", request, Resend::Safe)
					.await?
					.xmap(|answer| {
						WirePage::read::<WireOrganization>(
							"organizations",
							&answer,
						)
					})?;
				tenants.extend(page.items.into_iter().map(|held| Tenant {
					id: held.id,
					name: held.name,
				}));
				cursor = page.next;
				if cursor.is_none() {
					return tenants.xok();
				}
			}
		})
	}
}
