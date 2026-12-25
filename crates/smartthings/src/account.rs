//! [`SmartThingsAccount`], a person's homes by the app they made or by a token
//! of a day.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A person's SmartThings, signed in to through an
/// [app of their own](https://developer.smartthings.com/docs/service-integrations/app-setup),
/// or with a
/// [personal access token](https://developer.smartthings.com/docs/getting-started/authorization-and-permissions)
/// where it names no `client_id`.
///
/// ```bsx
/// <SmartThingsAccount bx:ref="samsung" name="samsung" secret="SMARTTHINGS_SESSION"
/// 	client_id="1f2e3d4c" client_secret="SMARTTHINGS_CLIENT" redirect="https://home.example.org/callback"/>
/// <SmartThingsAccount bx:ref="samsung" name="samsung" secret="SMARTTHINGS_TOKEN"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SmartThingsAccount>)]
pub struct SmartThingsAccount {
	/// What a command calls it, ie `samsung`.
	pub name: SmolStr,
	/// The name of the secret holding the session, or the token.
	pub secret: SmolStr,
	/// The app's client id, no secret.
	#[reflect(default)]
	pub client_id: Option<SmolStr>,
	/// The name of the secret holding the app's own.
	#[reflect(default)]
	pub client_secret: Option<SmolStr>,
	/// The redirect address registered for the app, an `https` one.
	#[reflect(default)]
	pub redirect: Option<SmolStr>,
}

/// An app of a person's own, all of it there.
struct SmartThingsApp {
	client_id: SmolStr,
	client_secret: SmolStr,
	redirect: RedirectShape,
}

impl SmartThingsAccount {
	/// The one host its credential is for.
	pub(crate) const HOST: &'static str = "api.smartthings.com";
	/// What says which installation a session is of
	/// (<https://developer.smartthings.com/docs/service-integrations/oauth>).
	pub(crate) const INSTALLED: &'static str = "installed_app_id";

	/// What every address of the API is under.
	pub(crate) fn base() -> Result<Url> {
		Url::parse(format!("https://{}/v1", Self::HOST))
	}

	/// Whether it signs in through an app, a token having none.
	pub(crate) fn has_app(&self) -> bool { self.client_id.is_some() }

	/// The app it signs in through, `None` for a token.
	///
	/// # Errors
	/// Errors for an app named in part.
	fn app(&self) -> Result<Option<SmartThingsApp>> {
		match (&self.client_id, &self.client_secret, &self.redirect) {
			(None, None, None) => None,
			(Some(client_id), Some(client_secret), Some(redirect)) => {
				Some(SmartThingsApp {
					client_id: client_id.clone(),
					client_secret: client_secret.clone(),
					redirect: self.redirect(redirect)?,
				})
			}
			_ => bevybail!(
				"`{}` names an app in part: it needs its `client_id`, its \
				 `client_secret` and its `redirect`, or none of them for a \
				 personal access token",
				self.name
			),
		}
		.xok()
	}

	/// `redirect` taken apart and never normalized, since it must be the one
	/// registered.
	fn redirect(&self, redirect: &str) -> Result<RedirectShape> {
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
		RedirectShape {
			host: LoopbackHost::Hosted(host.into()),
			port,
			path: path.into(),
		}
		.xok()
	}
}

/// By [Get Installed App](https://developer.smartthings.com/docs/service-integrations/installed-app-and-location).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireInstalled {
	location_id: SmolStr,
}

/// By `LocationItem` of `endpoint/locations.d.ts` in
/// [`@smartthings/core-sdk` 9.0.1](https://www.npmjs.com/package/@smartthings/core-sdk/v/9.0.1).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLocation {
	location_id: SmolStr,
	name: SmolStr,
}

