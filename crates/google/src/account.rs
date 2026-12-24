//! [`GoogleAccount`], the sign in every Google product shares.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Google account, signed in through an OAuth client its user registered.
///
/// ```bsx
/// <GoogleAccount bx:ref="office" name="office"
/// 	client_id="1234.apps.googleusercontent.com"
/// 	client_secret="OFFICE_GOOGLE_CLIENT" secret="OFFICE_GOOGLE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<GoogleAccount>)]
pub struct GoogleAccount {
	pub name: SmolStr,
	/// The id of a client of the type `Desktop app`.
	pub client_id: SmolStr,
	/// The name of the secret holding the client's own secret, where it has
	/// one.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// The name of the secret the session is kept in.
	pub secret: SmolStr,
}

impl GoogleAccount {
	/// Names the account by its address, and reads nothing of it.
	const IDENTITY: &'static str =
		"https://www.googleapis.com/auth/userinfo.email";
	/// A session unused for six months ends, counted short.
	const IDLE: Duration = Duration::from_secs(180 * 24 * 60 * 60);

	/// A client of the Google api at `base`, authorized as the account.
	///
	/// Google counts its quotas by the minute and names no time to ask again,
	/// so a refusal is outlasted by
	/// [the backoff it asks for](https://developers.google.com/workspace/gmail/api/guides/handle-errors),
	/// about a minute in all.
	///
	/// # Errors
	/// Errors for a product with no account.
	pub(crate) fn client(
		mount: &ProductMount,
		base: &str,
	) -> Result<ApiClient> {
		Self::client_read_by(mount, base, GoogleReader)
	}

	/// As [`client`](Self::client), its replies read by a product's own
	/// `reader`.
	///
	/// # Errors
	/// Errors for a product with no account.
	pub(crate) fn client_read_by(
		mount: &ProductMount,
		base: &str,
		reader: impl ReplyReader,
	) -> Result<ApiClient> {
		mount
			.api(Url::parse(base)?, Audience::Account, reader)?
			.with_backoff(Backoff::new(
				7,
				Duration::from_secs(1),
				Duration::from_secs(32),
			))
			.xok()
	}
}

impl VendorAccountProvider for GoogleAccount {
	fn vendor(&self) -> &'static str { "google" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	/// By the installed app's flow
	/// ([Desktop apps](https://developers.google.com/identity/protocols/oauth2/native-app)).
	/// There is no device grant, which few of Google's scopes allow.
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
				authorize: Some(Url::parse(
					"https://accounts.google.com/o/oauth2/v2/auth",
				)?),
				token: Url::parse("https://oauth2.googleapis.com/token")?,
				revoke: Some(Url::parse(
					"https://oauth2.googleapis.com/revoke",
				)?),
				device: None,
				refresh: RefreshRule::Reusable,
				idle: Some(Self::IDLE),
				pkce: PkceUse::S256,
				redirect: default(),
				authorize_params: vec![(
					"access_type".into(),
					"offline".into(),
				)],
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			scopes: ScopeSet::from_iter([Self::IDENTITY]),
		}
		.xok()
	}
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			"google",
			Url::parse("https://www.googleapis.com/")?,
			auth,
			GoogleReader,
		)
		.xok()
	}
	/// `userinfo.get` of the
	/// [OAuth2 api](https://www.googleapis.com/discovery/v1/apis/oauth2/v2/rest).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		#[derive(Deserialize)]
		struct UserInfo {
			id: SmolStr,
			email: Option<SmolStr>,
		}
		Box::pin(async move {
			let user = api
				.send(
					"get user info",
					Request::get("oauth2/v2/userinfo"),
					Resend::Safe,
				)
				.await?
				.json::<UserInfo>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: user.email,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(client_secret: Option<&str>) -> GoogleAccount {
		GoogleAccount {
			name: "office".into(),
			client_id: "1234.apps.googleusercontent.com".into(),
			client_secret: client_secret.map(SmolStr::new),
			secret: "OFFICE_GOOGLE".into(),
		}
	}

	#[beet::test]
	fn signs_in_a_person() {
		let store = SecretStore::new(MemorySecretStore::default());
		let auth = |client_secret| {
			let VendorSignIn::Person { client, scopes, .. } =
				account(client_secret).sign_in(&store).unwrap()
			else {
				panic!("a person signs in");
			};
			scopes.xpect_eq(ScopeSet::parse(GoogleAccount::IDENTITY));
			client.client_auth
		};
		matches!(auth(None), ClientAuth::Public).xpect_true();
		matches!(auth(Some("OFFICE_GOOGLE_CLIENT")), ClientAuth::Body(_))
			.xpect_true();
	}

	/// As the schema `Userinfo` of the discovery document has it.
	#[beet::test]
	async fn is_named_by_its_address() {
		let account = account(None);
		let api =
			account
				.api(Arc::new(NoAuth))
				.unwrap()
				.with_transport(Arc::new(|request| {
					Box::pin(async move {
						request.url().to_string().as_str().xpect_eq(
							"https://www.googleapis.com/oauth2/v2/userinfo",
						);
						Response::with_json(&serde_json::json!({
							"id": "1100", "email": "ann@example.com",
							"verified_email": true,
						}))
					})
				}));
		account
			.identity(api)
			.await
			.unwrap()
			.xpect_eq(VendorAccountIdentity {
				id: Some("1100".into()),
				name: Some("ann@example.com".into()),
			});
	}
}
