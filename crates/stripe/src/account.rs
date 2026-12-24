//! [`StripeAccount`], a restricted key of one Stripe account.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One Stripe account, or one of its sandboxes, reached by a
/// [restricted key](https://docs.stripe.com/keys/restricted-api-keys).
///
/// A key that may do anything, `sk_`, is refused before it is sent.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<StripeAccount>)]
pub struct StripeAccount {
	/// What a command calls it, ie `shop`.
	pub name: SmolStr,
	/// The name of the secret holding the restricted key.
	pub secret: SmolStr,
	/// The name of the secret holding the signing secret of a webhook endpoint
	/// made by hand. One made by `changes/register` needs none named.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl StripeAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.stripe.com/v1";
	/// The [version](https://docs.stripe.com/api/versioning) every request
	/// names, whatever the account's own.
	pub(crate) const VERSION: &'static str = "2026-12-16.endive";
}

/// The part of an account read here.
#[derive(Deserialize)]
struct WireAccount {
	id: SmolStr,
	#[serde(default)]
	business_profile: Option<BusinessProfile>,
}

#[derive(Deserialize)]
struct BusinessProfile {
	#[serde(default)]
	name: Option<SmolStr>,
}

impl VendorAccountProvider for StripeAccount {
	fn vendor(&self) -> &'static str { "stripe" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Custom(Arc::new(RestrictedKey(StoredSecret::new(
			secrets.clone(),
			SecretRef::new(self.secret.clone()),
		))))
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("stripe", Url::parse(Self::BASE)?, auth, StripeReader)
			.with_header("stripe-version", Self::VERSION)
			.xok()
	}

	/// The account the key is of, which no published permission covers, so a
	/// key that may not ask is good and names nobody.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let answer = api
				.send("read account", Request::get("account"), Resend::Safe)
				.await;
			match answer {
				Ok(response) => {
					let account = response.json::<WireAccount>()?;
					VendorAccountIdentity {
						id: Some(account.id),
						name: account
							.business_profile
							.and_then(|profile| profile.name),
					}
					.xok()
				}
				Err(err)
					if StripeClient::is_failure(
						&err,
						ApiFailureKind::MissingScope,
					) =>
				{
					VendorAccountIdentity::default().xok()
				}
				Err(err) => Err(err),
			}
		})
	}
}

/// The key on every request, once it is known to be a restricted one.
#[derive(Clone)]
struct RestrictedKey(StoredSecret);

impl RequestAuth for RestrictedKey {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let secret = self.0.clone();
		Box::pin(async move {
			let Some(key) = secret.get().await? else {
				bevybail!("{} holds no key", secret.describe());
			};
			let key = key.expose().trim();
			// the prefixes of https://docs.stripe.com/keys
			if !key.starts_with("rk_") {
				bevybail!(
					"{} holds no restricted key, which begins `rk_`: make one \
					 with the permissions its verbs need at \
					 https://dashboard.stripe.com/apikeys",
					secret.describe()
				);
			}
			KeyPlacement::Bearer.place(request, key)
		})
	}
}
