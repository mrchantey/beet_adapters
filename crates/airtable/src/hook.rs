//! [`AirtableHook`], what Airtable posts as something in a base changes.
use crate::base::*;
use crate::feed::*;
use crate::types::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// A webhook that wakes the feed, a delivery saying only that something
/// changed.
#[derive(Clone)]
pub(crate) struct AirtableHook {
	pub base: AirtableBase,
}

/// Proves a delivery by the key of the webhook it names, Airtable making one
/// for each.
struct WebhookKeys {
	/// The secret each key is named after.
	minted: StoredSecret,
}

impl WebhookKeys {
	const HEADER: &'static str = "x-airtable-content-mac";
	const PREFIX: &'static str = "hmac-sha256=";

	/// Where the key of `webhook` is kept.
	fn key(minted: &StoredSecret, webhook: &str) -> StoredSecret {
		let name = format!("{}-{webhook}", minted.secret());
		StoredSecret::new(minted.store().clone(), SecretRef::new(name))
	}
}

impl HookVerifier for WebhookKeys {
	/// Over the body, and no time apart from it.
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		_arrived: Timestamp,
	) -> Reply<bool> {
		let minted = self.minted.clone();
		Box::pin(async move {
			let signature = parts
				.headers
				.first_raw(Self::HEADER)
				.and_then(|header| header.strip_prefix(Self::PREFIX))
				.and_then(|hex| digest_ext::from_hex(hex).ok());
			let named = serde_json::from_slice::<Json>(&body).ok();
			let webhook = named
				.as_ref()
				.and_then(|named| named["webhook"]["id"].as_str())
				.filter(|id| WireId::is_of(WireId::WEBHOOK, id));
			let (Some(signature), Some(webhook)) = (signature, webhook) else {
				return false.xok();
			};
			let Some(key) = Self::key(&minted, webhook).get().await? else {
				return false.xok();
			};
			// anybody could sign with no key at all
			let key = STANDARD.decode(key.expose().trim()).unwrap_or_default();
			(!key.is_empty() && HmacSha256::verify(&key, &body, &signature))
				.xok()
		})
	}
}

impl AirtableHook {
	fn expiry(time: Option<SmolStr>) -> Option<Timestamp> {
		time.and_then(|time| Timestamp::parse_rfc3339(&time))
	}

	/// The webhooks that post to `url`.
	async fn at(&self, url: &str) -> Result<Vec<WireWebhook>> {
		let mut webhooks = AirtableChanges::webhooks(&self.base).await?;
		webhooks
			.retain(|webhook| webhook.notification_url.as_deref() == Some(url));
		webhooks.xok()
	}
}

impl ProductProvider for AirtableHook {
	fn id(&self) -> &'static str { self.base.id() }
	fn describe(&self) -> String { self.base.describe() }
}

impl ChangeHook for AirtableHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![AirtableChanges::RESOURCE.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(WebhookKeys { minted }))
	}

	fn read(&self, _: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async { HookDelivery::Wake.xok() })
	}

	/// The one there is given another week, where its key is held, else a new
	/// one in its place.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let (base, url) = (&this.base, url.to_string());
			let held = this.at(&url).await?;
			// 1. another week
			if let [webhook] = held.as_slice()
				&& webhook.is_hook_enabled
				&& webhook.are_notifications_enabled
				&& WebhookKeys::key(&minted, &webhook.id)
					.get()
					.await?
					.is_some()
			{
				let path = AirtableChanges::path(
					base,
					&format!("/{}/refresh", webhook.id),
				)
				.await?;
				let answer = base
					.api
					.send("renew webhook", Request::post(path), Resend::Safe)
					.await?
					.json::<WireRefreshed>()?;
				return Self::expiry(answer.expiration_time).xok();
			}
			// 2. or another
			for webhook in held {
				AirtableChanges::remove(base, &webhook.id).await?;
				let key = WebhookKeys::key(&minted, &webhook.id);
				key.store().delete(&[key.secret().clone()]).await?;
			}
			let path = AirtableChanges::path(base, "").await?;
			let request = Request::post(path).with_json_body(&json!({
				"notificationUrl": url,
				"specification": AirtableChanges::specification(),
			}))?;
			let made = base
				.api
				.send("add webhook", request, Resend::Once {
					look: "register it again, which replaces it",
				})
				.await?
				.json::<WireNewWebhook>()?;
			let key = WebhookKeys::key(&minted, &made.id);
			key.store()
				.overwrite(
					key.secret(),
					&made.mac_secret_base64,
					Some("signs what Airtable posts of one base"),
					None,
				)
				.await?;
			Self::expiry(made.expiration_time).xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			for webhook in this.at(&url.to_string()).await? {
				AirtableChanges::remove(&this.base, &webhook.id).await?;
			}
			OK
		})
	}
}
