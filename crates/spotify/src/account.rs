//! [`SpotifyAccount`], a user of Spotify who signed in.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of Spotify, signed in through an app its user registered.
///
/// ```bsx
/// <SpotifyAccount bx:ref="home" name="home"
/// 	client_id="AppClientId" secret="HOME_SPOTIFY"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SpotifyAccount>)]
pub struct SpotifyAccount {
	/// What a command calls it, ie `home`.
	pub name: SmolStr,
	/// The app's client id, whose secret is never needed.
	pub client_id: SmolStr,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
}

impl SpotifyAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.spotify.com/v1/";
	/// How long a refresh token lasts, from the day the user signed in however
	/// often it is used.
	const LASTS: Duration = Duration::from_secs(180 * 24 * 60 * 60);
}

impl VendorAccountProvider for SpotifyAccount {
	fn vendor(&self) -> &'static str { Spotify::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By the [authorization code with PKCE](https://developer.spotify.com/personal/documentation/web-api/concepts/authorization-code-pkce-flow),
	/// whose loopback address is matched but for its
	/// [port](https://developer.spotify.com/personal/documentation/web-api/concepts/redirect_uri).
	/// A refresh token that another [replaces](https://developer.spotify.com/personal/documentation/web-api/concepts/refresh-tokens)
	/// "stops working", and no page names an address that ends one.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Public,
				authorize: Some(Url::parse(
					"https://accounts.spotify.com/authorize",
				)?),
				token: Url::parse("https://accounts.spotify.com/api/token")?,
				revoke: None,
				device: None,
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: None,
				pkce: PkceUse::S256,
				redirect: default(),
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Spotify::ID,
			Url::parse(Self::BASE)?,
			auth,
			SpotifyReader,
		)
		.xok()
	}

	/// By `GET /me`, whose `account_id` "never changes" where the user's id may
	/// ([Spotify URIs and IDs](https://developer.spotify.com/personal/documentation/web-api/concepts/spotify-uris-ids)).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("get user", Request::get("me"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.account_id),
				name: user.display_name,
			}
			.xok()
		})
	}

	/// "Counted from when the user authorizes your app"
	/// ([Refresh tokens](https://developer.spotify.com/personal/documentation/web-api/concepts/refresh-tokens)).
	fn session_lasts(&self) -> Option<Duration> { Some(Self::LASTS) }

	/// Where a user finds the apps they allowed, and removes one
	/// ([Access token](https://developer.spotify.com/personal/documentation/web-api/concepts/access-token)).
	fn grants_page(&self) -> Option<Url> {
		Url::parse("https://www.spotify.com/account/apps/").ok()
	}
}
