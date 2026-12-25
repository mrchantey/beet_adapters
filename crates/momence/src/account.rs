//! [`MomenceAccount`], a member of staff at one studio.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A member of staff at one studio on Momence, asking through the studio's own
/// [API client](https://api.docs.momence.com/docs/get-started), which does
/// whatever [they may](https://api.docs.momence.com/docs/authorization).
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MomenceAccount>)]
pub struct MomenceAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The client's id, which is no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the client's own secret.
	pub secret: SmolStr,
	/// The name of the secret holding the username and password the member of
	/// staff signs in with, joined by `:`.
	pub login: SmolStr,
	/// The name of the secret Momence sends back with each webhook.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl MomenceAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.momence.com/api/v2";
}

impl VendorAccountProvider for MomenceAccount {
	fn vendor(&self) -> &'static str { Momence::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		let stored = |name: &SmolStr| {
			StoredSecret::new(secrets.clone(), SecretRef::new(name.clone()))
		};
		VendorSignIn::Traded(Arc::new(StaffLogin {
			client_id: self.client_id.clone(),
			secret: stored(&self.secret),
			login: stored(&self.login),
		}))
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Momence::ID,
			Url::parse(Self::BASE)?,
			auth,
			MomenceReader,
		)
		.with_header("accept", "application/json")
		.xok()
	}

	/// The member of staff, no page of the Host API naming the studio.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		/// By [Get logged user data](https://api.docs.momence.com/reference/apiv2authcontroller_profile).
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct WireProfile {
			user_id: i64,
			#[serde(default)]
			first_name: SmolStr,
			#[serde(default)]
			last_name: SmolStr,
		}
		Box::pin(async move {
			let profile = api
				.send("get profile", Request::get("auth/profile"), Resend::Safe)
				.await?
				.json::<WireProfile>()?;
			let name = format!("{} {}", profile.first_name, profile.last_name);
			VendorAccountIdentity {
				id: Some(profile.user_id.to_string().into()),
				name: Some(name.trim().into())
					.filter(|name: &SmolStr| !name.is_empty()),
			}
			.xok()
		})
	}
}

/// A login, traded through the studio's client for a token by the
/// [password flow](https://api.docs.momence.com/docs/getting-started), which
/// Momence has for a studio's own staff. It is traded again once the token
/// lapses, so what would refresh it is never kept.
struct StaffLogin {
	client_id: SmolStr,
	secret: StoredSecret,
	login: StoredSecret,
}

/// By [OAuth2 token](https://api.docs.momence.com/reference/apiv2authcontroller_token),
/// which answers each value under two names.
#[derive(Deserialize)]
struct WireToken {
	access_token: SmolStr,
	#[serde(
		rename = "accessTokenExpiresAt",
		default,
		with = "timestamp_iso8601::option"
	)]
	expires: Option<Timestamp>,
}

impl StaffLogin {
	async fn held(secret: &StoredSecret) -> Result<SecretValue> {
		secret
			.get()
			.await?
			.ok_or_else(|| bevyhow!("{} holds no secret", secret.describe()))
	}
}

impl TokenTrade for StaffLogin {
	fn trade(&self, api: ApiClient) -> Reply<TradedToken> {
		/// How long one is good for where it does not say, Momence having it
		/// "a few hours".
		const LASTS: Duration = Duration::from_secs(60 * 60);
		let (secret, login) = (self.secret.clone(), self.login.clone());
		let client_id = self.client_id.clone();
		Box::pin(async move {
			// 1. who is asking, and through whose client
			let held = Self::held(&login).await?;
			let Some((username, password)) = held
				.expose()
				.trim()
				.split_once(':')
				.filter(|(_, password)| !password.is_empty())
			else {
				bevybail!(
					"{} is to hold a username and a password joined by `:`",
					login.describe()
				);
			};
			let form = Request::get("")
				.with_param("grant_type", "password")
				.with_param("username", username)
				.with_param("password", password)
				.query_string();
			let request = Request::post("auth/token")
				.with_body(form)
				.with_content_type(MediaType::FormUrlEncoded);
			let request = KeyPlacement::BasicPassword {
				username: client_id,
			}
			.place(request, Self::held(&secret).await?.expose())?;
			// 2. their token, a refusal quoting nothing of what was sent
			let answer = api
				.send("sign in as staff", request, Resend::Safe)
				.await
				.map_err(|err| match err.downcast_ref::<ApiError>() {
					Some(refused) => {
						let mut refused = refused.clone();
						refused.failure.message =
							refused.failure.message.replace(password, "***");
						refused.into()
					}
					None => err,
				})?;
			let token = answer.json::<WireToken>()?;
			TradedToken {
				token: SecretValue::new(token.access_token),
				lapses: token
					.expires
					.unwrap_or_else(|| Timestamp::now() + LASTS),
			}
			.xok()
		})
	}

	fn place(&self, request: Request, token: SecretValue) -> Reply<Request> {
		Box::pin(async move { request.with_auth_bearer(token.expose()).xok() })
	}
}
