//! [`InstagramAccount`], a sign in of Instagram's own.
use crate::inbox::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An access token of Instagram's own login, for one professional account. It
/// needs no Facebook Page, and works at Instagram's own host alone, so it is no
/// [`MetaAccount`].
///
/// A token lasts 60 days, and is renewed in its secret once a week as it is
/// used.
///
/// ```bsx
/// <InstagramAccount bx:ref="garden" name="garden" secret="GARDEN_INSTAGRAM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<InstagramAccount>)]
pub struct InstagramAccount {
	pub name: SmolStr,
	/// The name of the secret holding the access token, which its renewals are
	/// kept in too.
	pub secret: SmolStr,
}

impl InstagramAccount {
	/// The Graph API as a token of Instagram's own login is taken by
	/// ([Overview](https://developers.facebook.com/documentation/instagram-platform/overview)).
	pub(crate) const BASE: &'static str = "https://graph.instagram.com/v27.0";
	/// What is asked of whoever a token is of.
	pub(crate) const OWNER_FIELDS: &'static str = "user_id,username";
}

impl VendorAccountProvider for InstagramAccount {
	fn vendor(&self) -> &'static str { "instagram" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<SignIn> {
		SignIn::Renewed {
			placement: KeyPlacement::Bearer,
			renewal: Arc::new(InstagramRenewal),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("instagram", Url::parse(Self::BASE)?, auth, MetaReader)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let request =
				Request::get("me").with_param("fields", Self::OWNER_FIELDS);
			let owner = api
				.send("get me", request, Resend::Safe)
				.await?
				.json::<InboxOwner>()?
				.into_person()?;
			VendorAccountIdentity {
				id: Some(owner.id),
				name: owner.name,
			}
			.xok()
		})
	}
}

/// "Refresh a long-lived accesstoken that is at least 24 hours old but has not
/// expired. Refreshed tokens are valid for 60 days"
/// ([Refresh access token](https://developers.facebook.com/documentation/instagram-platform/reference/refresh_access_token)).
struct InstagramRenewal;

impl KeyRenewal for InstagramRenewal {
	fn every(&self) -> Duration { Duration::from_secs(7 * 24 * 60 * 60) }

	fn renew(
		&self,
		key: SecretValue,
		transport: Option<ApiTransport>,
	) -> Reply<SecretValue> {
		#[derive(Deserialize)]
		struct Renewed {
			access_token: String,
		}
		Box::pin(async move {
			// its path is under no version
			let client = ApiClient::new(
				"instagram",
				Url::parse("https://graph.instagram.com")?,
				Arc::new(TokenParam(key)),
				MetaReader,
			);
			let client = match transport {
				Some(transport) => client.with_transport(transport),
				None => client,
			};
			let request = Request::get("refresh_access_token")
				.with_param("grant_type", "ig_refresh_token");
			client
				.send("renew token", request, Resend::Safe)
				.await?
				.json::<Renewed>()?
				.access_token
				.xmap(SecretValue::from)
				.xok()
		})
	}
}

/// A token where its renewal reads it, in the address.
struct TokenParam(SecretValue);

impl RequestAuth for TokenParam {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let request =
			request.with_param("access_token", self.0.expose().trim());
		Box::pin(async move { request.xok() })
	}
}
