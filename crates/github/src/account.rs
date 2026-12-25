//! [`GithubAccount`], a person by a token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A person's GitHub, signed in with a personal access token.
///
/// ```bsx
/// <GithubAccount bx:ref="github" name="workshop" secret="WORKSHOP_GITHUB"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<GithubAccount>)]
pub struct GithubAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl GithubAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.github.com";

	/// The headers of every request, by
	/// [getting started](https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api):
	/// one naming no version is answered as an older one, and one naming no
	/// client is refused.
	pub(crate) fn with_headers(api: ApiClient) -> ApiClient {
		api.with_header("accept", "application/vnd.github+json")
			.with_header("x-github-api-version", "2026-03-10")
			.with_header("user-agent", "beet_adapters")
	}
}

impl VendorAccountProvider for GithubAccount {
	fn vendor(&self) -> &'static str { Github::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [authenticating](https://docs.github.com/en/rest/authentication/authenticating-to-the-rest-api).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Github::ID, Url::parse(Self::BASE)?, auth, GithubReader)
			.xmap(Self::with_headers)
			.xok()
	}

	/// By
	/// [the authenticated user](https://docs.github.com/en/rest/users/users#get-the-authenticated-user),
	/// which takes no permission.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read user", Request::get("user"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.id.to_string().into()),
				name: Some(user.login),
			}
			.xok()
		})
	}
}
