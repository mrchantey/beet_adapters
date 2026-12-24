//! [`QuickBooksAccount`], a person's consent to one company.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A person's consent to one QuickBooks Online company, through
/// [an app its user registers](https://developer.intuit.com/app/developer/qbo/docs/develop/authentication-and-authorization/oauth-2.0),
/// ie `<QuickBooksAccount name="books" client_id=".." client_secret="QUICKBOOKS_APP" secret="BOOKS_QUICKBOOKS"/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<QuickBooksAccount>)]
pub struct QuickBooksAccount {
	/// What a command calls it, ie `books`.
	pub name: SmolStr,
	/// The app's client id, no secret. A sandbox has one of its own.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's client secret.
	pub client_secret: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the app's webhook Verifier Token.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
	/// The https address registered as the app's redirect, ie
	/// `https://books.example.org/callback`, which every company but a sandbox
	/// needs. The address the browser lands on is then pasted back.
	#[reflect(default)]
	pub redirect: Option<SmolStr>,
	/// Whether the company is one of Intuit's sandboxes.
	#[reflect(default)]
	pub sandbox: bool,
}

/// Who signed in, by OpenID Connect.
#[derive(Deserialize)]
struct UserInfo {
	sub: SmolStr,
}

impl QuickBooksAccount {
	/// The one port of the loopback redirect, which a sandbox takes at
	/// `http://localhost:8742/callback`.
	pub const REDIRECT_PORT: u16 = 8742;
	/// The callback's name for the company the person chose.
	pub(crate) const REALM: &'static str = "realmId";
	/// The scope of the whole accounting API, which has no narrower one.
	pub(crate) const SCOPE: &'static str = "com.intuit.quickbooks.accounting";

	/// The accounting API, before the company its paths name.
	pub(crate) fn base(&self) -> Result<Url> {
		Url::parse(match self.sandbox {
			true => "https://sandbox-quickbooks.api.intuit.com/v3",
			false => "https://quickbooks.api.intuit.com/v3",
		})
	}

	/// The registered redirect, and how a code comes back from it.
	fn redirect(&self) -> Result<(RedirectShape, Vec<SignInMethod>)> {
		let Some(redirect) = &self.redirect else {
			return (
				RedirectShape {
					host: LoopbackHost::Localhost,
					port: Some(Self::REDIRECT_PORT),
					path: "/callback".into(),
				},
				vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			)
				.xok();
		};
		// compared by Intuit as text, so taken apart and never normalized
		let Some(address) = redirect.strip_prefix("https://") else {
			bevybail!(
				"the redirect `{redirect}` of `{}` is no https address",
				self.name
			);
		};
		let (authority, path) = match address.find('/') {
			Some(index) => address.split_at(index),
			None => (address, ""),
		};
		let (host, port) = match authority.split_once(':') {
			Some((host, port)) => (host, Some(port.parse::<u16>()?)),
			None => (authority, None),
		};
		(
			RedirectShape {
				host: LoopbackHost::Hosted(host.into()),
				port,
				path: path.into(),
			},
			vec![SignInMethod::PastedRedirect],
		)
			.xok()
	}
}

impl VendorAccountProvider for QuickBooksAccount {
	fn vendor(&self) -> &'static str { "quickbooks" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let (redirect, methods) = self.redirect()?;
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Basic(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.client_secret.clone()),
				)),
				authorize: Some(Url::parse(
					"https://appcenter.intuit.com/connect/oauth2",
				)?),
				token: Url::parse(
					"https://oauth.platform.intuit.com/oauth2/v1/tokens/bearer",
				)?,
				revoke: Some(Url::parse(
					"https://developer.api.intuit.com/v2/oauth2/tokens/revoke",
				)?),
				device: None,
				// a new one each day, whereupon the old one is refused and
				// "multiple attempts may invalidate" the grant
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(100 * DAY),
				// none is documented
				pkce: PkceUse::Unused,
				redirect,
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: vec![Self::REALM.into()],
				dialect: default(),
			},
			methods,
			// by which `identity` proves the credential, `openid` being asked
			// for with one of the scopes of what it tells
			// (https://developer.intuit.com/app/developer/qbo/docs/learn/scopes)
			scopes: ScopeSet::parse("openid profile"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("quickbooks", self.base()?, auth, QuickBooksReader)
			.with_header("accept", "application/json")
			.xok()
	}

	/// The person's own, by their id at Intuit.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let base = match self.sandbox {
			true => {
				"https://sandbox-accounts.platform.intuit.com/v1/openid_connect"
			}
			false => "https://accounts.platform.intuit.com/v1/openid_connect",
		};
		let api = api.with_shaper(Arc::new(move |mut shaped| {
			Box::pin(async move {
				shaped.base = Url::parse(base)?;
				shaped.xok()
			})
		}));
		Box::pin(async move {
			let user = api
				.send("get user", Request::get("userinfo"), Resend::Safe)
				.await?
				.json::<UserInfo>()?;
			VendorAccountIdentity {
				id: Some(user.sub),
				name: None,
			}
			.xok()
		})
	}

	fn has_tenants(&self) -> bool { true }

	/// The one company a grant is of, which only its callback names.
	fn tenants(
		&self,
		api: ApiClient,
		facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		let name = self.name.clone();
		Box::pin(async move {
			let id = facts.get(Self::REALM).cloned().ok_or_else(|| {
				bevyhow!(
					"the sign in of `{name}` named no company, so sign in again"
				)
			})?;
			let request =
				Request::get(format!("company/{id}/companyinfo/{id}"))
					.with_param("minorversion", QuickBooks::MINOR_VERSION);
			let company = api
				.send("get company", request, Resend::Safe)
				.await?
				.json::<WireCompanyReply>()?
				.company;
			vec![Tenant {
				id,
				name: company.company_name,
			}]
			.xok()
		})
	}
}
