//! [`TelegramAccount`], one bot, by the token BotFather gave it.
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Telegram bot, signed in with the token
/// [@BotFather](https://core.telegram.org/bots/features#botfather) gave it.
///
/// ```bsx
/// <TelegramAccount bx:ref="garden" name="garden" secret="GARDEN_TELEGRAM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<TelegramAccount>)]
pub struct TelegramAccount {
	/// The account's name in a command, ie `garden`.
	pub name: SmolStr,
	/// The name of the secret holding the bot's token.
	pub secret: SmolStr,
}

impl VendorAccountProvider for TelegramAccount {
	fn vendor(&self) -> &'static str { Telegram::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Path {
			before: "bot".into(),
		})
		.xok()
	}
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Telegram::ID,
			TelegramClient::base()?,
			auth,
			TelegramReader,
		)
		.xok()
	}
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let me = TelegramClient::new(api).identity().await?;
			VendorAccountIdentity {
				id: Some(me.id.to_string().into()),
				name: Some(match &me.username {
					Some(username) => {
						format!("{} (@{username})", me.first_name).into()
					}
					None => me.first_name,
				}),
			}
			.xok()
		})
	}
}
