//! [`LinkedInAccount`], a person's sign-in to LinkedIn.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A LinkedIn member, signed in through an app they or their organization
/// registered.
///
/// ```bsx
/// <LinkedInAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_ID"
/// 	client_secret="LINKEDIN_CLIENT" secret="GARDEN_LINKEDIN"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<LinkedInAccount>)]
pub struct LinkedInAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The app's id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's own.
	pub client_secret: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The version of the API asked for, ie `202611`,
	/// [`API_VERSION`](Self::API_VERSION) by default.
	#[reflect(default)]
	pub api_version: Option<SmolStr>,
	/// The port of the redirect URL registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl LinkedInAccount {
	/// The vendor, as errors and commands name it.
	pub const VENDOR: &'static str = "linkedin";
	/// The version this is written against, each being served for a year at
	/// least
	/// ([Versioning](https://learn.microsoft.com/en-us/linkedin/marketing/versioning)).
	pub const API_VERSION: &'static str = "202611";
	/// The port of `http://localhost:8742/callback`, the redirect URL to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
}

impl VendorAccountProvider for LinkedInAccount {
	fn vendor(&self) -> &'static str { Self::VENDOR }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By its [3-legged flow](https://learn.microsoft.com/en-us/linkedin/shared/authentication/authorization-code-flow).
	///
	/// A scope the app was not given fails the whole sign in, and an app for a
	/// page may not have those that name a person, so each product asks for its
	/// own and nothing is asked for beside them.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://www.linkedin.com/oauth/v2/authorization",
				)?),
				token: Url::parse(
					"https://www.linkedin.com/oauth/v2/accessToken",
				)?,
				revoke: None,
				device: None,
				// where the app was approved for one, else there is none
				refresh: RefreshRule::Reusable,
				idle: None,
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
				// said of a refresh token that lapsed or was revoked
				// (https://learn.microsoft.com/en-us/linkedin/shared/authentication/programmatic-refresh-tokens)
				dialect: OAuthDialect {
					refused: &["invalid_request"],
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let base = LinkedInClient::base()?;
		ApiClient::new(Self::VENDOR, base, auth, LinkedInReader).xok()
	}

	/// Nobody where the grant is a page's alone, LinkedIn refusing to name who
	/// signed in and so having taken the token.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			match LinkedInClient::member(&api).await {
				Ok(member) => VendorAccountIdentity {
					id: Some(member.sub),
					name: member.name,
				}
				.xok(),
				Err(err) if LinkedInClient::is_withheld(&err) => {
					VendorAccountIdentity::default().xok()
				}
				Err(err) => Err(err),
			}
		})
	}
}
