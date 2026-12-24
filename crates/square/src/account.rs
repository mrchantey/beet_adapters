//! [`SquareAccount`], an application of one Square seller.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One Square seller, reached by the
/// [personal access token](https://developer.squareup.com/docs/build-basics/access-tokens)
/// of an application of theirs, which may do anything there.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SquareAccount>)]
pub struct SquareAccount {
	/// What a command calls it, ie `shop`.
	pub name: SmolStr,
	/// The name of the secret holding the access token.
	pub secret: SmolStr,
	/// Whether the token is of the sandbox, whose money is not real.
	#[reflect(default)]
	pub is_sandbox: bool,
	/// The name of the secret holding the signature key of a webhook
	/// subscription made by hand. One made by `changes/register` needs none
	/// named.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl SquareAccount {
	/// The [version](https://developer.squareup.com/docs/build-basics/versioning-overview)
	/// every request names, whatever the application's own.
	pub(crate) const VERSION: &'static str = "2026-12-16";

	/// What the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		Url::parse(match self.is_sandbox {
			true => "https://connect.squareupsandbox.com",
			false => "https://connect.squareup.com",
		})
	}
}

#[derive(Deserialize)]
struct WireMerchantAnswer {
	merchant: WireMerchant,
}

#[derive(Deserialize)]
struct WireMerchant {
	id: SmolStr,
	business_name: Option<SmolStr>,
}

impl VendorAccountProvider for SquareAccount {
	fn vendor(&self) -> &'static str { "square" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("square", self.base()?, auth, SquareReader)
			.with_header("square-version", Self::VERSION)
			.xok()
	}

	/// The [seller](https://developer.squareup.com/reference/square/merchants-api/retrieve-merchant)
	/// the token is of.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let WireMerchant { id, business_name } = api
				.send(
					"read seller",
					Request::get("v2/merchants/me"),
					Resend::Safe,
				)
				.await?
				.json::<WireMerchantAnswer>()?
				.merchant;
			VendorAccountIdentity {
				id: Some(id),
				name: business_name,
			}
			.xok()
		})
	}
}
