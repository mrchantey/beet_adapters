//! [`MicrosoftAccount`], the sign in every Microsoft product shares.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Microsoft account, personal or of an organization, signed in through an
/// app its user registered.
///
/// ```bsx
/// <MicrosoftAccount bx:ref="office" name="office"
/// 	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
/// 	secret="OFFICE_MICROSOFT"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MicrosoftAccount>)]
pub struct MicrosoftAccount {
	pub name: SmolStr,
	/// The app's *Application (client) ID*.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's own, for one registered under
	/// the platform `Web`. Absent for one registered under `Mobile and desktop
	/// applications`, which must send none.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// Who may sign in: an organization's id or domain, `organizations`,
	/// `consumers` for personal accounts, or by default `common`, which is
	/// both.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
	/// Permissions of Graph to ask for beside those the verbs mounted need, ie
	/// `ChannelMessage.Read.All`, which an administrator consents to.
	#[reflect(default)]
	pub scopes: Vec<SmolStr>,
}

impl MicrosoftAccount {
	/// What every address of Microsoft Graph is under.
	pub(crate) const GRAPH: &'static str = "https://graph.microsoft.com/v1.0/";
	/// Names the account by its address, and reads no more of it than a
	/// profile holds.
	const IDENTITY: &'static str = "User.Read";
	/// Has a refresh token given, which no token names as granted.
	const OFFLINE: &'static str = "offline_access";
	/// A session unused for ninety days ends
	/// ([Refresh tokens](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens)).
	const IDLE: Duration = Duration::from_secs(90 * 24 * 60 * 60);
	/// How long the refresh token redeemed is taken to be still good.
	/// Microsoft ends none for being redeemed, and says to use the newest.
	const GRACE: Duration = Duration::from_secs(60 * 60);

	/// Every tenant's own page, and the shared ones, by
	/// [Endpoints](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols#endpoints).
	fn endpoint(&self, name: &str) -> Result<Url> {
		Url::parse("https://login.microsoftonline.com/")?
			.push(self.tenant())
			.push("oauth2")
			.push("v2.0")
			.push(name)
			.xok()
	}

	fn tenant(&self) -> SmolStr {
		self.tenant.clone().unwrap_or_else(|| "common".into())
	}

	/// What the verb `used_by` needs, any one of these sets of Graph's
	/// delegated permissions, the narrowest first.
	///
	/// The token endpoint writes one as `Mail.Read` or as
	/// `https://graph.microsoft.com/Mail.Read`, so each is known by both.
	#[cfg(any(
		feature = "excel",
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub(crate) fn need(used_by: &'static str, any_of: &[&[&str]]) -> ScopeNeed {
		let whole = |scope: &&str| -> SmolStr {
			format!("https://graph.microsoft.com/{scope}").into()
		};
		ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.chain(any_of.iter().map(|set| set.iter().map(whole).collect()))
				.collect(),
		}
	}
}

