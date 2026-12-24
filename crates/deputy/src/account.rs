//! [`DeputyAccount`], a permanent token of one business.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A [permanent token](https://developer.deputy.com/docs/the-hello-world-of-deputy)
/// somebody made for one business at Deputy, doing whatever they may.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<DeputyAccount>)]
pub struct DeputyAccount {
	/// What a command calls it, ie `cafe`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// The business and where it is kept, ie `cornercafe.au` for one at
	/// `https://cornercafe.au.deputy.com`.
	pub install: SmolStr,
}

impl DeputyAccount {
	/// What every address of the business is under.
	pub(crate) fn base(&self) -> Result<Url> {
		let is_name = |part: &str| {
			!part.is_empty()
				&& part
					.chars()
					.all(|char| char.is_ascii_alphanumeric() || char == '-')
		};
		match self.install.split('.').all(is_name) {
			true => {
				Url::parse(format!("https://{}.deputy.com/api", self.install))
			}
			false => bevybail!(
				"`{}` is no install of Deputy's, ie `cornercafe.au`",
				self.install
			),
		}
	}
}

/// Whose token it is, by `GET /v1/me`, whose answer is not documented.
#[derive(Default, Deserialize)]
#[serde(default)]
struct WireMe {
	#[serde(rename = "Name")]
	name: Option<SmolStr>,
}

impl VendorAccountProvider for DeputyAccount {
	fn vendor(&self) -> &'static str { Deputy::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [the guide](https://developer.deputy.com/docs/using-oauth-20), which
	/// has one header for every request.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Deputy::ID, self.base()?, auth, DeputyReader).xok()
	}

	/// The business, which is what a token reaches.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let install = self.install.clone();
		Box::pin(async move {
			let me = api
				.send(
					"read whose token it is",
					Request::get("v1/me"),
					Resend::Safe,
				)
				.await?
				.json::<WireMe>()?;
			VendorAccountIdentity {
				id: Some(install),
				name: me.name,
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An install is a name, so a tag cannot send the token elsewhere.
	#[beet::test]
	fn asks_no_other_host() {
		let base = |install: &str| {
			DeputyAccount {
				name: "cafe".into(),
				secret: "KEY".into(),
				install: install.into(),
			}
			.base()
		};
		for install in ["corner-cafe.au", "cornercafe"] {
			base(install)
				.unwrap()
				.to_string()
				.xpect_eq(format!("https://{install}.deputy.com/api"));
		}
		for install in ["", "cafe.", "example.com/", "example.com#", "a b"] {
			base(install).xpect_err();
		}
	}
}
