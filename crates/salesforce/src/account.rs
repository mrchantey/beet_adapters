//! [`SalesforceAccount`], a person's sign-in to one Salesforce org.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of one Salesforce org, signed in through an external client app
/// registered there, who sees and changes what they may in Salesforce itself.
///
/// ```bsx
/// <SalesforceAccount bx:ref="salesforce" name="office" domain="your-domain.my.salesforce.com" client_id="YOUR_CONSUMER_KEY" secret="OFFICE_SALESFORCE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SalesforceAccount>)]
pub struct SalesforceAccount {
	/// What a command calls it, ie `office`.
	pub name: SmolStr,
	/// The org's host, its My Domain, ie `your-domain.my.salesforce.com`.
	pub domain: SmolStr,
	/// The app's consumer key, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the session.
	pub secret: SmolStr,
	/// The name of the secret holding the app's consumer secret, absent for an
	/// app that requires none.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// The port of the callback url registered,
	/// [`REDIRECT_PORT`](Self::REDIRECT_PORT) by default.
	#[reflect(default)]
	pub redirect_port: Option<u16>,
}

impl SalesforceAccount {
	/// The port of `http://localhost:8742/callback`, the callback url to
	/// register.
	pub const REDIRECT_PORT: u16 = RedirectShape::PASTED_PORT;

	/// `path` at the org.
	///
	/// # Errors
	/// Errors where the domain is anything but a host, which the token would be
	/// sent to.
	pub(crate) fn url(&self, path: &str) -> Result<Url> {
		let is_host = self.domain.contains('.')
			&& self.domain.split('.').all(|label| {
				!label.is_empty()
					&& label.bytes().all(|byte| {
						byte.is_ascii_alphanumeric() || byte == b'-'
					})
			});
		match is_host {
			true => Url::parse(format!("https://{}/{path}", self.domain)),
			false => bevybail!(
				"`{}` is no host of an org, ie `your-domain.my.salesforce.com`",
				self.domain
			),
		}
	}

	/// What every address of the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		self.url(&format!("services/data/{}/", SalesforceClient::VERSION))
	}
}

impl VendorAccountProvider for SalesforceAccount {
	fn vendor(&self) -> &'static str { Salesforce::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By its web server flow, whose addresses are those of
	/// [Salesforce's own client](https://github.com/forcedotcom/SalesforceMobileSDK-Android/blob/dev/libs/SalesforceSDK/src/com/salesforce/androidsdk/auth/OAuth2.java).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: match &self.client_secret {
					Some(name) => ClientAuth::Body(StoredSecret::new(
						secrets.clone(),
						SecretRef::new(name.clone()),
					)),
					None => ClientAuth::Public,
				},
				authorize: Some(self.url("services/oauth2/authorize")?),
				token: self.url("services/oauth2/token")?,
				revoke: Some(self.url("services/oauth2/revoke")?),
				device: None,
				// "refresh token rotation and a 30-day limit"
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(Duration::from_secs(30 * 24 * 60 * 60)),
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
				dialect: default(),
			},
			methods: vec![SignInMethod::Loopback, SignInMethod::PastedRedirect],
			// without it there is no refresh token
			scopes: ScopeSet::parse("refresh_token"),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Salesforce::ID, self.base()?, auth, SalesforceReader)
			.xok()
	}

	/// The user's and not the org's, since each sees contacts of their own.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		SalesforceClient::identity(api)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The token goes to no address but a host.
	#[beet::test]
	fn addresses_an_org() {
		let base = |domain: &str| {
			SalesforceAccount {
				name: "office".into(),
				domain: domain.into(),
				client_id: "KEY".into(),
				secret: "SECRET".into(),
				client_secret: None,
				redirect_port: None,
			}
			.base()
		};
		for domain in [
			"example.my.salesforce.com",
			"example--dev.sandbox.my.salesforce.com",
		] {
			base(domain)
				.unwrap()
				.to_string()
				.xpect_eq(format!("https://{domain}/services/data/v67.0/"));
		}
		for domain in [
			"",
			"example",
			"https://example.my.salesforce.com",
			"example.com/@example.my.salesforce.com",
			"example.com:80",
		] {
			base(domain).xpect_err();
		}
	}
}
