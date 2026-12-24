//! [`XeroAccount`], a person's consent to the organizations they choose.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A sign-in to Xero through an app its user registered, reaching each
/// organization they connect it to.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<XeroAccount>)]
pub struct XeroAccount {
	/// What a command calls it, ie `books`.
	pub name: SmolStr,
	/// The app's client id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the app's own, for one registered as a
	/// web app. Absent for one registered as a mobile or desktop app, which has
	/// none.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// The name of the secret holding the app's webhook signing key.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
	/// The port of the redirect uri registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl XeroAccount {
	/// The port of `http://localhost:8742/callback`, the redirect uri to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.xero.com";
}

/// A connection as `GET /Connections` lists it, by
/// [its schema](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero-identity.yaml).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
	tenant_id: SmolStr,
	#[serde(default)]
	tenant_name: Option<SmolStr>,
	tenant_type: SmolStr,
}

impl Connection {
	/// Every organization connected, a practice left out.
	async fn list(api: ApiClient) -> Result<Vec<Tenant>> {
		api.send(
			"list connections",
			Request::get("Connections"),
			Resend::Safe,
		)
		.await?
		.json::<Vec<Self>>()?
		.into_iter()
		.filter(|connection| connection.tenant_type == "ORGANISATION")
		.map(|connection| Tenant {
			name: connection
				.tenant_name
				.unwrap_or_else(|| connection.tenant_id.clone()),
			id: connection.tenant_id,
		})
		.collect::<Vec<_>>()
		.xok()
	}
}

impl VendorAccountProvider for XeroAccount {
	fn vendor(&self) -> &'static str { "xero" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: match &self.client_secret {
					Some(name) => ClientAuth::Basic(StoredSecret::new(
						secrets.clone(),
						SecretRef::new(name.clone()),
					)),
					None => ClientAuth::Public,
				},
				authorize: Some(Url::parse(
					"https://login.xero.com/identity/connect/authorize",
				)?),
				token: Url::parse("https://identity.xero.com/connect/token")?,
				revoke: Some(Url::parse(
					"https://identity.xero.com/connect/revocation",
				)?),
				device: None,
				// a lost reply may be asked for again with the old token
				refresh: RefreshRule::Rolls {
					grace: Duration::from_secs(30 * 60),
				},
				idle: Some(60 * DAY),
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
				// a public client ends its grant by header alone
				// (https://developer.xero.com/documentation/guides/oauth2/pkce-flow#revoking-tokens)
				dialect: OAuthDialect {
					revokes_by_basic: true,
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// without it there is no refresh token
			scopes: ScopeSet::parse("offline_access"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("xero", Url::parse(Self::BASE)?, auth, XeroReader).xok()
	}

	/// The first organization's, a grant naming no person.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			match Connection::list(api).await?.into_iter().next() {
				Some(first) => VendorAccountIdentity {
					id: Some(first.id),
					name: Some(first.name),
				},
				None => default(),
			}
			.xok()
		})
	}

	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(Connection::list(api))
	}
}
