//! [`TypeformAccount`], a Typeform account by a personal access token.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Typeform account, signed in with a
/// [personal access token](https://www.typeform.com/developers/get-started/personal-access-token/)
/// one of its users made.
///
/// ```bsx
/// <TypeformAccount bx:ref="typeform" name="studio" secret="STUDIO_TYPEFORM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TypeformAccount>)]
pub struct TypeformAccount {
	/// What a command calls it, ie `studio`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
	/// Where the account keeps its responses, one of [`HOSTS`](Self::HOSTS).
	/// Left out it is the first.
	#[reflect(default)]
	pub host: Option<SmolStr>,
}

impl TypeformAccount {
	/// Every address of the API, by
	/// [its data centers](https://www.typeform.com/developers/get-started/responses-data-center/),
	/// the last two being for Enterprise accounts that keep their responses in
	/// the EU.
	pub const HOSTS: [&'static str; 3] =
		["api.typeform.com", "api.eu.typeform.com", "api.typeform.eu"];

	/// What every address asked is under.
	pub(crate) fn base(&self) -> Result<Url> {
		let host = self.host.as_deref().unwrap_or(Self::HOSTS[0]);
		if !Self::HOSTS.contains(&host) {
			bevybail!(
				"`{host}` is no address of Typeform's API, which are {}",
				Self::HOSTS.join(", ")
			);
		}
		Url::parse(format!("https://{host}/"))
	}
}

/// Whose token it is, by
/// [`GET /me`](https://www.typeform.com/developers/get-started/hands-on/).
#[derive(Deserialize)]
struct WireUser {
	alias: SmolStr,
	email: SmolStr,
}

impl VendorAccountProvider for TypeformAccount {
	fn vendor(&self) -> &'static str { Typeform::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Typeform::ID, self.base()?, auth, TypeformReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send("read account", Request::get("me"), Resend::Safe)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				id: Some(user.email),
				name: Some(user.alias),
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
			TypeformAccount {
				name: "studio".into(),
				secret: "KEY".into(),
				host: host.map(SmolStr::new),
			}
			.base()
		};
		base(None)
			.unwrap()
			.to_string()
			.xpect_eq("https://api.typeform.com/");
		base(Some("api.typeform.eu"))
			.unwrap()
			.to_string()
			.xpect_eq("https://api.typeform.eu/");
		for host in ["", "example.com", "api.typeform.com.example.com"] {
			base(Some(host)).xpect_err();
		}
	}
}
