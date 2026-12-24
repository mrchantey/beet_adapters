//! [`TrelloAccount`], a member of Trello by a token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A member of Trello, signed in with a token they allowed a Power-Up of their
/// own, which reaches whatever they do.
///
/// ```bsx
/// <TrelloAccount bx:ref="trello" name="workshop" api_key="YOUR_API_KEY" secret="WORKSHOP_TRELLO"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TrelloAccount>)]
pub struct TrelloAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The Power-Up's API key, which may be known to anyone.
	pub api_key: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// The name of the secret holding the Power-Up's own, which its webhooks
	/// are signed with. Left out, changes are only polled for.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl TrelloAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.trello.com/1/";

	/// The header the key and the token share, by
	/// [passing them](https://developer.atlassian.com/cloud/trello/guides/rest-api/authorization/#passing-token-and-key-in-api-requests).
	fn placement(&self) -> Result<KeyPlacement> {
		let is_key = !self.api_key.is_empty()
			&& self
				.api_key
				.chars()
				.all(|char| char.is_ascii_alphanumeric());
		match is_key {
			true => KeyPlacement::Header {
				name: "authorization".into(),
				before: format!(
					r#"OAuth oauth_consumer_key="{}", oauth_token=""#,
					self.api_key
				)
				.into(),
				after: "\"".into(),
			}
			.xok(),
			false => bevybail!(
				"the `api_key` of `{}` is no key of Trello's, which is letters \
				 and digits: copy it from https://trello.com/apps/admin",
				self.name
			),
		}
	}
}

impl VendorAccountProvider for TrelloAccount {
	fn vendor(&self) -> &'static str { Trello::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		self.placement().map(VendorSignIn::Key)
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Trello::ID, Url::parse(Self::BASE)?, auth, TrelloReader)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let request = Request::get("members/me")
				.with_param("fields", WireMember::FIELDS);
			let member = api
				.send("read member", request, Resend::Safe)
				.await?
				.json::<WireMember>()?;
			VendorAccountIdentity {
				name: Some(member.name()),
				id: Some(member.id),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The token shares its header with the key, so the key may end neither.
	#[beet::test]
	fn takes_no_key_that_breaks_the_header() {
		let placement = |api_key: &str| {
			TrelloAccount {
				name: "workshop".into(),
				api_key: api_key.into(),
				secret: "TOKEN".into(),
				hook_secret: None,
			}
			.placement()
		};
		placement("0471642aefef5fa1fa76530ce1ba4c85")
			.unwrap()
			.place(Request::get("members/me"), "token\n")
			.unwrap()
			.headers()
			.first_raw("authorization")
			.unwrap()
			.xpect_eq(
				r#"OAuth oauth_consumer_key="0471642aefef5fa1fa76530ce1ba4c85", oauth_token="token""#,
			);
		for api_key in ["", "a\", oauth_token=\"b", "a b"] {
			placement(api_key).xpect_err();
		}
	}
}
