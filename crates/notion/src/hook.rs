//! [`NotionHook`], what Notion posts as a page changes.
use crate::client::*;
use crate::feed::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// A [webhook](https://developers.notion.com/reference/webhooks) of the
/// connection, which wakes the feeds of the data sources watched: a delivery
/// says that a page changed and never to what.
pub(crate) struct NotionHook {
	pub client: NotionClient,
}

/// The one delivery before any other, by
/// [verifying a subscription](https://developers.notion.com/reference/webhooks#step-2-verifying-the-subscription).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verification {
	verification_token: String,
}

/// An [event](https://developers.notion.com/reference/webhooks-events-delivery).
#[derive(Deserialize)]
struct Delivery {
	/// The same however often it is sent.
	id: SmolStr,
	#[serde(rename = "type")]
	kind: SmolStr,
	entity: DeliveredEntity,
	#[serde(default)]
	data: DeliveredData,
}

#[derive(Deserialize)]
struct DeliveredEntity {
	id: SmolStr,
}

#[derive(Default, Deserialize)]
struct DeliveredData {
	#[serde(default)]
	parent: Option<DeliveredParent>,
}

#[derive(Deserialize)]
struct DeliveredParent {
	id: SmolStr,
	#[serde(default)]
	data_source_id: Option<SmolStr>,
}

/// Proves a delivery by the token of the one that came first, once whoever runs
/// this has registered it.
struct NotionKey {
	minted: StoredSecret,
}

impl NotionKey {
	fn named(minted: &StoredSecret, part: &str) -> StoredSecret {
		let name = format!("{}-{part}", minted.secret());
		StoredSecret::new(minted.store().clone(), SecretRef::new(name))
	}

	/// The token anybody may have sent, which proves nothing by itself.
	fn offered(minted: &StoredSecret) -> StoredSecret {
		Self::named(minted, "offered")
	}

	/// The token Notion took back.
	fn token(minted: &StoredSecret) -> StoredSecret {
		Self::named(minted, "token")
	}

	/// The value kept, one that says nothing being none.
	async fn kept(secret: &StoredSecret) -> Result<Option<SecretValue>> {
		secret
			.get()
			.await?
			.filter(|value| !value.expose().is_empty())
			.xok()
	}

	async fn keep(secret: &StoredSecret, token: &str) -> Result {
		let note = Some("the verification token of a Notion webhook");
		secret
			.store()
			.overwrite(secret.secret(), token, note, None)
			.await
	}

	fn verification(body: &Bytes) -> Option<String> {
		serde_json::from_slice::<Verification>(body)
			.ok()
			.map(|verification| verification.verification_token)
			.filter(|token| !token.is_empty())
	}
}

impl HookVerifier for NotionKey {
	/// `X-Notion-Signature`, over the body and no time.
	///
	/// The token comes before it and unsigned. The first is kept, and none
	/// after it: one that anybody else sent is refused by Notion as it is
	/// pasted there, before a delivery is ever proved by it.
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let token = Self::token(&self.minted);
		let offered = Self::offered(&self.minted);
		Box::pin(async move {
			let kept = Self::kept(&token).await?;
			if let Some(said) = Self::verification(&body) {
				let known = match kept {
					Some(kept) => Some(kept),
					None => Self::kept(&offered).await?,
				};
				return match known {
					Some(known) => known.expose() == said,
					None => {
						Self::keep(&offered, &said).await?;
						true
					}
				}
				.xok();
			}
			if kept.is_none() {
				return false.xok();
			}
			let trust = HookProof::Signed(HookSignature {
				secret: token,
				algorithm: HookAlgorithm::HmacSha256,
				encoding: HookEncoding::Hex,
				signature: HookField::part("x-notion-signature", "sha256"),
				timestamp: None,
				covers: vec![HookPiece::Body],
			})
			.check(&parts, &body, "", arrived)
			.await?;
			(trust == HookTrust::Proven).xok()
		})
	}
}

impl NotionHook {
	/// Where a connection's webhooks are made and ended.
	const CONSOLE: &'static str =
		"https://app.notion.com/developers/connections";

	fn watched(&self, id: &str) -> Option<&SmolStr> {
		self.client
			.sources
			.iter()
			.find(|source| NotionId::is_same(source, id))
	}
}

impl ProductProvider for NotionHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for NotionHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![NotionFeed::TASKS.into(), NotionFeed::ROWS.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(NotionKey { minted }))
	}

	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let read = || -> Result<HookDelivery> {
			if NotionKey::verification(&body).is_some() {
				return HookDelivery::Answer(Response::ok()).xok();
			}
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			let parent = delivery.data.parent;
			// 1. of which data source, a database not saying which of its own
			let source = parent
				.as_ref()
				.and_then(|parent| {
					self.watched(
						parent.data_source_id.as_ref().unwrap_or(&parent.id),
					)
				})
				.or_else(|| self.watched(&delivery.entity.id));
			let is_told =
				parent.is_none_or(|parent| parent.data_source_id.is_some());
			let Some(source) = source else {
				return match is_told {
					true => HookDelivery::Changes(default()),
					false => HookDelivery::Wake,
				}
				.xok();
			};
			// 2. a page gone is in no listing, so it is told of here
			if delivery.kind != "page.deleted" {
				return HookDelivery::Wake.xok();
			}
			let task = TaskRef::new(
				TaskBoardId::parse(source)?,
				TaskId::parse(&NotionId::check("page", &delivery.entity.id)?)?,
			)?;
			HookDelivery::Changes(vec![
				Change {
					id: delivery.id.clone(),
					resource: NotionFeed::TASKS.into(),
					event: ChangeEvent::Removed {
						item: task.to_string().into(),
					},
					body: None,
				},
				Change::changed(NotionFeed::ROWS, source.clone(), delivery.id),
			])
			.xok()
		};
		let delivery = read();
		Box::pin(async move { delivery })
	}

	/// Made by hand, no call doing so.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let token = NotionKey::token(&minted);
		let offered = NotionKey::offered(&minted);
		Box::pin(async move {
			if NotionKey::kept(&token).await?.is_some() {
				// it lapses never
				return None.xok();
			}
			if let Some(said) = NotionKey::kept(&offered).await? {
				NotionKey::keep(&token, said.expose()).await?;
				return None.xok();
			}
			bevybail!(
				"Notion takes a webhook only from its own page: under Webhooks \
				 of the connection at {}, subscribe `{url}` to the page events. \
				 Notion then posts a token here, kept as the secret `{}`: paste \
				 it into that page, and once Notion takes it register again",
				Self::CONSOLE,
				offered.secret()
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"Notion ends a webhook only from its own page: delete `{url}` \
				 under Webhooks of the connection at {}",
				Self::CONSOLE
			)
		})
	}
}
