//! [`MindbodyAccount`], a member of staff at one business, by a developer's
//! key.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// A member of staff at one business on Mindbody, asking by a developer's key,
/// which does whatever they may.
///
/// Mindbody wants
/// [both](https://api.mindbodyonline.com/public/v6/swagger/doc): the key says
/// who wrote the program, and the login who is using it.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MindbodyAccount>)]
pub struct MindbodyAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the developer's API key.
	pub secret: SmolStr,
	/// The name of the secret holding the member of staff's username and
	/// password, joined by `:`.
	pub login: SmolStr,
	/// The business's site id, `-99` being the sandbox everybody shares.
	pub site: i64,
}

impl MindbodyAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str =
		"https://api.mindbodyonline.com/public/v6";
	/// What every address of its
	/// [webhooks](https://developers.mindbodyonline.com/WebhooksDocumentation)
	/// is under, which ask for the key alone.
	pub(crate) const WEBHOOKS: &'static str =
		"https://mb-api.mindbodyonline.com/push/api/v1";

	/// `api` naming the program, as Mindbody
	/// [has it](https://developers.mindbodyonline.com/WebhooksDocumentation).
	pub(crate) fn named(api: ApiClient) -> ApiClient {
		api.with_header("user-agent", "beet_adapters")
	}
}

impl VendorAccountProvider for MindbodyAccount {
	fn vendor(&self) -> &'static str { Mindbody::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		let stored = |name: &SmolStr| {
			StoredSecret::new(secrets.clone(), SecretRef::new(name.clone()))
		};
		VendorSignIn::Traded(Arc::new(StaffLogin {
			key: stored(&self.secret),
			login: stored(&self.login),
			site: self.site,
		}))
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Mindbody::ID,
			Url::parse(Self::BASE)?,
			auth,
			MindbodyReader,
		)
		.xmap(Self::named)
		.xok()
	}

	/// The business, since a login says little of whose it is.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let site = self.site;
		Box::pin(async move {
			let site = WireSite::read(&api, site).await?;
			VendorAccountIdentity {
				id: Some(site.id.to_string().into()),
				name: site.name,
			}
			.xok()
		})
	}
}

/// A key and a login, traded for the login's token.
struct StaffLogin {
	key: StoredSecret,
	login: StoredSecret,
	site: i64,
}

/// By `IssueResponse`, and good for a day.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireToken {
	access_token: SmolStr,
	#[serde(default)]
	expires: Option<SmolStr>,
}

impl StaffLogin {
	async fn held(secret: &StoredSecret) -> Result<SecretValue> {
		secret
			.get()
			.await?
			.ok_or_else(|| bevyhow!("{} holds no secret", secret.describe()))
	}

	/// `request` for the business, by the key.
	fn keyed(request: Request, key: &SecretValue, site: i64) -> Request {
		request
			.with_header_raw("api-key", key.expose().trim())
			.with_header_raw("siteid", &site.to_string())
	}
}

impl TokenTrade for StaffLogin {
	fn trade(&self, api: ApiClient) -> Reply<TradedToken> {
		/// How long one is good for where it does not say.
		const LASTS: Duration = Duration::from_secs(24 * 60 * 60);
		let (key, login) = (self.key.clone(), self.login.clone());
		let site = self.site;
		Box::pin(async move {
			// 1. who is asking
			let held = Self::held(&login).await?;
			let Some((username, password)) =
				held.expose().trim().split_once(':')
			else {
				bevybail!(
					"{} is to hold a username and a password joined by `:`",
					login.describe()
				);
			};
			let request = Request::post("usertoken/issue")
				.with_json_body(&json!({
					"Username": username,
					"Password": password,
				}))?
				.xmap(async |request| {
					Self::keyed(request, &Self::held(&key).await?, site)
						.xok::<BevyError>()
				})
				.await?;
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
					.and_then(|expires| Timestamp::parse_rfc3339(&expires))
					.unwrap_or_else(|| Timestamp::now() + LASTS),
			}
			.xok()
		})
	}

	fn place(&self, request: Request, token: SecretValue) -> Reply<Request> {
		let (key, site) = (self.key.clone(), self.site);
		Box::pin(async move {
			let key = Self::held(&key).await?;
			let is_webhooks = request
				.url()
				.to_string()
				.starts_with(MindbodyAccount::WEBHOOKS);
			match is_webhooks {
				true => request.with_header_raw("api-key", key.expose().trim()),
				false => Self::keyed(request, &key, site)
					.with_header_raw("authorization", token.expose()),
			}
			.xok()
		})
	}
}
