//! [`SurveyMonkeyAccount`], a SurveyMonkey account by an app's access token.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A SurveyMonkey account, signed in with the access token of an
/// [app](https://api.surveymonkey.com/v3/docs) of its own.
///
/// ```bsx
/// <SurveyMonkeyAccount bx:ref="studio" name="studio" secret="STUDIO_SURVEYMONKEY"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SurveyMonkeyAccount>)]
pub struct SurveyMonkeyAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// Where the account is kept, one of [`HOSTS`](Self::HOSTS). Left out it is
	/// the first.
	#[reflect(default)]
	pub host: Option<SmolStr>,
	/// The name of the secret its webhooks are signed with, the app's client id
	/// and its secret as `<client id>&<secret>`. Left out, responses are only
	/// polled for.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl SurveyMonkeyAccount {
	/// Every address of the API, for accounts kept in the US, the EU and
	/// Canada.
	pub const HOSTS: [&'static str; 3] = [
		"api.surveymonkey.com",
		"api.eu.surveymonkey.com",
		"api.surveymonkey.ca",
	];

	/// What every address asked is under.
	pub(crate) fn base(&self) -> Result<Url> {
		let host = self.host.as_deref().unwrap_or(Self::HOSTS[0]);
		if !Self::HOSTS.contains(&host) {
			bevybail!(
				"`{host}` is no address of SurveyMonkey's API, which are {}",
				Self::HOSTS.join(", ")
			);
		}
		Url::parse(format!("https://{host}/v3/"))
	}
}

impl VendorAccountProvider for SurveyMonkeyAccount {
	fn vendor(&self) -> &'static str { SurveyMonkey::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(SurveyMonkey::ID, self.base()?, auth, SurveyMonkeyReader)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read user", Request::get("users/me"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.id),
				name: Some(user.username),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A tag cannot send the token elsewhere.
	#[beet::test]
	fn asks_no_other_host() {
		let base = |host: Option<&str>| {
			SurveyMonkeyAccount {
				name: "studio".into(),
				secret: "KEY".into(),
				host: host.map(SmolStr::new),
				hook_secret: None,
			}
			.base()
		};
		base(None)
			.unwrap()
			.to_string()
			.xpect_eq("https://api.surveymonkey.com/v3/");
		base(Some("api.surveymonkey.ca"))
			.unwrap()
			.to_string()
			.xpect_eq("https://api.surveymonkey.ca/v3/");
		for host in ["", "example.com", "api.surveymonkey.com.example.com"] {
			base(Some(host)).xpect_err();
		}
	}
}
