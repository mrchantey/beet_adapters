//! [`ShopifyHook`], what Shopify posts as something happens.
use crate::documents;
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feeds, which read what a delivery only names. One of something
/// removed is told by the hook itself, no list holding it.
pub(crate) struct ShopifyHook {
	pub client: ShopifyClient,
	/// The shop's host, ie `wren-hill.myshopify.com`.
	pub host: String,
	/// What the product watches, which is all a shop is asked to tell.
	pub watched: Vec<SmolStr>,
}

/// One [topic](https://shopify.dev/docs/api/webhooks/2026-10), and the fields
/// of it worth sending: none a person's own, and enough that two in a row
/// differ, Shopify sending the first alone of those that do not.
struct ShopifyTopic {
	name: &'static str,
	fields: &'static [&'static str],
}

const CHANGED: &[&str] = &["id", "updated_at"];
const NAMED: &[&str] = &["id"];

/// The topics that change `resource`.
fn topics(resource: ShopifyResource) -> Vec<ShopifyTopic> {
	let topics: &[(&'static str, &'static [&'static str])] = match resource {
		ShopifyResource::Catalog => &[
			("PRODUCTS_CREATE", CHANGED),
			("PRODUCTS_UPDATE", CHANGED),
			("PRODUCTS_DELETE", NAMED),
		],
		ShopifyResource::Orders => {
			&[("ORDERS_CREATE", CHANGED), ("ORDERS_UPDATED", CHANGED)]
		}
		ShopifyResource::Payments => &[
			("ORDER_TRANSACTIONS_CREATE", NAMED),
			("REFUNDS_CREATE", NAMED),
		],
		ShopifyResource::Contacts => &[
			("CUSTOMERS_CREATE", CHANGED),
			("CUSTOMERS_UPDATE", CHANGED),
			("CUSTOMERS_DELETE", NAMED),
		],
		ShopifyResource::Subscriptions => &[
			("CUSTOMERS_CREATE", CHANGED),
			("CUSTOMERS_EMAIL_MARKETING_CONSENT_UPDATE", &[
				"customer_id",
				"email_marketing_consent.consent_updated_at",
			]),
		],
	};
	topics
		.iter()
		.map(|(name, fields)| ShopifyTopic { name, fields })
		.collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireWebhooks {
	webhook_subscriptions: Connection<WireWebhook>,
}

#[derive(Deserialize)]
struct WireWebhook {
	id: SmolStr,
	topic: SmolStr,
	uri: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireWebhookCreate {
	webhook_subscription_create: WireWebhookErrors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireWebhookDelete {
	webhook_subscription_delete: WireWebhookErrors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireWebhookErrors {
	user_errors: Vec<WireUserError>,
}

/// The part of a delivery read here.
#[derive(Deserialize)]
struct WireDelivery {
	id: u64,
}

impl ShopifyClient {
	/// Every subscription that posts to `uri`.
	async fn webhooks_at(&self, uri: &str) -> Result<Vec<WireWebhook>> {
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let answer = self
				.graph
				.read::<WireWebhooks>(
					documents::LIST_WEBHOOKS,
					value!({
						"uri": uri,
						"after": PageInfo::after(page.as_ref()),
					}),
				)
				.await?
				.webhook_subscriptions;
			// whatever the filter lets through, another machine's is its own
			found.extend(
				answer.nodes.into_iter().filter(|hook| hook.uri == uri),
			);
			page = answer.page_info.next();
			if page.is_none() {
				return found.xok();
			}
		}
	}

	/// Remove a subscription, one already gone being no fault.
	async fn remove_webhook(&self, id: &str) -> Result {
		let answer = self
			.graph
			.write::<WireWebhookDelete>(
				documents::DELETE_WEBHOOK,
				value!({ "id": id }),
				Resend::Safe,
			)
			.await?
			.webhook_subscription_delete;
		match WireUserError::failure(answer.user_errors) {
			Some(failure) if failure.kind != ApiFailureKind::NotFound => {
				Err(self.graph.error(documents::DELETE_WEBHOOK, failure))
			}
			_ => OK,
		}
	}

	async fn create_webhook(&self, uri: &str, topic: &ShopifyTopic) -> Result {
		let answer = self
			.graph
			.write::<WireWebhookCreate>(
				documents::CREATE_WEBHOOK,
				value!({
					"topic": topic.name,
					"webhook": {
						"uri": uri,
						"format": "JSON",
						"includeFields": Value::new_list(topic.fields.iter().copied()),
					},
				}),
				// a second of one topic and address is refused as taken
				Resend::Safe,
			)
			.await?
			.webhook_subscription_create;
		let is_there = answer
			.user_errors
			.iter()
			.any(|error| error.message.contains("already been taken"));
		match WireUserError::failure(answer.user_errors) {
			Some(failure) if !is_there => {
				Err(self.graph.error(documents::CREATE_WEBHOOK, failure))
			}
			_ => OK,
		}
	}
}

impl ProductProvider for ShopifyHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for ShopifyHook {
	fn resources(&self) -> Vec<SmolStr> {
		ShopifyResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	/// By [Verify deliveries](https://shopify.dev/docs/apps/build/webhooks/verify-deliveries),
	/// the app's client secret signing the body alone.
	fn proof(&self, _: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.client.account.secret().clone(),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header("x-shopify-hmac-sha256"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let host = self.host.clone();
		Box::pin(async move {
			// 1. every shop of the app is posted under its one secret
			let is_ours = parts
				.headers
				.first_raw("x-shopify-shop-domain")
				.is_some_and(|shop| shop.eq_ignore_ascii_case(&host));
			if !is_ours {
				return HookDelivery::Changes(Vec::new()).xok();
			}
			// 2. something gone, which no list will tell
			let resource = match parts.headers.first_raw("x-shopify-topic") {
				Some("products/delete") => ShopifyResource::Catalog,
				Some("customers/delete") => ShopifyResource::Contacts,
				_ => return HookDelivery::Wake.xok(),
			};
			let item = serde_json::from_slice::<WireDelivery>(&body)?.id;
			HookDelivery::Changes(vec![Change {
				id: format!("{item}@removed").into(),
				resource: resource.as_str().into(),
				event: ChangeEvent::Removed {
					item: item.to_string().into(),
				},
				body: None,
			}])
			.xok()
		})
	}

	/// Subscribe to each topic of what is watched, one that is there already
	/// kept and any other at this address removed.
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		let mut wanted = Vec::<ShopifyTopic>::new();
		for topic in ShopifyResource::ALL
			.into_iter()
			.filter(|resource| {
				self.watched.iter().any(|watch| watch == resource.as_str())
			})
			.flat_map(topics)
		{
			// one of two resources is subscribed to once
			if wanted.iter().all(|other| other.name != topic.name) {
				wanted.push(topic);
			}
		}
		Box::pin(async move {
			let uri = url.to_string();
			let held = client.webhooks_at(&uri).await?;
			for topic in &wanted {
				if held.iter().all(|hook| hook.topic != topic.name) {
					client.create_webhook(&uri, topic).await?;
				}
			}
			for hook in held {
				if wanted.iter().all(|topic| hook.topic != topic.name) {
					client.remove_webhook(&hook.id).await?;
				}
			}
			// it stands until it is removed, or refuses deliveries for hours
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			for hook in client.webhooks_at(&url.to_string()).await? {
				client.remove_webhook(&hook.id).await?;
			}
			OK
		})
	}
}
