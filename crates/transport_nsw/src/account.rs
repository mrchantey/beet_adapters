//! [`TransportNswAccount`], a key of the Open Data Hub.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An [API key](https://opendata.transport.nsw.gov.au/developers/userguide) of
/// Transport for NSW's Open Data Hub, which reads what is public and nothing of
/// whoever made it.
///
/// ```bsx
/// <TransportNswAccount bx:ref="transport" name="transport" secret="TRANSPORT_NSW"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TransportNswAccount>)]
pub struct TransportNswAccount {
	/// What a command calls it, ie `transport`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl TransportNswAccount {
	/// By the [manual](https://opendata.transport.nsw.gov.au/sites/default/files/2026-04/trip-planner-api-manual-opendataproduction-v3.3.pdf),
	/// 2.4.1.
	pub(crate) const BASE: &'static str =
		"https://api.transport.nsw.gov.au/v1/tp";
	/// Domestic Airport Station, the stop of the manual's own examples, which a
	/// key proves itself by.
	const PROOF: &'static str = "10101331";
}

impl VendorAccountProvider for TransportNswAccount {
	fn vendor(&self) -> &'static str { TransportNsw::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [API basics](https://opendata.transport.nsw.gov.au/developers/api-basics).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: "apikey ".into(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			TransportNsw::ID,
			Url::parse(Self::BASE)?,
			auth,
			TransportNswReader,
		)
		.xok()
	}

	/// No call says whose a key is, so one that finds a stop names nobody.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			TransportNswClient {
				api,
				watched: default(),
			}
			.places(Self::PROOF)
			.await?;
			VendorAccountIdentity::default().xok()
		})
	}
}
