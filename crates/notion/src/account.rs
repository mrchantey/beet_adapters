//! [`NotionAccount`], a connection to a Notion workspace by its token.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A workspace of Notion, signed in to with the token of an internal
/// connection, which reaches the pages shared with it, or with a personal
/// access token, which reaches whatever its user does.
///
/// ```bsx
/// <NotionAccount bx:ref="notion" name="workshop" secret="WORKSHOP_NOTION"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<NotionAccount>)]
pub struct NotionAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl NotionAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.notion.com/v1/";
	/// Which [version](https://developers.notion.com/reference/versioning)
	/// answers, a request naming none being refused.
	pub(crate) const VERSION: (&'static str, &'static str) =
		("notion-version", "2026-12-01");
}

impl VendorAccountProvider for NotionAccount {
	fn vendor(&self) -> &'static str { Notion::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// By
	/// [authentication](https://developers.notion.com/reference/authentication).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: "Bearer ".into(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let (name, version) = Self::VERSION;
		ApiClient::new(Notion::ID, Url::parse(Self::BASE)?, auth, NotionReader)
			.with_header(name, version)
			.xok()
	}

	/// By
	/// [retrieve your token's bot user](https://developers.notion.com/reference/get-self).
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let bot = api
				.send("read bot", Request::get("users/me"), Resend::Safe)
				.await?
				.json::<WireBot>()?;
			VendorAccountIdentity {
				id: Some(bot.id),
				name: match (bot.name, bot.bot.workspace_name) {
					(Some(name), Some(workspace)) => {
						Some(format!("{name} in {workspace}").into())
					}
					(name, workspace) => name.or(workspace),
				},
			}
			.xok()
		})
	}
}
