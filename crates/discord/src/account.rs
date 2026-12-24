//! [`DiscordAccount`], a bot by its token.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Discord bot, signed in with the token its application's *Bot* page shows
/// once.
///
/// ```bsx
/// <DiscordAccount bx:ref="bot" name="bot" secret="BOT_DISCORD"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<DiscordAccount>)]
pub struct DiscordAccount {
	/// The account's name in a command, ie `bot`.
	pub name: SmolStr,
	/// The name of the secret holding the bot's token.
	pub secret: SmolStr,
}

impl VendorAccountProvider for DiscordAccount {
	fn vendor(&self) -> &'static str { Discord::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	/// `Authorization: Bot <token>`, as
	/// <https://docs.discord.com/developers/reference#authentication> has it.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: "Bot ".into(),
			after: SmolStr::default(),
		})
		.xok()
	}
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Discord::ID,
			DiscordHttpClient::base()?,
			auth,
			DiscordReader,
		)
		.xok()
	}
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let me = DiscordHttpClient::new(api).send(GetCurrentUser).await?;
			VendorAccountIdentity {
				id: Some(me.id.to_string().into()),
				name: Some(me.name.into()),
			}
			.xok()
		})
	}
}
