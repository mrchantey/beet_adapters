//! [`CloudbedsAccount`], an API key and the properties it reaches.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// An [API key](https://developers.cloudbeds.com/docs/quickstart-guide-api-authentication-for-property-level-users)
/// a property made for itself, reaching that property or each of its group.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<CloudbedsAccount>)]
pub struct CloudbedsAccount {
	/// What a command calls it, ie `inn`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl CloudbedsAccount {
	pub(crate) const BASE: &'static str = "https://api.cloudbeds.com/api/v1.3";

	/// Every property the key reaches.
	pub(crate) async fn properties(
		api: &ApiClient,
	) -> Result<Vec<WireProperty>> {
		const PAGE: usize = 100;
		let mut properties = Vec::new();
		loop {
			let page = properties.len() / PAGE + 1;
			let request = Request::get("getHotels")
				.with_param("pageNumber", &page.to_string())
				.with_param("pageSize", &PAGE.to_string());
			let reply = api
				.send("list properties", request, Resend::Safe)
				.await?
				.json::<WireList<WireProperty>>()?;
			let is_last = reply.data.len() < PAGE;
			properties.extend(reply.data);
			if is_last {
				return properties.xok();
			}
		}
	}
}

impl VendorAccountProvider for CloudbedsAccount {
	fn vendor(&self) -> &'static str { "cloudbeds" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			"cloudbeds",
			Url::parse(Self::BASE)?,
			auth,
			CloudbedsReader,
		)
		.xok()
	}

	/// The first property's, a key naming no person.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			match Self::properties(&api).await?.into_iter().next() {
				Some(first) => VendorAccountIdentity {
					id: Some(first.property_id.0),
					name: Some(first.property_name),
				},
				None => default(),
			}
			.xok()
		})
	}

	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			Self::properties(&api)
				.await?
				.into_iter()
				.map(|property| Tenant {
					id: property.property_id.0,
					name: property.property_name,
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}
}
