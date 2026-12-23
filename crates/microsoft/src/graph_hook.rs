//! [`GraphHook`], what Microsoft Graph posts when something changes.
use crate::graph::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Wakes a product's feeds, by a subscription for each thing it watches
/// ([Webhook delivery](https://learn.microsoft.com/en-us/graph/change-notifications-delivery-webhooks)).
pub(crate) struct GraphHook {
	pub api: GraphApi,
	/// The product, ie `outlook`.
	pub product: &'static str,
	/// The feed's word for all of it, ie `mail`.
	pub resource: &'static str,
	/// What is subscribed to, ie `me/mailFolders('inbox')/messages`.
	pub watched: Vec<String>,
	/// `created`, `updated` and `deleted`, joined by commas.
	pub change_type: &'static str,
	/// How long Graph lets a subscription to it stand.
	pub longest: Duration,
}

/// A subscription as
/// [the resource](https://learn.microsoft.com/en-us/graph/api/resources/subscription)
/// has it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphSubscription {
	id: SmolStr,
	notification_url: Option<SmolStr>,
	expiration_date_time: Option<SmolStr>,
}

impl GraphHook {
	/// Ends every subscription that posts to `url`.
	async fn end(api: &GraphApi, url: &Url) -> Result {
		let url = url.to_string();
		let known = api
			.all::<GraphSubscription>(
				"list subscriptions",
				Request::get("subscriptions"),
			)
			.await?;
		for subscription in known {
			if subscription.notification_url.as_deref() == Some(url.as_str()) {
				let path =
					Url::coerce("subscriptions").push(subscription.id.clone());
				// one that lapsed meanwhile is ended too
				GraphApi::found(
					api.ask("end subscription", Request::delete(path)).await,
				)?;
			}
		}
		OK
	}
}

impl ProductProvider for GraphHook {
	fn id(&self) -> &'static str { self.product }
	fn describe(&self) -> String { format!("{} hook", self.product) }
}

impl ChangeHook for GraphHook {
	fn resources(&self) -> Vec<SmolStr> { vec![self.resource.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(GraphProof { minted }))
	}

	/// The token proving an address, else only that something changed.
	fn read(&self, parts: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			match parts.get_param(GraphProof::HANDSHAKE) {
				Some(token) => {
					HookDelivery::Answer(Response::ok_text(token.to_string()))
				}
				None => HookDelivery::Wake,
			}
			.xok()
		})
	}

	/// Those of this address are ended and made anew, so each always holds the
	/// secret now kept, and the feeds poll whatever comes between
	/// ([Create subscription](https://learn.microsoft.com/en-us/graph/api/subscription-post-subscriptions)).
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let api = self.api.clone();
		let watched = self.watched.clone();
		let until = Timestamp::now() + self.longest;
		let change_type = self.change_type;
		Box::pin(async move {
			let secret = GraphProof { minted }.secret().await?;
			Self::end(&api, &url).await?;
			let mut lapses = until;
			for resource in watched {
				let request = Request::post("subscriptions").with_json_body(
					&serde_json::json!({
						"changeType": change_type,
						"notificationUrl": url.to_string(),
						"resource": resource,
						"expirationDateTime": until.format_iso8601_secs(),
						"clientState": secret.expose(),
					}),
				)?;
				let made = api
					.act::<GraphSubscription>(
						"create subscription",
						request,
						"register it again, which ends any there is",
					)
					.await;
				match made {
					Ok(made) => {
						lapses = made
							.expiration_date_time
							.and_then(|time| Timestamp::parse_rfc3339(&time))
							.map_or(lapses, |made| made.min(lapses));
					}
					// all of them or none
					Err(err) => {
						if let Err(err) = Self::end(&api, &url).await {
							warn!("a subscription was left behind: {err}");
						}
						return Err(err);
					}
				}
			}
			Some(lapses).xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let api = self.api.clone();
		Box::pin(async move { Self::end(&api, &url).await })
	}
}

/// That a delivery is Graph's: it says back the `clientState` a subscription
/// was made with, in its body and not signed. One proving an address holds
/// none, and is answered whoever sent it.
struct GraphProof {
	minted: StoredSecret,
}

/// A delivery's body.
#[derive(Deserialize)]
struct GraphNotices {
	value: Vec<GraphNotice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphNotice {
	client_state: Option<SmolStr>,
}

impl GraphProof {
	/// The param of a delivery that proves an address.
	const HANDSHAKE: &'static str = "validationToken";

	async fn secret(&self) -> Result<SecretValue> {
		self.minted
			.get()
			.await?
			.filter(|secret| !secret.expose().is_empty())
			.ok_or_else(|| {
				bevyhow!(
					"no secret at {}, so no webhook can be proven",
					self.minted.describe()
				)
			})
	}
}

impl HookVerifier for GraphProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		_: Timestamp,
	) -> Reply<bool> {
		let this = Self {
			minted: self.minted.clone(),
		};
		Box::pin(async move {
			// Graph's own never holds markup, which another's might
			if let Some(token) = parts.get_param(Self::HANDSHAKE) {
				return (!token.contains(['<', '>'])).xok();
			}
			let Ok(GraphNotices { value }) = serde_json::from_slice(&body)
			else {
				return false.xok();
			};
			let secret = this.secret().await?;
			let is_known = |notice: &GraphNotice| {
				notice.client_state.as_ref().is_some_and(|state| {
					digest_ext::constant_time_eq(
						state.as_bytes(),
						secret.expose().as_bytes(),
					)
				})
			};
			(!value.is_empty() && value.iter().all(is_known)).xok()
		})
	}
}
