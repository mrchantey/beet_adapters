//! [`TwilioAccount`], one account, by an API key of it.
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Twilio account, signed in with an
/// [API key](https://www.twilio.com/docs/iam/api-keys) made in its console.
///
/// ```bsx
/// <TwilioAccount bx:ref="shop" name="shop"
/// 	key="SKXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX" secret="SHOP_TWILIO"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TwilioAccount>)]
pub struct TwilioAccount {
	/// The account's name in a command, ie `shop`.
	pub name: SmolStr,
	/// The key's SID, which begins `SK` and opens nothing alone.
	pub key: SmolStr,
	/// The name of the secret holding the key's own secret.
	pub secret: SmolStr,
}

impl VendorAccountProvider for TwilioAccount {
	fn vendor(&self) -> &'static str { Twilio::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		if !Twilio::is_sid("SK", &self.key) {
			bevybail!(
				"`key` is no API key's SID, which begins `SK`: make a key \
				 rather than using the account's own token, which can do \
				 anything and is not revoked alone"
			);
		}
		VendorSignIn::Key(KeyPlacement::BasicPassword {
			username: self.key.clone(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Twilio::ID, TwilioClient::base()?, auth, TwilioReader)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let held = TwilioClient::new(api).configuration().await?;
			VendorAccountIdentity {
				id: Some(held.account_sid),
				name: None,
			}
			.xok()
		})
	}

	/// The console's list of the account's keys, where each is revoked.
	fn grants_page(&self) -> Option<Url> {
		Url::parse(
			"https://console.twilio.com/us1/account/keys-credentials/api-keys",
		)
		.ok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The account's own token, which can do anything, is taken for no key.
	#[beet::test]
	fn wants_a_key() {
		let sign_in = |key: &str| {
			TwilioAccount {
				name: "shop".into(),
				key: key.into(),
				secret: "SHOP_TWILIO".into(),
			}
			.sign_in(&SecretStore::new(MemorySecretStore::default()))
		};
		sign_in("SKaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
		sign_in("ACaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
			.err()
			.unwrap()
			.to_string()
			.xpect_contains("make a key");
	}
}
