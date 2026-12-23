//! [`JotformHook`], what Jotform posts as a form is submitted, by
//! [webhooks](https://www.jotform.com/help/245-how-to-setup-a-webhook-with-jotform/).
use crate::client::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Asks what was submitted as soon as something is. A form has a webhook of its
/// own.
pub(crate) struct JotformHook(pub JotformClient);

impl JotformHook {
	/// The key of each webhook of `form` at `url`, which Jotform may write with
	/// a `/` after it.
	async fn held(
		client: &JotformClient,
		form: &FormId,
		url: &Url,
	) -> Result<Option<SmolStr>> {
		let path = JotformClient::path(form, &["webhooks"]);
		let url = url.to_string();
		client
			.read::<WireContent<WireKeyed<SmolStr>>>(
				"list webhooks",
				Request::get(path),
			)
			.await?
			.content
			.0
			.into_iter()
			.find(|(_, held)| {
				held.trim_end_matches('/') == url.trim_end_matches('/')
			})
			.map(|(key, _)| key)
			.xok()
	}
}

impl ProductProvider for JotformHook {
	fn id(&self) -> &'static str { self.0.id() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeHook for JotformHook {
	fn resources(&self) -> Vec<SmolStr> { vec![JotformClient::RESOURCE.into()] }

	/// Jotform signs nothing.
	fn proof(&self, _: StoredSecret) -> HookProof { HookProof::Unproven }

	fn read(&self, _: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async { HookDelivery::Wake.xok() })
	}

	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let client = self.0.clone();
		Box::pin(async move {
			if client.forms.is_empty() {
				bevybail!(
					"name the forms to hear of, ie `forms=[\"251234567890123\"]`, \
					 each having a webhook of its own"
				);
			}
			for form in &client.forms {
				// "Look for your destination URL here before registering
				// another"
				if Self::held(&client, form, &url).await?.is_some() {
					continue;
				}
				let body = Request::get("")
					.with_param("webhookURL", &url.to_string())
					.query_string();
				let path = JotformClient::path(form, &["webhooks"]);
				let request = Request::post(path)
					.with_header_raw(
						"content-type",
						"application/x-www-form-urlencoded",
					)
					.with_body(body);
				client
					.api
					.send("add webhook", request, Resend::Once {
						look: "register again, which adds none that is there",
					})
					.await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let client = self.0.clone();
		Box::pin(async move {
			for form in &client.forms {
				// a key may be its place among them, so asked for anew
				if let Some(key) = Self::held(&client, form, &url).await? {
					let path = JotformClient::path(form, &["webhooks", &key]);
					client
						.api
						.send(
							"remove webhook",
							Request::delete(path),
							Resend::Once {
								look: "list the form's webhooks",
							},
						)
						.await?;
				}
			}
			OK
		})
	}
}
