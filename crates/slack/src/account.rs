//! [`SlackAccount`], an app installed in a workspace, by its bot's token.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A Slack app installed in one workspace, signed in with its *Bot User OAuth
/// Token*.
///
/// ```bsx
/// <SlackAccount bx:ref="work" name="work" secret="WORK_SLACK" app_token="WORK_SLACK_APP"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SlackAccount>)]
pub struct SlackAccount {
	/// The account's name in a command, ie `work`.
	pub name: SmolStr,
	/// The name of the secret holding the bot's token, `xoxb-..`.
	pub secret: SmolStr,
	/// The name of the secret holding the app-level token, `xapp-..`, which
	/// opens [Socket Mode](https://docs.slack.dev/apis/events-api/using-socket-mode).
	/// Without one what is said is asked for and never told of.
	#[reflect(default)]
	pub app_token: Option<SmolStr>,
}

impl VendorAccountProvider for SlackAccount {
	fn vendor(&self) -> &'static str { Slack::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Bearer).xok()
	}
	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Slack::ID, SlackClient::base()?, auth, SlackReader).xok()
	}
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let me = SlackClient::new(api).identity().await?;
			VendorAccountIdentity {
				id: Some(me.user_id),
				name: Some(format!("{} at {}", me.user, me.team).into()),
			}
			.xok()
		})
	}
}
