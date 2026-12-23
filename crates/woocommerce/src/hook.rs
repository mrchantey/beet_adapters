//! [`WooCommerceHook`], what a shop posts as something happens, by
//! [webhooks](https://developer.woocommerce.com/docs/apis/rest-api/v3/webhooks).
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Tells each change as its feed would, the whole of what changed being
/// posted, and what is gone, which no list holds.
pub(crate) struct WooCommerceHook {
	pub shop: WooCommerceShop,
	/// What the product watches, which is all a shop is asked to tell.
	pub watched: Vec<SmolStr>,
}

#[derive(Deserialize)]
struct WireWebhook {
	id: u64,
	topic: SmolStr,
	delivery_url: String,
}

/// The part of a delivery read here, all but its id left out once it is gone.
#[derive(Deserialize)]
struct WireDelivery {
	id: u64,
	/// `variation` for one a product has.
	#[serde(default)]
	r#type: SmolStr,
	/// The product a variation is of.
	#[serde(default)]
	parent_id: u64,
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	total: Option<Decimal>,
	#[serde(default)]
	date_created_gmt: Option<WireTime>,
	#[serde(default)]
	date_modified_gmt: Option<WireTime>,
}

/// Proves a delivery by the secret its webhook was given, and lets by the ping
/// a shop sends as one is made, which nothing signs and nothing is done for.
struct WooCommerceProof {
	secret: StoredSecret,
}

impl WooCommerceProof {
	const SIGNATURE: &'static str = "x-wc-webhook-signature";

	/// Whether it is what
	/// [`WC_Webhook::deliver_ping`](https://woocommerce.github.io/code-reference/classes/WC-Webhook.html)
	/// posts, `webhook_id=142` and no more.
	fn is_ping(parts: &RequestParts, body: &[u8]) -> bool {
		parts.headers.first_raw(Self::SIGNATURE).is_none()
			&& body.strip_prefix(b"webhook_id=").is_some_and(|id| {
				!id.is_empty() && id.iter().all(u8::is_ascii_digit)
			})
	}
}

impl HookVerifier for WooCommerceProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let proof = HookProof::Signed(HookSignature {
			secret: self.secret.clone(),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header(Self::SIGNATURE),
			timestamp: None,
			covers: vec![HookPiece::Body],
		});
		Box::pin(async move {
			if Self::is_ping(&parts, &body) {
				return true.xok();
			}
			let trust = proof.check(&parts, &body, "", arrived).await?;
			(trust == HookTrust::Proven).xok()
		})
	}
}

impl WooCommerceResource {
	/// What a shop calls it, before the event of a topic.
	fn topic(self) -> &'static str {
		match self {
			Self::Catalog => "product",
			Self::Orders | Self::Payments => "order",
			Self::Contacts => "customer",
		}
	}
}

impl WooCommerceHook {
	const EVENTS: [&'static str; 3] = ["created", "updated", "deleted"];

	/// The topics of what is watched, each once.
	fn topics(&self) -> Vec<String> {
		let mut topics = Vec::new();
		for topic in WooCommerceResource::ALL
			.into_iter()
			.filter(|resource| {
				self.watched.iter().any(|watch| watch == resource.as_str())
			})
			.flat_map(|resource| {
				Self::EVENTS
					.map(|event| format!("{}.{event}", resource.topic()))
			}) {
			if !topics.contains(&topic) {
				topics.push(topic);
			}
		}
		topics
	}

	/// What `delivery` says of `resource`, `None` where it says nothing.
	fn change(
		resource: WooCommerceResource,
		is_gone: bool,
		delivery: &WireDelivery,
	) -> Option<Change> {
		if is_gone {
			return Change {
				id: format!("{}@removed", delivery.id).into(),
				resource: resource.as_str().into(),
				event: ChangeEvent::Removed {
					item: delivery.id.to_string().into(),
				},
				body: None,
			}
			.xsome();
		}
		if resource == WooCommerceResource::Payments
			&& !delivery.total.is_some_and(|total| {
				crate::orders::WireOrder::is_owed(&delivery.status, total)
			}) {
			return None;
		}
		let item = match delivery.r#type == "variation" {
			true => delivery.parent_id,
			false => delivery.id,
		};
		let changed = delivery
			.date_modified_gmt
			.or(delivery.date_created_gmt)
			.map(|time| time.0.millis())
			.unwrap_or_default();
		Change::changed(resource.as_str(), item.to_string(), changed).xsome()
	}

