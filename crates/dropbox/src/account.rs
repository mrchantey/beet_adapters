//! [`DropboxAccount`], a person's sign-in to Dropbox.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A person's Dropbox, signed in through an app they registered.
///
/// ```bsx
/// <DropboxAccount bx:ref="office" name="office" client_id="YOUR_APP_KEY"
/// 	secret="OFFICE_DROPBOX"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<DropboxAccount>)]
pub struct DropboxAccount {
	/// What a command calls it, ie `office`.
	pub name: SmolStr,
	/// The app's key, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the app's own, which signing in here does
	/// not need.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// The port of the redirect URI registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl DropboxAccount {
	/// The port of `http://localhost:8742/callback`, the redirect URI to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
}

impl VendorAccountProvider for DropboxAccount {
	fn vendor(&self) -> &'static str { Dropbox::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By its [code flow with PKCE](https://docs.dropboxapi.com/dropbox-api/docs/oauth).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: match &self.client_secret {
					Some(name) => ClientAuth::Body(StoredSecret::new(
						secrets.clone(),
						SecretRef::new(name.clone()),
					)),
					None => ClientAuth::Public,
				},
				authorize: Some(Url::parse(
					"https://www.dropbox.com/oauth2/authorize",
				)?),
				token: Url::parse("https://api.dropboxapi.com/oauth2/token")?,
				// its own is no RFC 7009, being asked with the token it ends
				revoke: None,
				device: None,
				// "refresh tokens don't expire automatically and can be reused"
				refresh: RefreshRule::Reusable,
				idle: None,
				pkce: PkceUse::S256,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(
						self.redirect_port.unwrap_or(Self::REDIRECT_PORT),
					),
					path: "/callback".into(),
				},
				// without it there is no refresh token
				authorize_params: vec![(
					"token_access_type".into(),
					"offline".into(),
				)],
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: ScopeSet::parse(DropboxClient::ACCOUNT),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let base = Url::parse(DropboxClient::API)?;
		ApiClient::new(Dropbox::ID, base, auth, DropboxReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let account = DropboxClient::current_account(&api).await?;
			VendorAccountIdentity {
				id: Some(account.account_id),
				name: Some(account.email),
			}
			.xok()
		})
	}
}