impl VendorAccountProvider for MicrosoftAccount {
	fn vendor(&self) -> &'static str { "microsoft" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By the authorization code flow with PKCE
	/// ([Authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow))
	/// or a code typed on another device
	/// ([Device authorization grant](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-device-code)).
	/// The redirect is `http://localhost`, whose port is not compared
	/// ([Redirect URI](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url#localhost-exceptions)).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: match &self.client_secret {
					Some(name) => ClientAuth::Body(StoredSecret::new(
						secrets.clone(),
						SecretRef::new(name.as_str()),
					)),
					None => ClientAuth::Public,
				},
				authorize: Some(self.endpoint("authorize")?),
				token: self.endpoint("token")?,
				// there is no such endpoint, see `grants_page`
				revoke: None,
				device: Some(self.endpoint("devicecode")?),
				refresh: RefreshRule::Rolls { grace: Self::GRACE },
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: None,
					path: default(),
				},
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			methods: vec![
				SignInMethod::Loopback,
				SignInMethod::DeviceGrant,
				SignInMethod::PastedRedirect,
			],
			scopes: [Self::IDENTITY, Self::OFFLINE]
				.into_iter()
				.chain(self.scopes.iter().map(SmolStr::as_str))
				.collect(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			"microsoft",
			Url::parse(Self::GRAPH)?,
			auth,
			MicrosoftReader,
		)
		.xok()
	}

	/// Where a member of an organization ends a consent. A personal account has
	/// another page.
	fn grants_page(&self) -> Option<Url> {
		match self.tenant().as_str() {
			"consumers" => None,
			_ => Url::parse("https://myapps.microsoft.com").ok(),
		}
	}

	/// By [Get user](https://learn.microsoft.com/en-us/graph/api/user-get).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct GraphUser {
			id: SmolStr,
			mail: Option<SmolStr>,
			user_principal_name: Option<SmolStr>,
		}
		Box::pin(async move {
			let request = Request::get("me")
				.with_param("$select", "id,mail,userPrincipalName");
			let user = api
				.send("get user", request, Resend::Safe)
				.await?
				.json::<GraphUser>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.mail.or(user.user_principal_name),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(tenant: Option<&str>) -> MicrosoftAccount {
		MicrosoftAccount {
			name: "office".into(),
			client_id: "00001111-aaaa-2222-bbbb-3333cccc4444".into(),
			client_secret: None,
			tenant: tenant.map(SmolStr::new),
			secret: "OFFICE_MICROSOFT".into(),
			scopes: Vec::new(),
		}
	}

	/// As the pages cited by `sign_in` have them.
	#[beet::test]
	fn signs_in_a_person() {
		let store = SecretStore::new(MemorySecretStore::default());
		let client = |account: MicrosoftAccount| {
			let VendorSignIn::Person { client, .. } =
				account.sign_in(&store).unwrap()
			else {
				panic!("a person signs in");
			};
			client
		};
		let common = client(account(None));
		common.token.to_string().as_str().xpect_eq(
			"https://login.microsoftonline.com/common/oauth2/v2.0/token",
		);
		common
			.redirect
			.uri(8742)
			.as_str()
			.xpect_eq("http://localhost:8742");
		matches!(common.client_auth, ClientAuth::Public).xpect_true();
		client(account(Some("contoso.example")))
			.device
			.unwrap()
			.to_string()
			.as_str()
			.xpect_eq(
				"https://login.microsoftonline.com/contoso.example/oauth2/v2.0/devicecode",
			);
		account(Some("consumers")).grants_page().xpect_none();
	}

	/// A scope is met under either of its names, and asked for by the short
	/// one.
	#[cfg(any(
		feature = "excel",
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	#[beet::test]
	fn a_scope_has_two_names() {
		let need = MicrosoftAccount::need("mail/list", &[&["Mail.Read"], &[
			"Mail.ReadWrite",
		]]);
		for (granted, is_met) in [
			("Mail.Read User.Read", true),
			("https://graph.microsoft.com/Mail.ReadWrite", true),
			("Mail.ReadBasic", false),
		] {
			need.is_met(&ScopeSet::parse(granted)).xpect_eq(is_met);
		}
		need.any_of[0].to_string().as_str().xpect_eq("Mail.Read");
	}

	/// As the page's own example has it, a personal account having no `mail`
	/// at times.
	#[beet::test]
	async fn is_named_by_its_address() {
		let account = account(None);
		let api =
			account
				.api(Arc::new(NoAuth))
				.unwrap()
				.with_transport(Arc::new(|request| {
					Box::pin(async move {
						request
							.url()
							.path_string()
							.as_str()
							.xpect_eq("/v1.0/me");
						Response::with_json(&serde_json::json!({
							"id": "87d349ed", "mail": null,
							"userPrincipalName": "ann@example.com",
						}))
					})
				}));
		account
			.identity(api)
			.await
			.unwrap()
			.xpect_eq(VendorAccountIdentity {
				id: Some("87d349ed".into()),
				name: Some("ann@example.com".into()),
			});
	}
}