	/// The webhooks that post to `url`.
	async fn webhooks_at(
		shop: &WooCommerceShop,
		url: &str,
	) -> Result<Vec<WireWebhook>> {
		shop.every::<WireWebhook>("list webhooks", || {
			Request::get("webhooks")
				.with_param("_fields", "id,topic,delivery_url")
		})
		.await?
		.into_iter()
		// another machine's is its own
		.filter(|hook| hook.delivery_url == url)
		.collect::<Vec<_>>()
		.xok()
	}

	/// Remove a webhook, one already gone being no fault.
	async fn remove(shop: &WooCommerceShop, id: u64) -> Result {
		let request = Request::delete(format!("webhooks/{id}"))
			.with_param("force", "true");
		match shop.api.send("remove webhook", request, Resend::Safe).await {
			Err(err)
				if WooCommerceShop::refusal(&err).is_some_and(|failure| {
					failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				OK
			}
			answer => answer.map(|_| ()),
		}
	}
}

impl ProductProvider for WooCommerceHook {
	fn id(&self) -> &'static str { self.shop.id() }
	fn describe(&self) -> String { self.shop.describe() }
}

impl ChangeHook for WooCommerceHook {
	fn resources(&self) -> Vec<SmolStr> {
		WooCommerceResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(WooCommerceProof { secret: minted }))
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			if WooCommerceProof::is_ping(&parts, &body) {
				return HookDelivery::Answer(Response::ok()).xok();
			}
			let topic =
				parts.headers.first_raw("x-wc-webhook-topic").unwrap_or("");
			let (named, event) = topic.split_once('.').unwrap_or((topic, ""));
			let delivery = serde_json::from_slice::<WireDelivery>(&body)?;
			WooCommerceResource::ALL
				.into_iter()
				.filter(|resource| resource.topic() == named)
				.filter_map(|resource| {
					Self::change(resource, event == "deleted", &delivery)
				})
				.collect::<Vec<_>>()
				.xmap(HookDelivery::Changes)
				.xok()
		})
	}

	/// One webhook for each topic of what is watched. One that is there is
	/// given its secret again and turned on, a shop turning off one that could
	/// not be delivered some times in a row, and any other here is removed.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (shop, topics) = (self.shop.clone(), self.topics());
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			let url = url.to_string();
			let mut held = Self::webhooks_at(&shop, &url).await?;
			for topic in topics {
				let index = held.iter().position(|hook| hook.topic == topic);
				match index.map(|index| held.remove(index)) {
					Some(hook) => {
						let request =
							Request::put(format!("webhooks/{}", hook.id))
								.with_json_body(&json!({
									"status": "active",
									"secret": secret.expose(),
								}))?;
						shop.api
							.send("renew webhook", request, Resend::Safe)
							.await?;
					}
					None => {
						let request = Request::post("webhooks")
							.with_json_body(&json!({
								"name": format!("Beet, {topic}"),
								"topic": topic,
								"delivery_url": url,
								"secret": secret.expose(),
							}))?;
						shop.api
							.send("add webhook", request, Resend::Once {
								look: "register it again, which keeps the one \
								       there is",
							})
							.await?;
					}
				}
			}
			for hook in held {
				Self::remove(&shop, hook.id).await?;
			}
			// it stands until it is removed or turned off
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let shop = self.shop.clone();
		Box::pin(async move {
			for hook in Self::webhooks_at(&shop, &url.to_string()).await? {
				Self::remove(&shop, hook.id).await?;
			}
			OK
		})
	}
}
