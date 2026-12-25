//! [`StackExchangeAccount`], a user by a token of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of the Stack Exchange network, signed in with a token they gave an
/// app of their own.
///
/// ```bsx
/// <StackExchangeAccount bx:ref="stack" name="workshop"
/// 	key="AppRequestKey" secret="WORKSHOP_STACK_EXCHANGE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<StackExchangeAccount>)]
pub struct StackExchangeAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The app's request key, which is no secret: a page that signs its
	/// visitors in holds it.
	pub key: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl StackExchangeAccount {
	/// What every address of the API is under, its
	/// [version](https://api.stackexchange.com/docs/change-log) in it.
	pub(crate) const BASE: &'static str = "https://api.stackexchange.com/2.3/";
}

impl VendorAccountProvider for StackExchangeAccount {
	fn vendor(&self) -> &'static str { StackExchange::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [authentication](https://api.stackexchange.com/docs/authentication),
	/// "usage", a token having nothing to renew it with.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			StackExchange::ID,
			Url::parse(Self::BASE)?,
			auth,
			StackExchangeReader,
		)
		.xok()
	}

	/// The one number a user has over every site, by
	/// [`/me/associated`](https://api.stackexchange.com/docs/me-associated-users),
	/// which is of no site and takes no scope. One with an account on none is
	/// known by the token alone.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let request = Request::get("me/associated")
			.with_param("pagesize", "1")
			.with_param("key", &self.key);
		Box::pin(async move {
			let users = api
				.send("read user", request, Resend::Safe)
				.await?
				.json::<WireAnswer<WireNetworkUser>>()?;
			VendorAccountIdentity {
				id: users
					.items
					.first()
					.map(|user| user.account_id.to_string().into()),
				name: None,
			}
			.xok()
		})
	}
}
