//! [`TwitchAccount`], a user of Twitch who signed in.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of Twitch, signed in through an app its user registered.
///
/// ```bsx
/// <TwitchAccount bx:ref="stage" name="stage"
/// 	client_id="AppClientId" secret="STAGE_TWITCH"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TwitchAccount>)]
pub struct TwitchAccount {
	/// What a command calls it, ie `stage`.
	pub name: SmolStr,
	/// The client id of an app whose type is `Public`, which has no secret.
	pub client_id: SmolStr,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
	/// The port of the redirect address the app registers,
	/// `http://localhost:8742/callback` by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl TwitchAccount {
	/// What every address of the [API](https://dev.twitch.tv/docs/api/reference)
	/// is under.
	pub(crate) const BASE: &'static str = "https://api.twitch.tv/helix/";
	/// What every address of a [sign in](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth)
	/// is under.
	const AUTH: &'static str = "https://id.twitch.tv/oauth2/";
	/// How long the [refresh token](https://dev.twitch.tv/docs/authentication/refresh-tokens)
	/// of a `Public` client lasts, each refresh giving another.
	const IDLE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

	fn auth_url(path: &str) -> Result<Url> {
		Url::parse(&format!("{}{path}", Self::AUTH))
	}
}

impl VendorAccountProvider for TwitchAccount {
	fn vendor(&self) -> &'static str { Twitch::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By the [authorization code with PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth)
	/// of a `Public` client. A refresh token of one is used once, and a refusal
	/// of it is a `Bad Request`
	/// ([Refreshing](https://dev.twitch.tv/docs/authentication/refresh-tokens)).
	///
	/// The device code flow asks for its `scopes` under a name of Twitch's own.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Public,
				authorize: Some(Self::auth_url("authorize")?),
				token: Self::auth_url("token")?,
				revoke: Some(Self::auth_url("revoke")?),
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(
						self.redirect_port
							.unwrap_or(RedirectShape::PASTED_PORT),
					),
					path: "/callback".into(),
				},
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: OAuthDialect {
					revokes: RevokedToken::Access,
					refused: &["Bad Request", "Unauthorized"],
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Twitch::ID, Url::parse(Self::AUTH)?, auth, TwitchReader)
			.xok()
	}

	/// By [validating](https://dev.twitch.tv/docs/authentication/validate-tokens)
	/// the token, which every app that keeps a session is asked to.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		#[derive(Deserialize)]
		struct Validated {
			user_id: SmolStr,
			login: SmolStr,
		}
		Box::pin(async move {
			let user = api
				.send("validate token", Request::get("validate"), Resend::Safe)
				.await?
				.json::<Validated>()?;
			VendorAccountIdentity {
				id: Some(user.user_id),
				name: Some(user.login),
			}
			.xok()
		})
	}

	/// Where a user [disconnects](https://dev.twitch.tv/docs/authentication/refresh-tokens)
	/// an app.
	fn grants_page(&self) -> Option<Url> {
		Url::parse("https://www.twitch.tv/settings/connections").ok()
	}
}
