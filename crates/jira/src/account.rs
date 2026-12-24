//! [`JiraAccount`], a user of one Jira site by an API token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of a Jira Cloud site, signed in with an
/// [API token](https://support.atlassian.com/atlassian-account/docs/manage-api-tokens-for-your-atlassian-account/)
/// they made.
///
/// ```bsx
/// <JiraAccount bx:ref="jira" name="workshop" site="your-domain.atlassian.net" email="me@example.com" secret="WORKSHOP_JIRA"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<JiraAccount>)]
pub struct JiraAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The site's host, ie `your-domain.atlassian.net`.
	pub site: SmolStr,
	/// The address the user signs in to Atlassian with.
	pub email: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// The site's
	/// [cloud id](https://support.atlassian.com/jira/kb/retrieve-my-atlassian-sites-cloud-id/),
	/// for a token made with scopes, which the site itself refuses. Left out
	/// for one made without.
	#[reflect(default)]
	pub cloud_id: Option<SmolStr>,
}

impl JiraAccount {
	/// What each path of the
	/// [API](https://developer.atlassian.com/cloud/jira/platform/rest/v3/intro/)
	/// is under.
	const API: &'static str = "rest/api/3/";

	/// The site's address, without a slash after it.
	///
	/// # Errors
	/// Errors for anything but a host, which the token would be sent to.
	pub(crate) fn site(&self) -> Result<SmolStr> {
		let is_host = self.site.contains('.')
			&& self.site.split('.').all(|label| {
				!label.is_empty()
					&& label.bytes().all(|byte| {
						byte.is_ascii_alphanumeric() || byte == b'-'
					})
			});
		match is_host {
			true => SmolStr::from(format!("https://{}", self.site)).xok(),
			false => bevybail!(
				"`{}` is no host of a site, ie `your-domain.atlassian.net`",
				self.site
			),
		}
	}

	/// What every address of the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		let site = self.site()?;
		let Some(cloud) = &self.cloud_id else {
			return Url::parse(format!("{site}/{}", Self::API));
		};
		let is_id = !cloud.is_empty()
			&& cloud
				.bytes()
				.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
		match is_id {
			true => Url::parse(format!(
				"https://api.atlassian.com/ex/jira/{cloud}/{}",
				Self::API
			)),
			false => bevybail!(
				"`{cloud}` is no cloud id: `{site}/_edge/tenant_info` tells it"
			),
		}
	}
}

impl VendorAccountProvider for JiraAccount {
	fn vendor(&self) -> &'static str { Jira::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [basic auth](https://developer.atlassian.com/cloud/jira/platform/basic-auth-for-rest-apis/).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		let is_email = self.email.contains('@')
			&& !self
				.email
				.contains(|char: char| char == ':' || char.is_control());
		match is_email {
			true => VendorSignIn::Key(KeyPlacement::BasicPassword {
				username: self.email.clone(),
			})
			.xok(),
			false => bevybail!(
				"the `email` of `{}` is no address: it is the one its user \
				 signs in to Atlassian with",
				self.name
			),
		}
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Jira::ID, self.base()?, auth, JiraReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read user", Request::get("myself"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.account_id),
				name: Some(user.display_name),
			}
			.xok()
		})
	}

	/// Where each token is listed and revoked.
	fn grants_page(&self) -> Option<Url> {
		Url::parse(
			"https://id.atlassian.com/manage-profile/security/api-tokens",
		)
		.ok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(site: &str, cloud_id: Option<&str>) -> JiraAccount {
		JiraAccount {
			name: "workshop".into(),
			site: site.into(),
			email: "me@example.com".into(),
			secret: "KEY".into(),
			cloud_id: cloud_id.map(Into::into),
		}
	}

	/// A token with scopes is asked for through Atlassian, any other at the
	/// site.
	#[beet::test]
	fn addresses_a_site() {
		let site = "your-domain.atlassian.net";
		let base = |cloud| account(site, cloud).base().unwrap().to_string();
		base(None).xpect_eq("https://your-domain.atlassian.net/rest/api/3/");
		base(Some("1324a887-45db")).xpect_eq(
			"https://api.atlassian.com/ex/jira/1324a887-45db/rest/api/3/",
		);
	}

	/// The token goes to no address but a host.
	#[beet::test]
	fn refuses_what_is_no_site() {
		for site in [
			"",
			"your-domain",
			"https://your-domain.atlassian.net",
			"example.com/@your-domain.atlassian.net",
			"example.com:80",
		] {
			account(site, None).base().xpect_err();
		}
		account("your-domain.atlassian.net", Some("../1"))
			.base()
			.xpect_err();
	}
}
