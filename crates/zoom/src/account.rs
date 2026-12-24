//! [`ZoomAccount`], a user of Zoom who signed in.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of Zoom, signed in through an app its user registered.
///
/// ```bsx
/// <ZoomAccount bx:ref="office" name="office"
/// 	client_id="PublicClientId" secret="OFFICE_ZOOM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<ZoomAccount>)]
pub struct ZoomAccount {
	/// What a command calls it, ie `office`.
	pub name: SmolStr,
	/// The app's public client id, which goes with no secret.
	pub client_id: SmolStr,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
}

impl ZoomAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.zoom.us/v2/";
	/// Names the user, and nothing more of them.
	const IDENTITY: &'static str = "user:read:user";
	/// How long a refresh token lasts, each refresh giving another.
	const IDLE: Duration = Duration::from_secs(90 * 24 * 60 * 60);
}

impl VendorAccountProvider for ZoomAccount {
	fn vendor(&self) -> &'static str { Zoom::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By the flow of a public client
	/// ([PKCE](https://developers.zoom.us/docs/integrations/pkce/)), whose
	/// loopback address is matched but for its port. A device code needs the
	/// client's secret.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Public,
				authorize: Some(Url::parse("https://zoom.us/oauth/authorize")?),
				token: Url::parse("https://zoom.us/oauth/token")?,
				revoke: Some(Url::parse("https://zoom.us/oauth/revoke")?),
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256,
				redirect: default(),
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: OAuthDialect {
					revokes: RevokedToken::Access,
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: ScopeSet::from_iter([Self::IDENTITY]),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Zoom::ID, Url::parse(Self::BASE)?, auth, ZoomReader)
			.xok()
	}

	/// ([Get a user](https://developers.zoom.us/docs/api/users/#tag/users/GET/users/{userId}))
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("get user", Request::get("users/me"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.email,
			}
			.xok()
		})
	}

	/// Where a user finds the apps they added, and removes one.
	fn grants_page(&self) -> Option<Url> {
		Url::parse("https://marketplace.zoom.us/").ok()
	}
}