impl VendorAccountProvider for SmartThingsAccount {
	fn vendor(&self) -> &'static str { SmartThings::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [OAuth](https://developer.smartthings.com/docs/service-integrations/oauth)
	/// and [Token Management](https://developer.smartthings.com/docs/service-integrations/token-management).
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let Some(app) = self.app()? else {
			return VendorSignIn::Key(KeyPlacement::Bearer).xok();
		};
		VendorSignIn::Person {
			client: OAuthClient {
				client_id: app.client_id,
				client_auth: ClientAuth::Basic(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(app.client_secret),
				)),
				authorize: Some(Url::parse(format!(
					"https://{}/oauth/authorize",
					Self::HOST
				))?),
				token: Url::parse(format!(
					"https://{}/oauth/token",
					Self::HOST
				))?,
				revoke: None,
				device: None,
				// each is good once
				refresh: RefreshRule::Rolls {
					grace: Duration::ZERO,
				},
				idle: Some(30 * DAY),
				// none is documented
				pkce: PkceUse::Unused,
				redirect: app.redirect,
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: vec![Self::INSTALLED.into()],
				dialect: OAuthDialect {
					names_basic: true,
					..default()
				},
			},
			methods: vec![SignInMethod::PastedRedirect],
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(SmartThings::ID, Self::base()?, auth, SmartThingsReader)
			.with_header("user-agent", SmartThings::AGENT)
			.xok()
	}

	/// One device asked for, no request saying whose a token is.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			api.send(
				"read things",
				Request::get("devices").with_param("max", "1"),
				Resend::Safe,
			)
			.await?;
			VendorAccountIdentity::default().xok()
		})
	}

	fn has_tenants(&self) -> bool { true }

	/// The one home an app was let into, which its installation names, sparing
	/// it the scope to read every home. A token reaches each home of its owner,
	/// and lists them.
	fn tenants(
		&self,
		api: ApiClient,
		facts: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		let has_app = self.has_app();
		Box::pin(async move {
			const ACTION: &str = "find the home";
			if has_app {
				let installed =
					facts.get(Self::INSTALLED).ok_or_else(|| {
						bevyhow!(
							"the session does not say which installation it is of, \
						 so sign in again"
						)
					})?;
				let path = Url::from("installedapps").push(installed.as_str());
				let home = api
					.send(ACTION, Request::get(path), Resend::Safe)
					.await?
					.json::<WireInstalled>()?
					.location_id;
				return vec![Tenant {
					id: home.clone(),
					name: home,
				}]
				.xok();
			}
			SmartThingsHome::list::<WireLocation>(
				&api,
				ACTION,
				Request::get("locations"),
			)
			.await?
			.into_iter()
			.map(|home| Tenant {
				id: home.location_id,
				name: home.name,
			})
			.collect::<Vec<_>>()
			.xok()
		})
	}

	/// Their own list of tokens, an app being removed in the SmartThings app
	/// instead.
	fn grants_page(&self) -> Option<Url> {
		match self.has_app() {
			true => None,
			false => Url::parse("https://account.smartthings.com/tokens").ok(),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(
		client_id: Option<&str>,
		client_secret: Option<&str>,
		redirect: Option<&str>,
	) -> SmartThingsAccount {
		SmartThingsAccount {
			name: "samsung".into(),
			secret: "SESSION".into(),
			client_id: client_id.map(SmolStr::new),
			client_secret: client_secret.map(SmolStr::new),
			redirect: redirect.map(SmolStr::new),
		}
	}

	#[beet::test]
	fn signs_in_by_app_or_token() {
		account(None, None, None)
			.app()
			.unwrap()
			.is_none()
			.xpect_true();
		let at = "https://home.example.org/callback";
		let app = account(Some("app"), Some("CLIENT"), Some(at))
			.app()
			.unwrap()
			.unwrap();
		app.redirect.xpect_eq(RedirectShape {
			host: LoopbackHost::Hosted("home.example.org".into()),
			port: None,
			path: "/callback".into(),
		});
		// one in part, and an address the console takes none like
		for account in [
			account(Some("app"), None, Some(at)),
			account(Some("app"), Some("CLIENT"), None),
			account(None, Some("CLIENT"), None),
			account(
				Some("app"),
				Some("CLIENT"),
				Some("http://localhost:8742/callback"),
			),
		] {
			account.app().is_err().xpect_true();
		}
	}
}
