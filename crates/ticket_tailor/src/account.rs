//! [`TicketTailorAccount`], one box office.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One box office on Ticket Tailor, by an
/// [API key](https://developers.tickettailor.com/docs/intro#authentication) of
/// its own, which does what the roles chosen for it allow.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TicketTailorAccount>)]
pub struct TicketTailorAccount {
	/// What a command calls it, ie `gardens`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
	/// The name of the secret holding what the box office signs its webhooks
	/// with, several of them parted by spaces.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl TicketTailorAccount {
	/// What every address of the API is under, `v1` or `v2` coming next.
	pub(crate) const BASE: &'static str = "https://api.tickettailor.com";
}

impl VendorAccountProvider for TicketTailorAccount {
	fn vendor(&self) -> &'static str { TicketTailor::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::BasicUsername).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			TicketTailor::ID,
			Url::parse(Self::BASE)?,
			auth,
			TicketTailorReader,
		)
		.with_header("accept", "application/json")
		.xok()
	}

	/// Proves the key, then names the box office where the key's roles let it
	/// be read. The key has a name of its own, which says nothing of whose it
	/// is, so it is never given for one.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			api.send("get key", Request::get("v1/api_key"), Resend::Safe)
				.await?;
			let overview = api
				.send("get overview", Request::get("v1/overview"), Resend::Safe)
				.await;
			let name = match overview {
				Ok(overview) => {
					overview.json::<WireOverview>()?.box_office_name
				}
				Err(err)
					if TicketTailorClient::refusal(&err)
						== Some(ApiFailureKind::MissingScope) =>
				{
					None
				}
				Err(err) => return Err(err),
			};
			VendorAccountIdentity { id: None, name }.xok()
		})
	}
}
