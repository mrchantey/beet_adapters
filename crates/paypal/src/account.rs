//! [`PayPalAccount`], an app of one PayPal business account.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One PayPal account, reached as an app made in it, by the
/// [client credentials grant](https://developer.paypal.com/api/rest/authentication/).
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<PayPalAccount>)]
pub struct PayPalAccount {
	/// What a command calls it, ie `shop`.
	pub name: SmolStr,
	/// The app's client id, no secret.
	pub client_id: SmolStr,
	/// The name of the secret holding the app's client secret.
	pub secret: SmolStr,
	/// Whether the app is of the sandbox, whose money is not real.
	#[reflect(default)]
	pub is_sandbox: bool,
	/// The id of a webhook made by hand, no secret. One made by
	/// `changes/register` is remembered without it.
	#[reflect(default)]
	pub webhook_id: Option<SmolStr>,
}

impl PayPalAccount {
	/// What the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		Url::parse(match self.is_sandbox {
			true => "https://api-m.sandbox.paypal.com",
			false => "https://api-m.paypal.com",
		})
	}
}

impl VendorAccountProvider for PayPalAccount {
	fn vendor(&self) -> &'static str { "paypal" }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The app trades its own secret for a token of some hours, granted what
	/// the app's features allow.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Client {
			client: OAuthClient {
				client_id: self.client_id.clone(),
				client_auth: ClientAuth::Basic(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.secret.clone()),
				)),
				authorize: None,
				token: self.base()?.push("v1/oauth2/token"),
				revoke: None,
				device: None,
				refresh: RefreshRule::Absent,
				idle: None,
				pkce: PkceUse::Unused,
				redirect: default(),
				authorize_params: default(),
				json_body: false,
				placement: KeyPlacement::Bearer,
				facts: default(),
				dialect: default(),
			},
			scopes: default(),
		}
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new("paypal", self.base()?, auth, PayPalReader).xok()
	}

	/// The app itself, PayPal saying nowhere whose account it is in. Its
	/// webhooks are read to prove the token is taken, which one that may not
	/// read them is too.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let client_id = self.client_id.clone();
		Box::pin(async move {
			let request = Request::get(WireWebhooks::PATH);
			match api.send("list webhooks", request, Resend::Safe).await {
				Err(err)
					if !PayPalClient::is_failure(
						&err,
						ApiFailureKind::MissingScope,
					) =>
				{
					return Err(err);
				}
				_ => {}
			}
			VendorAccountIdentity {
				id: Some(client_id),
				name: None,
			}
			.xok()
		})
	}
}
