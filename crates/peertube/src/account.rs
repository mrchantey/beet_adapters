//! [`PeerTubeAccount`], one account of a platform, by its username and
//! password.
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// An account of a PeerTube platform, ie MakerTube, signed in with its
/// username and password, which does whatever its owner may.
///
/// ```bsx
/// <PeerTubeAccount bx:ref="garden" name="garden" platform="https://videos.example.org" secret="GARDEN_PEERTUBE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<PeerTubeAccount>)]
pub struct PeerTubeAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The platform's address, ie `https://videos.example.org`.
	pub platform: SmolStr,
	/// The name of the secret holding the username and password, joined by
	/// `:`.
	pub secret: SmolStr,
}

impl PeerTubeAccount {
	/// What every address of the platform's API is under.
	///
	/// # Errors
	/// Errors for a platform the password would cross a network to in the
	/// clear.
	pub(crate) fn base(&self) -> Result<Url> {
		let platform = Url::parse(self.platform.trim_end_matches('/'))?;
		let is_here = matches!(
			platform.host(),
			Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
		);
		let is_private = platform.scheme().is_secure()
			|| (is_here && *platform.scheme() == Scheme::Http);
		let has_user =
			platform.authority().is_some_and(|text| text.contains('@'));
		if platform.host().is_none()
			|| has_user
			|| !is_private
			|| !platform.path().is_empty()
			|| !platform.params().is_empty()
			|| platform.fragment().is_some()
		{
			bevybail!(
				"`{}` is no platform's address, ie \
				 `https://videos.example.org`, which a password is sent to \
				 over https alone",
				self.platform
			);
		}
		platform.push("api").push("v1").xok()
	}
}

/// The account, by
/// [`GET /users/me`](https://docs.joinpeertube.org/api-rest-reference/api/my-user.html#operation-api-v1-users-me-get),
/// which the reference has as a list of users and PeerTube's own types as one.
#[derive(Deserialize)]
#[serde(untagged)]
enum WireMe {
	One(WireUser),
	Listed(Vec<WireUser>),
}

#[derive(Deserialize)]
struct WireUser {
	username: SmolStr,
}

impl VendorAccountProvider for PeerTubeAccount {
	fn vendor(&self) -> &'static str { PeerTube::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		PasswordLogin {
			login: StoredSecret::new(
				secrets.clone(),
				SecretRef::new(self.secret.clone()),
			),
		}
		.xmap(Arc::new)
		.xmap(|login| VendorSignIn::Traded(login))
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(PeerTube::ID, self.base()?, auth, PeerTubeReader).xok()
	}

	/// The name others mention the account by, one name being somebody else on
	/// another platform.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let base = self.base();
		Box::pin(async move {
			let base = base?;
			let user = match api
				.send("read user", Request::get("users/me"), Resend::Safe)
				.await?
				.json::<WireMe>()?
			{
				WireMe::One(user) => user,
				WireMe::Listed(users) => {
					users.into_iter().next().ok_or_else(|| {
						bevyhow!("the platform names nobody as signed in")
					})?
				}
			};
			let host = base.authority().unwrap_or_default();
			VendorAccountIdentity {
				id: Some(format!("{}@{host}", user.username).into()),
				name: Some(user.username),
			}
			.xok()
		})
	}
}

/// How long an access token lasts where its reply does not say, by
/// [Authentication](https://docs.joinpeertube.org/api-rest-reference/api.html).
/// One that lapses sooner is refused, and traded again.
const TOKEN_LIFE_SECS: u64 = 24 * 60 * 60;

/// A username and password, traded for a token.
struct PasswordLogin {
	login: StoredSecret,
}

/// What the platform calls every program that signs in to it, by
/// [Login prerequisite](https://docs.joinpeertube.org/api-rest-reference/api/session.html#operation-api-v1-oauth-clients-local-get).
#[derive(Deserialize)]
struct WireClient {
	client_id: String,
	client_secret: String,
}

/// By [Login](https://docs.joinpeertube.org/api-rest-reference/api/session.html#operation-api-v1-users-token-post).
#[derive(Deserialize)]
struct WireToken {
	access_token: SmolStr,
	/// Seconds, which a reply may leave out.
	expires_in: Option<u64>,
}

impl TokenTrade for PasswordLogin {
	/// A token refreshed would save nothing, the password being held anyway.
	fn trade(&self, api: ApiClient) -> Reply<TradedToken> {
		let login = self.login.clone();
		Box::pin(async move {
			// 1. who is asking
			let held = login.get().await?.ok_or_else(|| {
				bevyhow!("{} holds no secret", login.describe())
			})?;
			let (username, password) = held
				.expose()
				.trim_end_matches(['\r', '\n'])
				.split_once(':')
				.filter(|(username, password)| {
					!username.is_empty() && !password.is_empty()
				})
				.ok_or_else(|| {
					bevyhow!(
						"{} is to hold a username and a password joined by `:`",
						login.describe()
					)
				})?;
			// 2. as which program, which every one is told
			let client = api
				.send(
					"read client",
					Request::get("oauth-clients/local"),
					Resend::Safe,
				)
				.await?
				.json::<WireClient>()?;
			// 3. their token, a refusal quoting nothing of what was sent
			let form = Request::get("")
				.with_param("client_id", &client.client_id)
				.with_param("client_secret", &client.client_secret)
				.with_param("grant_type", "password")
				.with_param("username", username)
				.with_param("password", password)
				.query_string();
			let request = Request::post("users/token")
				.with_header_raw(
					"content-type",
					"application/x-www-form-urlencoded",
				)
				.with_body(form);
			let token = api
				.send("sign in", request, Resend::Safe)
				.await
				.map_err(|err| Self::explain(err, password))?
				.json::<WireToken>()?;
			TradedToken {
				token: SecretValue::new(token.access_token),
				lapses: Timestamp::now()
					+ Duration::from_secs(
						token.expires_in.unwrap_or(TOKEN_LIFE_SECS),
					),
			}
			.xok()
		})
	}

	fn place(&self, request: Request, token: SecretValue) -> Reply<Request> {
		Box::pin(async move {
			request
				.with_header_raw(
					"authorization",
					&format!("Bearer {}", token.expose()),
				)
				.xok()
		})
	}
}

impl PasswordLogin {
	/// `err` without `password`, saying what to do where the account asks for
	/// more than one.
	fn explain(err: BevyError, password: &str) -> BevyError {
		let Some(refused) = err.downcast_ref::<ApiError>() else {
			return err;
		};
		let mut refused = refused.clone();
		let failure = &mut refused.failure;
		failure.message = match failure.code.as_str() {
			"missing_two_factor" => "the account signs in with two factors, \
				which takes a person each time: use one with a password alone"
				.into(),
			_ => failure.message.replace(password, "***"),
		};
		refused.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A password crosses a network only under TLS, to the platform's own root.
	#[beet::test]
	fn takes_a_secure_address() {
		let base = |platform: &str| {
			PeerTubeAccount {
				name: "garden".into(),
				platform: platform.into(),
				secret: "GARDEN_PEERTUBE".into(),
			}
			.base()
		};
		for (platform, expected) in [
			(
				"https://videos.example.org/",
				"https://videos.example.org/api/v1",
			),
			("http://localhost:9000", "http://localhost:9000/api/v1"),
		] {
			base(platform).unwrap().to_string().xpect_eq(expected);
		}
		for refused in [
			"http://videos.example.org",
			"videos.example.org",
			"",
			"https://videos.example.org/c/garden_talks",
			"https://videos.example.org?a=b",
			"https://ann:word@videos.example.org",
		] {
			base(refused).xpect_err();
		}
	}
}
