//! [`TypeformHook`], what Typeform posts as a form is submitted, by
//! [webhooks](https://www.typeform.com/developers/webhooks/).
use crate::client::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Lands each response as it is submitted, which the feed may not be answered
/// for half an hour. A form has a webhook of its own.
pub(crate) struct TypeformHook(pub TypeformClient);

impl TypeformHook {
	pub const HEADER: &'static str = "typeform-signature";

	/// The name of the webhook at `url`, a form having one of each name, so
	/// registering again writes over it and another machine's is left alone.
	fn tag(url: &Url) -> String {
		format!(
			"beet-{:016x}",
			digest_ext::stable_u64(url.to_string().as_bytes())
		)
	}
}

impl ProductProvider for TypeformHook {
	fn id(&self) -> &'static str { self.0.id() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeHook for TypeformHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![TypeformClient::RESOURCE.into()]
	}

	/// [Signed](https://www.typeform.com/developers/webhooks/secure-your-webhooks/)
	/// over its body alone, so one sent again is told by its response and lands
	/// nothing new.
	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: minted,
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::part(Self::HEADER, "sha256"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let forms = self.0.forms.clone();
		Box::pin(async move {
			let delivery = serde_json::from_slice::<WireDelivery>(&body)?;
			let changes = delivery
				.form_response
				// one not finished is no response yet
				.filter(|_| delivery.event_type == "form_response")
				.filter(|delivered| {
					forms.iter().any(|form| form.as_str() == delivered.form_id)
				})
				.map(|delivered| -> Result<Change> {
					Change::changed(
						TypeformClient::RESOURCE,
						TypeformClient::item(
							&delivered.form_id,
							&delivered.response,
						),
						delivered.response.submitted()?.millis(),
					)
					.xok()
				})
				.transpose()?;
			HookDelivery::Changes(changes.into_iter().collect()).xok()
		})
	}

	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.0.clone();
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			let tag = Self::tag(&url);
			for form in &client.forms {
				// a webhook is of the responses, so it is added only where
				// they are kept
				client.form(form).await?;
				let path = TypeformClient::path(form, &["webhooks", &tag]);
				let request = Request::put(path).with_json_body(&json!({
					"url": url.to_string(),
					"enabled": true,
					"secret": secret.expose(),
					"event_types": { "form_response": true },
				}))?;
				client
					.api
					.send("add webhook", request, Resend::Safe)
					.await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.0.clone();
		Box::pin(async move {
			let tag = Self::tag(&url);
			for form in &client.forms {
				let path = TypeformClient::path(form, &["webhooks", &tag]);
				let answer = client
					.api
					.send("remove webhook", Request::delete(path), Resend::Safe)
					.await;
				// one gone already is as asked
				TypeformClient::found(answer)?;
			}
			OK
		})
	}
}
