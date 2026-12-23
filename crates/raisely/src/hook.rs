//! [`RaiselyHook`], what Raisely posts as a donation changes, by its
//! [webhooks](https://developers.raisely.com/docs/about-webhooks).
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Reads the donation a delivery is about and tells it as its feed would, a
/// delivery not saying when it was last changed.
pub(crate) struct RaiselyHook {
	pub client: RaiselyClient,
	/// The secret of a webhook added by hand, which the account names.
	pub declared: Option<StoredSecret>,
}

/// Proves a delivery by the secret it holds.
struct RaiselyProof(StoredSecret);

/// What a delivery holds, its secret beside what happened.
#[derive(Deserialize)]
struct Delivery<T> {
	#[serde(default)]
	secret: String,
	data: T,
}

#[derive(Deserialize)]
struct DeliveredEvent {
	r#type: SmolStr,
	data: DeliveredRecord,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveredRecord {
	/// Absent of an event of no one record, ie `user.accessTokenExchanged`.
	#[serde(default)]
	uuid: Option<SmolStr>,
	#[serde(default)]
	campaign_uuid: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireWebhook {
	uuid: SmolStr,
	url: String,
}

impl RaiselyHook {
	/// The [events](https://developers.raisely.com/reference/postwebhooks) that
	/// change a donation.
	pub const EVENTS: [&'static str; 6] = [
		"donation.created",
		"donation.succeeded",
		"donation.updated",
		"donation.refunded",
		"donation.deleted",
		"donation.achDisputed",
	];

	fn secret(&self, minted: StoredSecret) -> StoredSecret {
		self.declared.clone().unwrap_or(minted)
	}
}

impl HookVerifier for RaiselyProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		_: Timestamp,
	) -> Reply<bool> {
		let stored = self.0.clone();
		Box::pin(async move {
			let secret = stored
				.get()
				.await?
				.filter(|secret| !secret.expose().is_empty())
				.ok_or_else(|| {
					bevyhow!(
						"no secret at {}, so no webhook can be proven",
						stored.describe()
					)
				})?;
			let said = match body.is_empty() {
				// the blank one that tries an address holds it in a header
				true => parts
					.headers
					.first_raw("authorization")
					.and_then(|header| header.strip_prefix("Bearer"))
					.map(|secret| secret.trim().to_string()),
				false => serde_json::from_slice::<
					Delivery<serde::de::IgnoredAny>,
				>(&body)
				.ok()
				.map(|delivery| delivery.secret),
			};
			said.is_some_and(|said| {
				digest_ext::constant_time_eq(
					said.as_bytes(),
					secret.expose().as_bytes(),
				)
			})
			.xok()
		})
	}
}

impl RaiselyClient {
	/// Every webhook of the campaign's at `url`.
	async fn webhooks_at(&self, url: &Url) -> Result<Vec<SmolStr>> {
		let url = url.to_string();
		let mut found = Vec::new();
		let mut seen = 0;
		loop {
			let request = Request::get("webhooks")
				.with_param("campaign", &self.campaign)
				.with_param("offset", &seen.to_string());
			let WirePage { data, pagination } = self
				.read::<WirePage<WireWebhook>>("list webhooks", request)
				.await?;
			let is_last = data.is_empty();
			seen += data.len();
			found.extend(
				data.into_iter()
					.filter(|webhook| webhook.url == url)
					.map(|webhook| webhook.uuid),
			);
			if is_last || seen >= pagination.total {
				return found.xok();
			}
		}
	}
}

impl ProductProvider for RaiselyHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for RaiselyHook {
	fn resources(&self) -> Vec<SmolStr> { vec![PAYMENTS.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(RaiselyProof(self.secret(minted))))
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.client.clone();
		Box::pin(async move {
			if body.is_empty() {
				return HookDelivery::Changes(Vec::new()).xok();
			}
			let event =
				serde_json::from_slice::<Delivery<DeliveredEvent>>(&body)?.data;
			// one added by hand may tell of every campaign, and of all in it
			let is_other = event
				.data
				.campaign_uuid
				.is_some_and(|campaign| campaign != client.campaign);
			let is_told =
				!is_other && Self::EVENTS.contains(&event.r#type.as_str());
			let Some(uuid) = event.data.uuid.filter(|_| is_told) else {
				return HookDelivery::Changes(Vec::new()).xok();
			};
			let change = match client.donation(&uuid).await? {
				Some(donation) => donation.change(),
				None => Change::changed(PAYMENTS, uuid, "removed"),
			};
			HookDelivery::Changes(vec![change]).xok()
		})
	}

	/// [Add a webhook](https://developers.raisely.com/reference/postwebhooks) at
	/// `url`, or have the one that is there tell of the same and be proven by
	/// the same secret. Raisely posts a blank one to it first.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		let secret = self.secret(minted);
		Box::pin(async move {
			let secret = secret.get().await?.ok_or_else(|| {
				bevyhow!("the webhook has no secret at {}", secret.describe())
			})?;
			let there = client.webhooks_at(&url).await?;
			let mut webhook = json!({
				"url": url.to_string(),
				"events": Self::EVENTS,
				"secret": secret.expose(),
			});
			if there.is_empty() {
				webhook["campaignUuid"] = json!(client.campaign);
				let request = Request::post("webhooks")
					.with_json_body(&json!({ "data": webhook }))?;
				let look = Resend::Once {
					look: "register it again, which finds the webhook if it \
					       was added",
				};
				client.api.send("add webhook", request, look).await?;
			}
			for uuid in there {
				let request = Request::patch(format!("webhooks/{uuid}"))
					.with_json_body(&json!({ "data": webhook }))?;
				client
					.api
					.send("update webhook", request, Resend::Safe)
					.await?;
			}
			// it stands until it is removed
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			for uuid in client.webhooks_at(&url).await? {
				let request = Request::delete(format!("webhooks/{uuid}"));
				match client
					.api
					.send("remove webhook", request, Resend::Safe)
					.await
				{
					Err(err) if !RaiselyClient::is_missing(&err) => {
						return Err(err);
					}
					_ => {}
				}
			}
			OK
		})
	}
}
