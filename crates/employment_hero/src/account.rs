//! [`EmploymentHeroAccount`], a person's consent to the organizations they
//! reach.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A sign-in to Employment Hero through an application its user registered,
/// reaching each organization they do.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<EmploymentHeroAccount>)]
pub struct EmploymentHeroAccount {
	/// What a command calls it, ie `cafe`.
	pub name: SmolStr,
	/// The application's client id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the application's own.
	pub client_secret: SmolStr,
	/// The port of the redirect uri registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl EmploymentHeroAccount {
	/// The port of `http://localhost:8742/callback`, the redirect uri to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str =
		"https://api.employmenthero.com/api/v1";
}

impl VendorAccountProvider for EmploymentHeroAccount {
	fn vendor(&self) -> &'static str { EmploymentHero::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [its guide](https://developer.employmenthero.com/api-references/authentication.md),
	/// whose access tokens last a quarter of an hour and whose refresh tokens
	/// have no end.
	///
	/// It reads the grant in the address of a token's request, and the
	/// application, the code and its verifier in the form.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://oauth.employmenthero.com/oauth2/authorize",
				)?),
				token: Url::parse(
					"https://oauth.employmenthero.com/oauth2/token",
				)?,
				revoke: None,
				device: None,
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
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: OAuthDialect {
					token_params: &[
						"grant_type",
						"redirect_uri",
						"refresh_token",
					],
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// they are the application's own, chosen as it is registered
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			EmploymentHero::ID,
			Url::parse(Self::BASE)?,
			auth,
			EmploymentHeroReader,
		)
		.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send(
					"read who signed in",
					Request::get("user_info"),
					Resend::Safe,
				)
				.await?
				.json::<WireData<WireUser>>()?
				.data;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.memberships.into_iter().find_map(|held| held.name),
			}
			.xok()
		})
	}

	/// An organization, which Employment Hero spells with an `s`.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			WirePage::<WireOrganization>::all(
				&api,
				"list organizations",
				"organisations",
				&[],
			)
			.await?
			.into_iter()
			.map(|held| Tenant {
				id: held.id,
				name: held.name,
			})
			.collect::<Vec<_>>()
			.xok()
		})
	}
}
