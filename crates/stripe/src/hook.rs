//! [`StripeHook`], what Stripe posts as an event happens.
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// Lands each event under the id its feed gives it, so one both polled and
/// delivered is told once.
pub(crate) struct StripeHook {
	pub client: StripeClient,
	/// The signing secret the account names.
	pub declared: Option<StoredSecret>,
}

impl StripeHook {
	/// Where the signing secret is, the core's own place for one where the
	/// account names none.
	fn secret(&self, minted: StoredSecret) -> StoredSecret {
		self.declared.clone().unwrap_or(minted)
	}
}

impl StripeClient {
	/// Every webhook endpoint at `url`.
	async fn endpoints_at(&self, url: &str) -> Result<Vec<SmolStr>> {
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let request = Self::listing("webhook_endpoints", page.as_ref());
			let answer = self
				.list::<WireWebhookEndpoint>("list webhook endpoints", request)
				.await?;
			page = answer.next();
			found.extend(
				answer
					.data
					.into_iter()
					.filter(|endpoint| endpoint.url == url)
					.map(|endpoint| endpoint.id),
			);
			if page.is_none() {
				return found.xok();
			}
		}
	}

	/// Remove an endpoint, one already gone being no fault.
	async fn remove_endpoint(&self, id: &SmolStr) -> Result {
		let request = Request::delete(format!("webhook_endpoints/{id}"));
		match self
			.api
			.send("remove webhook endpoint", request, Resend::Safe)
			.await
		{
			Err(err) if !Self::is_failure(&err, ApiFailureKind::NotFound) => {
				Err(err)
			}
			_ => OK,
		}
	}
}

impl ProductProvider for StripeHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for StripeHook {
	fn resources(&self) -> Vec<SmolStr> {
		StripeResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	/// By [Verify signatures manually](https://docs.stripe.com/webhooks/signature).
	fn proof(&self, minted: StoredSecret) -> HookProof {
		const HEADER: &str = "stripe-signature";
		HookProof::Signed(HookSignature {
			secret: self.secret(minted),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Hex,
			signature: HookField::part(HEADER, "v1"),
			timestamp: Some(HookTime {
				field: HookField::part(HEADER, "t"),
				millis: false,
				within: HookTime::WITHIN,
			}),
			covers: vec![
				HookPiece::Timestamp,
				HookPiece::Literal(".".into()),
				HookPiece::Body,
			],
		})
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			let event = serde_json::from_slice::<Json>(&body)?;
			HookDelivery::Changes(
				StripeResource::change(event).into_iter().collect(),
			)
			.xok()
		})
	}

	/// [Make an endpoint](https://docs.stripe.com/api/webhook_endpoints/create)
	/// at `url` and keep the secret it answers, which is said this once. Any
	/// that were there before go last, so nothing is missed between.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		let secret = self.secret(minted);
		Box::pin(async move {
			let url = url.to_string();
			let before = client.endpoints_at(&url).await?;
			// 1. told of all this product watches, as this version writes it
			let form = StripeResource::ALL
				.iter()
				.flat_map(|resource| resource.event_types())
				.fold(StripeForm::default(), |form, kind| {
					form.with("enabled_events[]", *kind)
				})
				.with("api_version", StripeAccount::VERSION)
				.with("url", url);
			let made = client
				.write::<WireWebhookEndpoint>(
					"create webhook endpoint",
					"webhook_endpoints",
					form,
					&CallToken::mint(),
				)
				.await?;
			// 2. what it signs with, without which no delivery is taken
			let Some(signs_with) = made.secret else {
				client.remove_endpoint(&made.id).await?;
				bevybail!("Stripe made an endpoint and gave no signing secret");
			};
			secret
				.store()
				.overwrite(
					secret.secret(),
					&signs_with,
					Some("what Stripe signs its webhook with"),
					Some(SecretRoll::Remint),
				)
				.await?;
			// 3. it stands until it is removed
			for id in before {
				client.remove_endpoint(&id).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			for id in client.endpoints_at(&url.to_string()).await? {
				client.remove_endpoint(&id).await?;
			}
			OK
		})
	}
}
