//! [`WebflowHook`], what Webflow posts as an article changes or a form is
//! submitted, by
//! [Working with Webhooks](https://developers.webflow.com/data/docs/working-with-webhooks).
use crate::client::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Lands each change as it is told. Webflow has a webhook for each kind of
/// event, and signs each by a key of its own.
pub(crate) struct WebflowHook {
	pub client: WebflowClient,
	/// The resources the tag watches, no other being worth a webhook.
	pub watch: Vec<SmolStr>,
}

/// Proves a delivery by the key of the webhook for the event it names, no
/// delivery naming its webhook.
struct WebhookKeys {
	/// The secret each key is named after.
	minted: StoredSecret,
}

impl WebhookKeys {
	const SIGNATURE: &'static str = "x-webflow-signature";
	/// In milliseconds.
	const TIME: &'static str = "x-webflow-timestamp";

	/// Where the key of the webhook for `trigger` is kept.
	fn key(minted: &StoredSecret, trigger: &str) -> StoredSecret {
		let name = format!("{}-{trigger}", minted.secret());
		StoredSecret::new(minted.store().clone(), SecretRef::new(name))
	}

	fn time(parts: &RequestParts) -> Option<Timestamp> {
		parts
			.headers
			.first_raw(Self::TIME)?
			.trim()
			.parse::<i64>()
			.ok()
			.map(Timestamp::from_millis)
	}
}

impl HookVerifier for WebhookKeys {
	/// Over the time and the body, a colon between.
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let minted = self.minted.clone();
		Box::pin(async move {
			// 1. what it says of itself
			let signature = parts
				.headers
				.first_raw(Self::SIGNATURE)
				.and_then(|hex| digest_ext::from_hex(hex.trim()).ok());
			let trigger = serde_json::from_slice::<WireDelivery>(&body)
				.ok()
				.and_then(|delivery| {
					WebflowHook::TRIGGERS
						.into_iter()
						.map(|(_, trigger)| trigger)
						.find(|trigger| *trigger == delivery.trigger_type)
				});
			let (Some(signature), Some(trigger), Some(time)) =
				(signature, trigger, Self::time(&parts))
			else {
				return false.xok();
			};
			let age = arrived.millis().abs_diff(time.millis());
			if u128::from(age) > HookTime::WITHIN.as_millis() {
				return false.xok();
			}
			// 2. what its key says of it
			let Some(key) = Self::key(&minted, trigger).get().await? else {
				return false.xok();
			};
			let key = key.expose().trim().as_bytes();
			let time = parts
				.headers
				.first_raw(Self::TIME)
				.unwrap_or_default()
				.trim();
			let signed = [time.as_bytes(), b":", &body].concat();
			// anybody could sign with no key at all
			(!key.is_empty() && HmacSha256::verify(key, &signed, &signature))
				.xok()
		})
	}
}

impl WebflowHook {
	/// What becomes of each resource, by the event telling it.
	const TRIGGERS: [(&'static str, &'static str); 6] = [
		(WebflowClient::RESPONSES, "form_submission"),
		(WebflowClient::ARTICLES, "collection_item_created"),
		(WebflowClient::ARTICLES, "collection_item_changed"),
		(WebflowClient::ARTICLES, "collection_item_published"),
		(WebflowClient::ARTICLES, Self::UNPUBLISHED),
		(WebflowClient::ARTICLES, Self::DELETED),
	];
	const UNPUBLISHED: &'static str = "collection_item_unpublished";
	const DELETED: &'static str = "collection_item_deleted";

	/// A submission, none where its form is not watched.
	fn response(&self, delivery: WireDelivery) -> Result<Option<Change>> {
		let told =
			serde_json::from_value::<WireToldSubmission>(delivery.payload)?;
		let forms = &self.client.forms;
		let is_watched = forms.is_empty()
			|| forms.iter().any(|form| form.as_str() == told.form_id);
		is_watched
			.then(|| {
				Change::changed(
					WebflowClient::RESPONSES,
					WebflowClient::response_item(&told.form_id, &told.id),
					told.submitted_at.0.millis(),
				)
			})
			.xok()
	}
}

