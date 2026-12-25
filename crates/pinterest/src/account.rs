//! [`PinterestAccount`], a person's sign-in to Pinterest.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Pinterest account, signed in through an app its user registered.
///
/// ```bsx
/// <PinterestAccount bx:ref="garden" name="garden" client_id="YOUR_APP_ID"
/// 	client_secret="GARDEN_PINTEREST_CLIENT" secret="GARDEN_PINTEREST"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<PinterestAccount>)]
pub struct PinterestAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The app's *App ID*, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the *App secret key*.
	pub client_secret: SmolStr,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
	/// The port of the redirect URI registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl PinterestAccount {
	/// The port of `http://localhost:8742/callback`, the redirect URI to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// Where the API is
	/// ([reference](https://developers.pinterest.com/docs/api/v5/)).
	pub(crate) const BASE: &'static str = "https://api.pinterest.com/v5";
	/// Names the account
	/// ([Get user account](https://developers.pinterest.com/docs/api/v5/user_account-get/)).
	const IDENTITY: &'static str = "user_accounts:read";
	/// How long a refresh token lasts, each refresh giving another.
	const IDLE: Duration = Duration::from_secs(60 * 24 * 60 * 60);
}

impl VendorAccountProvider for PinterestAccount {
	fn vendor(&self) -> &'static str { Pinterest::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [Set up authentication](https://developers.pinterest.com/docs/getting-started/set-up-authentication-and-authorization/),
	/// which has the redirect "exactly match" and says nothing of a challenge.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Basic(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://www.pinterest.com/oauth/",
				)?),
				token: Url::parse("https://api.pinterest.com/v5/oauth/token")?,
				revoke: Some(Url::parse(
					"https://api.pinterest.com/v5/oauth/token/revoke",
				)?),
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Self::IDLE),
				pkce: PkceUse::Unused,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(
						self.redirect_port.unwrap_or(Self::REDIRECT_PORT),
					),
					path: "/callback".into(),
				},
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: OAuthDialect {
					scope_separator: ",",
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: ScopeSet::from_iter([Self::IDENTITY]),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let base = Url::parse(Self::BASE)?;
		ApiClient::new(Pinterest::ID, base, auth, PinterestReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("get user", Request::get("user_account"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: user.id,
				name: user.username,
			}
			.xok()
		})
	}
}
