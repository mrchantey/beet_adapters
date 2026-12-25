//! [`MatrixAccount`], one account of a homeserver, by its access token.
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Matrix account, signed in with an
/// [access token](https://spec.matrix.org/latest/client-server-api/#using-access-tokens)
/// of its homeserver.
///
/// ```bsx
/// <MatrixAccount bx:ref="garden" name="garden" homeserver="https://matrix.example.org" secret="GARDEN_MATRIX"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MatrixAccount>)]
pub struct MatrixAccount {
	/// The account's name in a command, ie `garden`.
	pub name: SmolStr,
	/// Where its homeserver answers, ie `https://matrix.example.org`, which may
	/// differ from the name its user ids end in.
	pub homeserver: SmolStr,
	/// The name of the secret holding the access token.
	pub secret: SmolStr,
}

impl MatrixAccount {
	/// The homeserver's address, without a slash after it.
	///
	/// # Errors
	/// Errors for one without TLS, over which a token would be read by others.
	pub(crate) fn base(&self) -> Result<Url> {
		let base = Url::parse(self.homeserver.trim_end_matches('/'))?;
		if base.host().is_none()
			|| !base.scheme().is_secure()
			|| !base.params().is_empty()
			|| base.fragment().is_some()
		{
			bevybail!(
				"`{}` is no homeserver's address, ie \
				 `https://matrix.example.org`, which a token is sent to over \
				 https alone",
				self.homeserver
			);
		}
		base.xok()
	}
}

impl VendorAccountProvider for MatrixAccount {
	fn vendor(&self) -> &'static str { Matrix::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Matrix::ID, self.base()?, auth, MatrixReader).xok()
	}
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let base = self.base();
		Box::pin(async move {
			let client = MatrixClient::new(api, base?);
			let me = client.user_id().await?;
			VendorAccountIdentity {
				name: client.display_name(&me).await?,
				id: Some(me),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn takes_a_secure_address() {
		let base = |homeserver: &str| {
			MatrixAccount {
				name: "garden".into(),
				homeserver: homeserver.into(),
				secret: "GARDEN_MATRIX".into(),
			}
			.base()
		};
		base("https://matrix.example.org/")
			.unwrap()
			.to_string()
			.as_str()
			.xpect_eq("https://matrix.example.org/");
		for refused in [
			"http://matrix.example.org",
			"matrix.example.org",
			"https://matrix.example.org?a=b",
		] {
			base(refused).xpect_err();
		}
	}
}
