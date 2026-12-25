//! [`XAccount`], a person's sign-in.
use crate::api::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An account of X, signed in through an app of X's Developer Console, which
/// every call is billed to.
///
/// ```bsx
/// <XAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_ID" client_secret="X_CLIENT" secret="GARDEN_X"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<XAccount>)]
pub struct XAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The app's OAuth 2.0 client id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's own.
	pub client_secret: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The port of the redirect address registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl XAccount {
	/// The port of `http://127.0.0.1:8742/callback`, the redirect address to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.x.com/2/";
	/// How long a refresh token lasts, "about 6 months", each refresh giving
	/// another
	/// ([OAuth 1.0a token exchange](https://docs.x.com/fundamentals/authentication/oauth-2-0/oauth-1-0a-token-exchange)).
	const IDLE: Duration = Duration::from_secs(180 * 24 * 60 * 60);
}

impl VendorAccountProvider for XAccount {
	fn vendor(&self) -> &'static str { XPosts::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [OAuth 2.0 with PKCE](https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code).
	/// A refresh token is good once.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Basic(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://x.com/i/oauth2/authorize",
				)?),
				token: Url::parse("https://api.x.com/2/oauth2/token")?,
				revoke: Some(Url::parse("https://api.x.com/2/oauth2/revoke")?),
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256,
				// "`http://127.0.0.1` (not `localhost`)"
				// (https://docs.x.com/fundamentals/developer-apps)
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
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// whose account it is, and a refresh token
			scopes: ScopeSet::parse("offline.access tweet.read users.read"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(XPosts::ID, Url::parse(Self::BASE)?, auth, XReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = XApi { api }.user().await?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: Some(user.username),
			}
			.xok()
		})
	}
}
