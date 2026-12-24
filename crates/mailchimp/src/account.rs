//! [`MailchimpAccount`], a Mailchimp account by a key of its user's.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A Mailchimp account, signed in with an API key one of its users made, which
/// reaches whatever that user does.
///
/// ```bsx
/// <MailchimpAccount bx:ref="mailchimp" name="studio" secret="STUDIO_MAILCHIMP"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MailchimpAccount>)]
pub struct MailchimpAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
	/// The data center to ask, ie `us19`, the end of the key. Left out,
	/// Mailchimp's one address for every account is asked.
	#[reflect(default)]
	pub server: Option<SmolStr>,
}

impl MailchimpAccount {
	/// What every address of the API is under, by
	/// [its structure](https://mailchimp.com/developer/marketing/api-concepts/api-structure/).
	pub(crate) fn base(&self) -> Result<Url> {
		match &self.server {
			None => Url::parse("https://api.mailchimp.com/3.0/"),
			Some(server)
				if !server.is_empty()
					&& server
						.chars()
						.all(|char| char.is_ascii_alphanumeric()) =>
			{
				Url::parse(format!("https://{server}.api.mailchimp.com/3.0/"))
			}
			Some(server) => bevybail!(
				"`{server}` is no data center of Mailchimp's, ie `us19`"
			),
		}
	}
}

/// The account, by `GET /`.
#[derive(Deserialize)]
struct WireRoot {
	account_id: SmolStr,
	account_name: SmolStr,
}

impl VendorAccountProvider for MailchimpAccount {
	fn vendor(&self) -> &'static str { Mailchimp::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [its authentication](https://mailchimp.com/developer/marketing/api-concepts/authentication/).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Mailchimp::ID, self.base()?, auth, MailchimpReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let request = Request::get("")
				.with_param("fields", "account_id,account_name");
			let root = api
				.send("read account", request, Resend::Safe)
				.await?
				.json::<WireRoot>()?;
			VendorAccountIdentity {
				id: Some(root.account_id),
				name: Some(root.account_name),
			}
			.xok()
		})
	}

	/// An audience, which Mailchimp's own API calls a list.
	fn has_tenants(&self) -> bool { true }
	fn tenants(
		&self,
		api: ApiClient,
		_: BTreeMap<SmolStr, SmolStr>,
	) -> Reply<Vec<Tenant>> {
		Box::pin(async move {
			WireList::all(&api)
				.await?
				.into_iter()
				.map(|list| Tenant {
					id: list.id,
					name: list.name,
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A server is a word, so a tag cannot send the key elsewhere.
	#[beet::test]
	fn asks_no_other_host() {
		let base = |server: Option<&str>| {
			MailchimpAccount {
				name: "studio".into(),
				secret: "KEY".into(),
				server: server.map(SmolStr::new),
			}
			.base()
		};
		base(None)
			.unwrap()
			.to_string()
			.xpect_eq("https://api.mailchimp.com/3.0/");
		base(Some("us19"))
			.unwrap()
			.to_string()
			.xpect_eq("https://us19.api.mailchimp.com/3.0/");
		for server in ["", "example.com/", "us19.example.com#"] {
			base(Some(server)).xpect_err();
		}
	}
}
