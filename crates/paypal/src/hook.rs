//! [`PayPalHook`], what PayPal posts as an event happens, by
//! [webhooks](https://developer.paypal.com/api/rest/webhooks/rest/).
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// Lands each event under the id its feed gives it, so one both polled and
/// delivered is told once.
pub(crate) struct PayPalHook {
	pub client: PayPalClient,
	/// The id of the webhook the account names.
	pub declared: Option<SmolStr>,
}

/// Proves a delivery by asking PayPal, the way it
/// [offers](https://developer.paypal.com/api/webhooks/v1/) beside a
/// certificate.
struct PayPalProof {
	client: PayPalClient,
	declared: Option<SmolStr>,
	/// Where the id of the webhook made here is kept, no secret itself.
	minted: StoredSecret,
}

#[derive(Deserialize)]
struct WireVerdict {
	verification_status: SmolStr,
}

impl PayPalProof {
	/// What is asked of PayPal, `None` for a delivery that says too little of
	/// itself, says it was sent long ago or is no JSON.
	fn question(
		parts: &RequestParts,
		body: &Bytes,
		webhook: &str,
		arrived: Timestamp,
	) -> Option<String> {
		let header = |name: &str| parts.headers.first_raw(name);
		let sent = header("paypal-transmission-time")?;
		let apart = arrived.millis().abs_diff(WireTime::parse(sent)?.millis());
		if u128::from(apart) > HookTime::WITHIN.as_millis() {
			return None;
		}
		// PayPal reads the certificate, though never one kept elsewhere
		let cert = header("paypal-cert-url")?;
		let is_paypals = cert.starts_with("https://")
			&& Url::parse(cert).ok()?.host()?.ends_with(".paypal.com");
		// one value whole, so nothing beside it can be written into what is
		// asked
		serde_json::from_slice::<serde::de::IgnoredAny>(body).ok()?;
		let event = core::str::from_utf8(body).ok()?;
		if !is_paypals {
			return None;
		}
		let asked = json!({
			"auth_algo": header("paypal-auth-algo")?,
			"cert_url": cert,
			"transmission_id": header("paypal-transmission-id")?,
			"transmission_sig": header("paypal-transmission-sig")?,
			"transmission_time": sent,
			"webhook_id": webhook,
		})
		.to_string();
		// "posted back exactly as it was received", so it is never written anew
		format!(
			"{},\"webhook_event\":{event}}}",
			asked.trim_end_matches('}')
		)
		.xsome()
	}
}

impl HookVerifier for PayPalProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let client = self.client.clone();
		let (declared, minted) = (self.declared.clone(), self.minted.clone());
		Box::pin(async move {
			let webhook = match declared {
				Some(webhook) => Some(webhook),
				None => minted
					.get()
					.await?
					.map(|id| SmolStr::new(id.expose()))
					.filter(|id| !id.is_empty()),
			}
			.ok_or_else(|| {
				bevyhow!(
					"no webhook of PayPal's is known, so none of its \
					 deliveries can be proven: run `changes/register`"
				)
			})?;
			let Some(question) =
				Self::question(&parts, &body, &webhook, arrived)
			else {
				return false.xok();
			};
			let request =
				Request::post("v1/notifications/verify-webhook-signature")
					.with_content_type(MediaType::Json)
					.with_body(question);
			match client.read::<WireVerdict>("verify webhook", request).await {
				Ok(verdict) => (verdict.verification_status == "SUCCESS").xok(),
				// what PayPal cannot even read, it did not send
				Err(err)
					if PayPalClient::is_failure(
						&err,
						ApiFailureKind::Invalid,
					) =>
				{
					false.xok()
				}
				Err(err) => Err(err),
			}
		})
	}
}

impl PayPalClient {
	/// The webhook at `url`, PayPal letting an app have one.
	async fn webhook_at(&self, url: &str) -> Result<Option<SmolStr>> {
		self.read::<WireWebhooks>(
			"list webhooks",
			Request::get(WireWebhooks::PATH),
		)
		.await?
		.webhooks
		.into_iter()
		.find(|webhook| webhook.url == url)
		.map(|webhook| webhook.id)
		.xok()
	}

	/// Have the webhook at `url` told of every event watched, answering its id.
	async fn subscribe(&self, url: &str) -> Result<SmolStr> {
		let kinds = PayPalEvent::KINDS
			.iter()
			.map(|kind| json!({ "name": kind }))
			.collect::<Vec<_>>();
		let Some(id) = self.webhook_at(url).await? else {
			let request = Request::post(WireWebhooks::PATH)
				.with_json_body(&json!({ "url": url, "event_types": kinds }))?;
			let look = Resend::Once {
				look: "register it again, which finds the webhook if it was \
				       made",
			};
			return self
				.api
				.send("create webhook", request, look)
				.await?
				.json::<WireWebhook>()?
				.id
				.xok();
		};
		let request = Request::patch(format!("{}/{id}", WireWebhooks::PATH))
			.with_json_body(&json!([{
				"op": "replace",
				"path": "/event_types",
				"value": kinds,
			}]))?;
		match self.api.send("update webhook", request, Resend::Safe).await {
			// it was told of these already
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.code == "WEBHOOK_PATCH_REQUEST_NO_CHANGE"
				}) => {}
			answer => {
				answer?;
			}
		}
		id.xok()
	}
}

impl ProductProvider for PayPalHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for PayPalHook {
	fn resources(&self) -> Vec<SmolStr> { vec![PayPalEvent::RESOURCE.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(PayPalProof {
			client: self.client.clone(),
			declared: self.declared.clone(),
			minted,
		}))
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.client.clone();
		Box::pin(async move {
			let event = serde_json::from_slice::<Json>(&body)?;
			let changes = match PayPalEvent::read(&event) {
				Some(event) => vec![client.change(event).await?],
				None => Vec::new(),
			};
			HookDelivery::Changes(changes).xok()
		})
	}

	/// [Make a webhook](https://developer.paypal.com/api/webhooks/v1/) at `url`
	/// and remember its id, by which PayPal proves its deliveries.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		let declared = self.declared.clone();
		Box::pin(async move {
			let id = client.subscribe(&url.to_string()).await?;
			if let Some(declared) = declared
				&& declared != id
			{
				bevybail!(
					"the webhook at this address is `{id}`, and the account's \
					 `webhook_id` names `{declared}`: leave it out"
				);
			}
			minted
				.store()
				.overwrite(
					minted.secret(),
					&id,
					Some("the id of PayPal's webhook"),
					Some(SecretRoll::Remint),
				)
				.await?;
			// it stands until it is removed
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			let Some(id) = client.webhook_at(&url.to_string()).await? else {
				return OK;
			};
			let path = format!("{}/{id}", WireWebhooks::PATH);
			match client
				.api
				.send("remove webhook", Request::delete(path), Resend::Safe)
				.await
			{
				Err(err)
					if !PayPalClient::is_failure(
						&err,
						ApiFailureKind::NotFound,
					) =>
				{
					Err(err)
				}
				_ => OK,
			}
		})
	}
}
