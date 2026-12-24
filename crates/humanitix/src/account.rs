//! [`HumanitixAccount`], one event host.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One event host on Humanitix, by an
/// [API key](https://developer.humanitix.com/guides/overview.md) of theirs,
/// which does what the scopes chosen for it allow.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<HumanitixAccount>)]
pub struct HumanitixAccount {
	/// What a command calls it, ie `host`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
	/// The name of the secret holding the signing secret of a webhook, which
	/// Humanitix gives as one is added in its console.
	#[reflect(default)]
	pub hook_secret: Option<SmolStr>,
}

impl HumanitixAccount {
	/// What every address of the API is under.
	pub(crate) const BASE: &'static str = "https://api.humanitix.com/v1";
}

impl VendorAccountProvider for HumanitixAccount {
	fn vendor(&self) -> &'static str { Humanitix::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }
	fn hook_secret(&self) -> Option<&SmolStr> { self.hook_secret.as_ref() }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::Header {
			name: "x-api-key".into(),
			before: default(),
			after: default(),
		})
		.xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(
			Humanitix::ID,
			Url::parse(Self::BASE)?,
			auth,
			HumanitixReader,
		)
		.xok()
	}

	/// Proves the key and names nobody. An event says whose it is, and an old
	/// key also lists those another host shares, so the first may be anyone's.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let request = Request::get("events")
				.with_param("page", "1")
				.with_param("pageSize", "1");
			let answer = api.send("list events", request, Resend::Safe).await;
			match answer {
				// a good key without `events:read`
				Err(err)
					if HumanitixClient::refusal(&err)
						!= Some(ApiFailureKind::MissingScope) =>
				{
					Err(err)
				}
				_ => VendorAccountIdentity::default().xok(),
			}
		})
	}
}
