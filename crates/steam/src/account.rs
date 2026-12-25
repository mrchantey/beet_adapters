//! [`SteamAccount`], a person on Steam by a key of theirs.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A person on Steam, read with a
/// [Web API key](https://partner.steamgames.com/doc/webapi_overview/auth) of
/// their own.
///
/// ```bsx
/// <SteamAccount bx:ref="steam" name="player" person="example_player" secret="PLAYER_STEAM"/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<SteamAccount>)]
pub struct SteamAccount {
	/// What a command calls it, ie `player`.
	pub name: SmolStr,
	/// Whose games and friends these are, since a key names nobody: the 17
	/// digits of a Steam id, or the name a person chose for the address of
	/// their profile. Hidden play is read only where the key is theirs too.
	pub person: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
}

impl SteamAccount {
	/// The host for the key of a person. The other, for a publisher's,
	/// [refuses it](https://partner.steamgames.com/doc/webapi_overview) and
	/// limits whoever goes on asking.
	pub(crate) const BASE: &'static str = "https://api.steampowered.com/";
}

impl VendorAccountProvider for SteamAccount {
	fn vendor(&self) -> &'static str { Steam::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	/// The `x-webapi-key` header of
	/// [authentication](https://partner.steamgames.com/doc/webapi_overview/auth),
	/// which keeps the key out of every address.
	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "x-webapi-key".into(),
			before: default(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Steam::ID, Url::parse(Self::BASE)?, auth, SteamReader)
			.xok()
	}

	/// The person of the tag, whom the key proves itself by reading. Nothing
	/// says whether the key is theirs.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		let client = SteamClient::new(api, self);
		Box::pin(async move {
			let profile = client.profile(None).await?;
			VendorAccountIdentity {
				id: Some(profile.id),
				name: Some(profile.name.into()),
			}
			.xok()
		})
	}
}
