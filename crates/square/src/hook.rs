//! [`SquareHook`], what Square posts as something changes.
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;
use serde_json::json;

/// Lands each event under the id its feed gives it, so one both polled and
/// delivered is told once.
pub(crate) struct SquareHook {
	pub client: SquareClient,
	/// The signature key the account names.
	pub declared: Option<StoredSecret>,
	/// What the tag watches.
	pub watched: Vec<SmolStr>,
}

/// A [subscription](https://developer.squareup.com/reference/square/objects/WebhookSubscription).
#[derive(Deserialize)]
struct WireSubscription {
	id: SmolStr,
	#[serde(default)]
	notification_url: String,
	signature_key: Option<String>,
}

impl SquareHook {
	const SUBSCRIPTIONS: &'static str = "v2/webhooks/subscriptions";

	/// Where the signature key is, the core's own place for one where the
	/// account names none.
	fn secret(&self, minted: StoredSecret) -> StoredSecret {
		self.declared.clone().unwrap_or(minted)
	}
}

impl SquareClient {
	/// Every subscription that posts to `url`.
	async fn subscriptions_at(&self, url: &str) -> Result<Vec<SmolStr>> {
		let listing = Listing::get("list webhooks", SquareHook::SUBSCRIPTIONS)
			.with("include_disabled", true)
			.with("limit", 100);
		self.all::<WireSubscription>(&listing)
			.await?
			.into_iter()
			.filter(|held| held.notification_url == url)
			.map(|held| held.id)
			.collect::<Vec<_>>()
			.xok()
	}

	/// Remove a subscription, one already gone being no fault.
	async fn unsubscribe(&self, id: &SmolStr) -> Result {
		let action = "remove webhook";
		let path = Self::path(action, SquareHook::SUBSCRIPTIONS, id)?;
		match self.read::<IgnoredAny>(action, Request::delete(path)).await {
			Err(err)
				if Self::refusal(&err) != Some(ApiFailureKind::NotFound) =>
			{
				Err(err)
			}
			_ => OK,
		}
	}
}

impl ProductProvider for SquareHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for SquareHook {
	fn resources(&self) -> Vec<SmolStr> {
		SquareResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	/// By [Verify and validate an event notification](https://developer.squareup.com/docs/webhooks/step3validate).
	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.secret(minted),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header("x-square-hmacsha256-signature"),
			// Square signs none
			timestamp: None,
			covers: vec![HookPiece::Url, HookPiece::Body],
		})
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.client.clone();
		Box::pin(async move {
			let event = serde_json::from_slice::<WireEvent>(&body)?;
			let nothing = || HookDelivery::Changes(Vec::new()).xok();
			let Some(resource) = SquareResource::of(&event.kind) else {
				return nothing();
			};
			// it says that the catalog changed, and not what of it
			if resource == SquareResource::Catalog {
				return HookDelivery::Wake.xok();
			}
			// an application is told of each seller that let it in
			let is_told = match event.location() {
				Some(location) => client.is_here(Some(&location)),
				None => event.merchant_id == client.seller().await?,
			};
			match is_told {
				true => {
					HookDelivery::Changes(vec![event.change(resource)]).xok()
				}
				false => nothing(),
			}
		})
	}

	/// [Subscribe](https://developer.squareup.com/reference/square/webhook-subscriptions-api/create-webhook-subscription)
	/// `url` and keep the key it is signed with. Any that were there before go
	/// last, so nothing is missed between.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		let secret = self.secret(minted);
		let kinds = SquareResource::ALL
			.iter()
			.filter(|resource| {
				self.watched
					.iter()
					.any(|watched| watched == resource.as_str())
			})
			.flat_map(|resource| resource.event_types())
			.copied()
			.collect::<Vec<_>>();
		Box::pin(async move {
			if kinds.is_empty() {
				bevybail!(
					"the tag watches nothing, so there is nothing to post"
				);
			}
			let url = url.to_string();
			let before = client.subscriptions_at(&url).await?;
			// 1. told of what this tag watches, as this version writes it
			let made = client
				.write::<WireOne<WireSubscription>>(
					"create webhook",
					Request::post(Self::SUBSCRIPTIONS),
					json!({ "subscription": {
						"name": "beet",
						"enabled": true,
						"event_types": kinds,
						"notification_url": url,
						"api_version": SquareAccount::VERSION,
					}}),
					&CallToken::mint(),
				)
				.await?
				.item;
			// 2. what it signs with, without which no delivery is taken
			let Some(signs_with) = made.signature_key else {
				client.unsubscribe(&made.id).await?;
				bevybail!("Square made a webhook and gave no signature key");
			};
			secret
				.store()
				.overwrite(
					secret.secret(),
					&signs_with,
					Some("what Square signs its webhook with"),
					Some(SecretRoll::Remint),
				)
				.await?;
			// 3. it stands until it is removed
			for id in before {
				client.unsubscribe(&id).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			for id in client.subscriptions_at(&url.to_string()).await? {
				client.unsubscribe(&id).await?;
			}
			OK
		})
	}
}
