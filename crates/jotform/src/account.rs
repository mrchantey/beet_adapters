//! [`JotformAccount`], a Jotform account by an API key.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Jotform account, signed in with a
/// [key](https://www.jotform.com/help/253-how-to-create-a-jotform-api-key/) one
/// of its users made.
///
/// ```bsx
/// <JotformAccount bx:ref="studio" name="studio" secret="STUDIO_JOTFORM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<JotformAccount>)]
pub struct JotformAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
	/// Where the account is kept: one of [`HOSTS`](Self::HOSTS), the first
	/// where this is left out, or the domain of an Enterprise server.
	#[reflect(default)]
	pub host: Option<SmolStr>,
}

impl JotformAccount {
	/// The addresses of the API, by
	/// [region](https://www.jotform.com/developers/api/faq/): the standard one,
	/// the EU's and the one for HIPAA.
	pub const HOSTS: [&'static str; 3] = [
		"api.jotform.com",
		"eu-api.jotform.com",
		"hipaa-api.jotform.com",
	];

	/// What every address asked is under, an Enterprise server's API being a
	/// part of its site.
	pub(crate) fn base(&self) -> Result<Url> {
		let host = self.host.as_deref().unwrap_or(Self::HOSTS[0]);
		let path = match Self::HOSTS.contains(&host) {
			true => "",
			false => "API/",
		};
		let is_domain = host
			.starts_with(|first: char| first.is_ascii_alphanumeric())
			&& host.chars().all(|letter| {
				letter.is_ascii_alphanumeric() || matches!(letter, '-' | '.')
			});
		if !is_domain {
			bevybail!(
				"`{host}` is no `host`, which is a domain alone, ie {}",
				Self::HOSTS.join(", ")
			);
		}
		Url::parse(format!("https://{host}/{path}"))
	}
}

impl VendorAccountProvider for JotformAccount {
	fn vendor(&self) -> &'static str { Jotform::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "APIKEY".into(),
			before: default(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Jotform::ID, self.base()?, auth, JotformReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read account", Request::get("user"), Resend::Safe)
				.await?
				.json::<WireContent<WireUser>>()?
				.content;
			VendorAccountIdentity {
				id: Some(user.username),
				name: Some(user.name).filter(|name| !name.is_empty()),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn asks_a_domain_alone() {
		let base = |host: Option<&str>| {
			JotformAccount {
				name: "studio".into(),
				secret: "KEY".into(),
				host: host.map(SmolStr::new),
			}
			.base()
			.map(|base| base.to_string())
		};
		base(None).unwrap().xpect_eq("https://api.jotform.com/");
		base(Some("eu-api.jotform.com"))
			.unwrap()
			.xpect_eq("https://eu-api.jotform.com/");
		base(Some("forms.example.com"))
			.unwrap()
			.xpect_eq("https://forms.example.com/API/");
		for host in ["", "example.com/forms", "key@example.com", "a b"] {
			base(Some(host)).xpect_err();
		}
	}
}
