//! [`TikTokAccount`], a creator's sign-in to TikTok.
use crate::api::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A TikTok account, signed in through an app its user registered.
///
/// ```bsx
/// <TikTokAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_KEY"
/// 	client_secret="GARDEN_TIKTOK_CLIENT" secret="GARDEN_TIKTOK"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TikTokAccount>)]
pub struct TikTokAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The app's *client key*, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's own.
	pub client_secret: SmolStr,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
	/// The port of the redirect URI registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl TikTokAccount {
	/// The port of `http://127.0.0.1:8742/callback`, the redirect URI to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// Names the account, and nothing more of it
	/// ([scopes](https://developers.tiktok.com/doc/tiktok-api-scopes)).
	const IDENTITY: &'static str = "user.info.basic";
	/// How long a refresh token lasts, each refresh giving another.
	const IDLE: Duration = Duration::from_secs(180 * 24 * 60 * 60);
}

impl VendorAccountProvider for TikTokAccount {
	fn vendor(&self) -> &'static str { TikTok::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [Login Kit for desktop](https://developers.tiktok.com/doc/login-kit-desktop),
	/// whose challenge is written in hex, and
	/// [its tokens](https://developers.tiktok.com/doc/oauth-user-access-token-management).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://www.tiktok.com/v2/auth/authorize/",
				)?),
				token: Url::parse(
					"https://open.tiktokapis.com/v2/oauth/token/",
				)?,
				revoke: Some(Url::parse(
					"https://open.tiktokapis.com/v2/oauth/revoke/",
				)?),
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256Hex,
				redirect: RedirectShape {
					host: LoopbackHost::Ip,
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
					client_id: "client_key",
					scope_separator: ",",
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
		let base = Url::parse(TikTokApi::BASE)?;
		ApiClient::new(TikTok::ID, base, auth, TikTokReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move { TikTokApi::identity(&api).await })
	}
}
