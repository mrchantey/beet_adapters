//! [`LineAccount`], the channel of one LINE Official Account.
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One LINE Official Account, reached as its Messaging API channel, by a
/// [stateless channel access token](https://developers.line.biz/en/docs/basics/channel-access-token/#stateless-channel-access-token)
/// of a quarter of an hour.
///
/// ```bsx
/// <LineAccount bx:ref="garden" name="garden" channel_id="1234567890" secret="GARDEN_LINE"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<LineAccount>)]
pub struct LineAccount {
	/// What a command calls it, ie `garden`.
	pub name: SmolStr,
	/// The channel id, no secret, on the "Basic settings" tab of the LINE
	/// Developers Console.
	pub channel_id: SmolStr,
	/// The name of the secret holding the channel secret of the same tab, which
	/// a token is asked for with and a webhook is signed with.
	pub secret: SmolStr,
}

impl VendorAccountProvider for LineAccount {
	fn vendor(&self) -> &'static str { Line::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By [Issue stateless channel access token](https://developers.line.biz/en/reference/messaging-api/#issue-stateless-channel-access-token),
	/// of which a channel may have any number.
	fn sign_in(&self, secrets: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Client {
			client: OAuthClient {
				client_id: self.channel_id.clone(),
				client_auth: ClientAuth::Body(StoredSecret::new(
					secrets.clone(),
					SecretRef::new(self.secret.clone()),
				)),
				authorize: None,
				token: LineClient::base()?.push("oauth2/v3/token"),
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
		ApiClient::new(Line::ID, LineClient::base()?, auth, LineReader).xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let me = LineClient::new(api).identity().await?;
			VendorAccountIdentity {
				id: Some(me.user_id),
				name: Some(me.display_name),
			}
			.xok()
		})
	}
}
