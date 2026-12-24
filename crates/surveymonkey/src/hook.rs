//! [`SurveyMonkeyHook`], what SurveyMonkey posts as a survey is answered, by
//! [webhooks](https://github.com/SurveyMonkey/public_api_docs/blob/main/includes/_webhooks.md).
use crate::client::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Lands each response as it is finished, by one webhook over every survey
/// watched. An address may have only one, and one webhook a single event, so
/// what is edited is left to the feed.
pub(crate) struct SurveyMonkeyHook {
	pub client: SurveyMonkeyClient,
	/// The app's client id and its secret, `<client id>&<secret>`.
	pub key: StoredSecret,
}

impl SurveyMonkeyHook {
	pub const HEADER: &'static str = "sm-signature";
	const EVENT: &'static str = "response_completed";

	/// The name of the webhook at `url`, since a listing says no more of one.
	fn name(url: &Url) -> String {
		format!(
			"beet-{:016x}",
			digest_ext::stable_u64(url.to_string().as_bytes())
		)
	}

	/// The account's webhooks of `name`.
	async fn held(
		client: &SurveyMonkeyClient,
		name: &str,
	) -> Result<Vec<SmolStr>> {
		let mut held = Vec::new();
		let mut page = 1;
		loop {
			let request = Request::get("webhooks")
				.with_param("per_page", "100")
				.with_param("page", &page.to_string());
			let found = client
				.api
				.send("list webhooks", request, Resend::Safe)
				.await?
				.json::<WirePage<WireWebhook>>()?;
			let is_last =
				SurveyMonkeyClient::next(page, &found.links).is_none();
			held.extend(
				found
					.data
					.into_iter()
					.filter(|webhook| webhook.name == name)
					.map(|webhook| webhook.id),
			);
			if is_last {
				return held.xok();
			}
			page += 1;
		}
	}
}

impl ProductProvider for SurveyMonkeyHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for SurveyMonkeyHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![SurveyMonkeyClient::RESOURCE.into()]
	}

	/// Over the body alone, so one sent again is told by its response and lands
	/// nothing new.
	fn proof(&self, _minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.key.clone(),
			algorithm: HookAlgorithm::HmacSha1,
			encoding: HookEncoding::Base64,
			signature: HookField::header(Self::HEADER),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	/// The response is read for when it last changed, which is not when the
	/// event was and is what the feed knows it by.
	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.client.clone();
		Box::pin(async move {
			let delivery = serde_json::from_slice::<WireDelivery>(&body)?;
			let survey = client.surveys.iter().find(|survey| {
				survey.as_str() == delivery.resources.survey_id
					&& delivery.event_type == Self::EVENT
			});
			let Some(survey) = survey else {
				return HookDelivery::Changes(default()).xok();
			};
			// without `details` it takes `responses_read`, which nothing
			// else here does
			let path = SurveyMonkeyClient::path(survey, &[
				"responses",
				&delivery.object_id,
				"details",
			]);
			let response = client
				.api
				.send("get response", Request::get(path), Resend::Safe)
				.await
				.and_then(|found| found.json::<WireResponse>());
			SurveyMonkeyClient::found(response)?
				.map(|response| -> Result<Change> {
					let item = SurveyMonkeyClient::item(&response)?;
					Change::changed(
						SurveyMonkeyClient::RESOURCE,
						item.id,
						item.modified.millis(),
					)
					.xok()
				})
				.transpose()?
				.into_iter()
				.collect::<Vec<_>>()
				.xmap(HookDelivery::Changes)
				.xok()
		})
	}

	/// One over the surveys watched now, SurveyMonkey asking `url` for its head
	/// first, so it must be served by then.
	fn register(
		&self,
		url: Url,
		_minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let client = self.client.clone();
		Box::pin(async move {
			let name = Self::name(&url);
			let surveys = client
				.surveys
				.iter()
				.map(FormId::as_str)
				.collect::<Vec<_>>();
			let body = json!({
				"name": name,
				"event_type": Self::EVENT,
				"object_type": "survey",
				"object_ids": surveys,
				"subscription_url": url.to_string(),
			});
			let held = Self::held(&client, &name).await?;
			let (action, request, resend) = match held.first() {
				Some(held) => (
					"change webhook",
					Request::patch(Url::coerce("webhooks").push(held.as_str())),
					Resend::Safe,
				),
				None => {
					("add webhook", Request::post("webhooks"), Resend::Once {
						look: "register it again, which adds no second",
					})
				}
			};
			client
				.api
				.send(action, request.with_json_body(&body)?, resend)
				.await?;
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.client.clone();
		Box::pin(async move {
			for held in Self::held(&client, &Self::name(&url)).await? {
				let path = Url::coerce("webhooks").push(held.as_str());
				let answer = client
					.api
					.send("remove webhook", Request::delete(path), Resend::Safe)
					.await;
				// one gone already is as asked
				SurveyMonkeyClient::found(answer)?;
			}
			OK
		})
	}
}
