//! [`AirtableAccount`], a user of Airtable by a token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A user of Airtable by a
/// [personal access token](https://airtable.com/developers/web/guides/personal-access-tokens),
/// which reaches the bases and does the things it was given as it was made.
///
/// ```bsx
/// <AirtableAccount bx:ref="studio" name="studio" secret="STUDIO_AIRTABLE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<AirtableAccount>)]
pub struct AirtableAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl AirtableAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.airtable.com/v0";
}

impl VendorAccountProvider for AirtableAccount {
	fn vendor(&self) -> &'static str { Airtable::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Airtable::ID,
			Url::parse(Self::BASE)?,
			auth,
			AirtableReader,
		)
		.xok()
	}

	/// By [Get user ID & scopes](https://airtable.com/developers/web/api/get-user-id-scopes),
	/// which tells an email only to a token allowed it.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read user", Request::get("meta/whoami"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.email,
			}
			.xok()
		})
	}

	/// A base, which holds tables.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			let mut tenants = Vec::new();
			let mut offset = None::<SmolStr>;
			loop {
				let mut request = Request::get("meta/bases");
				if let Some(offset) = &offset {
					request = request.with_param("offset", offset);
				}
				let page = api
					.send("list bases", request, Resend::Safe)
					.await?
					.json::<WireBases>()?;
				tenants.extend(page.bases.into_iter().map(|base| Tenant {
					id: base.id,
					name: base.name,
				}));
				offset = page.offset;
				if offset.is_none() {
					return tenants.xok();
				}
			}
		})
	}
}
