//! [`MondayAccount`], a user of monday by a token of theirs.
use crate::client::*;
use crate::documents::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A user of monday, signed in with their personal API token, which reaches
/// whatever they do.
///
/// ```bsx
/// <MondayAccount bx:ref="monday" name="workshop" secret="WORKSHOP_MONDAY"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<MondayAccount>)]
pub struct MondayAccount {
	/// What a command calls it, ie `workshop`.
	pub name: SmolStr,
	/// The name of the secret holding the token.
	pub secret: SmolStr,
}

impl MondayAccount {
	/// The one address of the API.
	pub(crate) const BASE: &'static str = "https://api.monday.com/v2";
	/// Which
	/// [version](https://developer.monday.com/api-reference/docs/api-versioning)
	/// answers, each being kept for a year or so. A request naming none is
	/// refused.
	pub(crate) const VERSION: (&'static str, &'static str) =
		("api-version", "2026-10");
}

impl VendorAccountProvider for MondayAccount {
	fn vendor(&self) -> &'static str { Monday::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The token alone, by
	/// [authentication](https://developer.monday.com/api-reference/docs/authentication).
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "authorization".into(),
			before: default(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		let (name, version) = Self::VERSION;
		ApiClient::new(Monday::ID, Url::parse(Self::BASE)?, auth, MondayReader)
			.with_header(name, version)
			.xok()
	}

	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let client = MondayClient {
			api,
			account: self.name.clone(),
			columns: default(),
		};
		Box::pin(async move {
			let user = client
				.ask::<WireMe>(documents::READ_ME, value!({}), Resend::Safe)
				.await?
				.me;
			VendorAccountIdentity {
				id: Some(user.id),
				name: Some(user.name),
			}
			.xok()
		})
	}
}