impl ProductProvider for WebflowHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for WebflowHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![
			WebflowClient::ARTICLES.into(),
			WebflowClient::RESPONSES.into(),
		]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(WebhookKeys { minted }))
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let this = Self {
			client: self.client.clone(),
			watch: self.watch.clone(),
		};
		Box::pin(async move {
			const ARTICLES: &str = WebflowClient::ARTICLES;
			let delivery = serde_json::from_slice::<WireDelivery>(&body)?;
			let trigger = delivery.trigger_type.clone();
			let resource = Self::TRIGGERS
				.into_iter()
				.find(|(_, known)| *known == trigger)
				.map(|(resource, _)| resource)
				.filter(|resource| {
					this.watch.iter().any(|name| name == resource)
				});
			let change = match resource {
				None => None,
				Some(WebflowClient::RESPONSES) => this.response(delivery)?,
				Some(_) => {
					let told = serde_json::from_value::<WireToldItem>(
						delivery.payload,
					)?;
					let blog = this.client.blog().await?;
					match &told.id {
						_ if told.collection_id != blog.collection.id => None,
						// it does not say which, so the listing is asked
						None => return HookDelivery::Wake.xok(),
						Some(item) => {
							// one that stops being there says nothing of when
							let sent = WebhookKeys::time(&parts)
								.unwrap_or_else(Timestamp::now)
								.millis();
							Some(match trigger.as_str() {
								Self::DELETED => Change {
									id: format!("{item}@{sent}-removed")
										.into(),
									resource: ARTICLES.into(),
									event: ChangeEvent::Removed {
										item: item.clone(),
									},
									body: None,
								},
								Self::UNPUBLISHED => Change::changed(
									ARTICLES,
									item.clone(),
									sent,
								),
								_ => Change::changed(
									ARTICLES,
									item.clone(),
									told.changed().map_or(sent, |time| {
										time.millis()
									}),
								),
							})
						}
					}
				}
			};
			HookDelivery::Changes(change.into_iter().collect()).xok()
		})
	}

	/// One for each event, each in the place of any there was, since a key is
	/// told once and no reply of Webflow's says that it has given up on one.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (client, watch) = (self.client.clone(), self.watch.clone());
		Box::pin(async move {
			client.remove_webhooks(&url).await?;
			let path = client.site_path(&["webhooks"]).await?;
			for (_, trigger) in
				Self::TRIGGERS.into_iter().filter(|(resource, _)| {
					watch.iter().any(|name| name == resource)
				}) {
				let request =
					Request::post(path.clone()).with_json_body(&json!({
						"triggerType": trigger,
						"url": url.to_string(),
					}))?;
				let made = client
					.api
					.send("add webhook", request, Resend::Once {
						look: "register it again, which replaces it",
					})
					.await?
					.json::<WireWebhook>()?;
				let Some(value) = made.secret_key.filter(|key| !key.is_empty())
				else {
					client.remove_webhooks(&url).await?;
					bevybail!(
						"Webflow gave no key to prove its webhook by, which it \
						 gives a site token made in the site's settings: sign \
						 in with one"
					);
				};
				let key = WebhookKeys::key(&minted, trigger);
				key.store()
					.overwrite(
						key.secret(),
						&value,
						Some("signs what Webflow posts of one kind of event"),
						None,
					)
					.await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move { client.remove_webhooks(&url).await })
	}
}

impl WebflowClient {
	/// Remove every webhook of the site's that posts to `url`.
	async fn remove_webhooks(&self, url: &Url) -> Result {
		let request = Request::get(self.site_path(&["webhooks"]).await?);
		let webhooks = self
			.api
			.send("list webhooks", request, Resend::Safe)
			.await?
			.json::<WireWebhooks>()?
			.webhooks;
		let url = url.to_string();
		for webhook in webhooks.iter().filter(|webhook| {
			webhook.url == url
				&& WebflowHook::TRIGGERS
					.iter()
					.any(|(_, trigger)| *trigger == webhook.trigger_type)
		}) {
			let path = Url::coerce("webhooks").push(webhook.id.as_str());
			let answer = self
				.api
				.send("remove webhook", Request::delete(path), Resend::Safe)
				.await;
			// one gone already is as asked
			Self::found(answer)?;
		}
		OK
	}
}
