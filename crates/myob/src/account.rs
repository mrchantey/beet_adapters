//! [`MyobAccount`], an administrator's consent to one company file.
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A sign-in to MYOB through an app its user registered, reaching the one
/// company file chosen as it was granted.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MyobAccount>)]
pub struct MyobAccount {
	/// What a command calls it, ie `books`.
	pub name: SmolStr,
	/// The app's API key, sent with every call and no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the app's API secret.
	pub client_secret: SmolStr,
	/// The name of the secret holding a login of the company file itself,
	/// `user:password`, for a file that has users of its own.
	#[reflect(default)]
	pub file_login: Option<SmolStr>,
	/// The port of the redirect uri registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl MyobAccount {
	/// The port of `http://localhost:8742/callback`, the redirect uri to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;
	/// What every company file is under.
	const BASE: &'static str = "https://api.myob.com/accountright";
	/// What the redirect names the company file by.
	pub(crate) const BUSINESS: &'static str = "businessId";

	/// A client authorized by `auth`, with the headers of every call by
	/// [headers](https://developer.myob.com/apis/business/api-overview/headers/).
	pub(crate) fn client(
		&self,
		auth: Arc<dyn RequestAuth>,
	) -> Result<ApiClient> {
		ApiClient::new(Myob::ID, Url::parse(Self::BASE)?, auth, MyobReader)
			.with_header("x-myobapi-key", &self.client_id)
			.with_header("x-myobapi-version", "v2")
			.xok()
	}

	/// The address of the company file `business` names, which is its id, or
	/// the address itself.
	///
	/// # Errors
	/// Errors for an address that is not MYOB's, since it is handed the
	/// credential.
	fn company_file(business: &str) -> Result<Tenant> {
		let id = business.trim_end_matches('/');
		let address = match id.contains("://") {
			false if !id.is_empty() && !id.contains(['/', '?', '#']) => {
				format!("{}/{id}", Self::BASE)
			}
			true if id
				.strip_prefix("https://")
				.and_then(|rest| rest.split('/').next())
				.is_some_and(|host| {
					host.ends_with(".myob.com") && !host.contains(['@', ':'])
				}) =>
			{
				id.to_string()
			}
			_ => bevybail!("the sign in names no company file at MYOB"),
		};
		Tenant {
			name: id.rsplit('/').next().unwrap_or(id).into(),
			id: address.into(),
		}
		.xok()
	}
}

impl VendorAccountProvider for MyobAccount {
	fn vendor(&self) -> &'static str { "myob" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [authentication](https://developer.myob.com/apis/business/api-overview/authentication/).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		// one address for the code and for every refresh
		let token = Url::parse("https://secure.myob.com/oauth2/v1/authorize")?;
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://secure.myob.com/oauth2/account/authorize",
				)?),
				token,
				revoke: None,
				device: None,
				// whether the old one stays good is not said, so it is taken to
				// be spent
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: None,
				pkce: PkceUse::Unused,
				redirect: RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(
						self.redirect_port.unwrap_or(Self::REDIRECT_PORT),
					),
					path: "/callback".into(),
				},
				// or a grant already given is not asked about again, and leaves
				// out a scope added since
				authorize_params: vec![("prompt".into(), "consent".into())],
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: vec![Self::BUSINESS.into()],
				// (https://developer.myob.com/apis/business/api-overview/authentication/)
				dialect: OAuthDialect {
					code_scopes: true,
					..default()
				},
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// what `accounts/check` asks
			scopes: ScopeSet::parse("sme-company-file"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		self.client(auth)
	}

	/// The build of the API, which nothing refused may read, MYOB naming nobody
	/// by a call.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			#[derive(Deserialize)]
			#[serde(rename_all = "PascalCase")]
			struct Info {
				#[serde(rename = "Build")]
				_build: String,
			}
			api.send("get api info", Request::get("Info"), Resend::Safe)
				.await?
				.json::<Info>()?;
			VendorAccountIdentity::default().xok()
		})
	}

	fn has_tenants(&self) -> bool { true }
	/// The one company file the grant is for, which its redirect names.
	fn tenants(
		&self,
		_api: ApiClient,
		facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			let business = facts.get(Self::BUSINESS).ok_or_else(|| {
				bevyhow!(
					"the sign in named no company file, so sign in again and \
					 choose one"
				)
			})?;
			vec![Self::company_file(business)?].xok()
		})
	}
}

/// The account's own token, and beside it a login of the company file.
pub(crate) struct FileLogin {
	pub account: Arc<dyn RequestAuth>,
	/// `user:password`.
	pub login: StoredSecret,
}

impl RequestAuth for FileLogin {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let (account, login) = (self.account.clone(), self.login.clone());
		Box::pin(async move {
			let held = login.get().await?.ok_or_else(|| {
				bevyhow!(
					"{} holds no login of the company file",
					login.describe()
				)
			})?;
			account
				.authorize(request)
				.await?
				.with_header_raw(
					"x-myobapi-cftoken",
					&BASE64_STANDARD.encode(held.expose()),
				)
				.xok()
		})
	}

	fn recover(&self, failure: &AuthFailure) -> SendBoxedFuture<Result<bool>> {
		self.account.recover(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const FILE: &str = "770ed441-0abb-4832-bd2b-2032d035656e";

	#[beet::test]
	fn reads_a_company_file_by_id_or_address() {
		let address = format!("{}/{FILE}", MyobAccount::BASE);
		for business in [FILE, &address, &format!("{address}/")] {
			MyobAccount::company_file(business)
				.unwrap()
				.xpect_eq(Tenant {
					id: address.as_str().into(),
					name: FILE.into(),
				});
		}
	}

	/// Whatever a redirect says, the credential is only ever sent to MYOB.
	#[beet::test]
	fn refuses_an_address_elsewhere() {
		for business in [
			"",
			"a/../b",
			"https://example.com/accountright/1",
			"https://example.com/.myob.com",
			"https://myob.com@example.com/1",
			"https://api.myob.com.example.com/1",
			"http://api.myob.com/accountright/1",
		] {
			MyobAccount::company_file(business).unwrap_err();
		}
	}
}
