//! [`CampaignMonitorHook`], what is posted when a list changes, by
//! [webhooks](https://www.campaignmonitor.com/api/v3-3/webhooks/).
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Wakes the feed. A delivery is signed by nothing, so it is believed about
/// nothing else.
#[derive(Clone)]
pub(crate) struct CampaignMonitorHook(pub CampaignMonitorClient);

impl CampaignMonitorHook {
	/// Remove the webhooks of `list` at `url` and no other.
	async fn remove(&self, list: &str, url: &str) -> Result {
		let path = CampaignMonitorClient::path("lists", &[list, "webhooks"])?;
		let webhooks = self
			.0
			.read("list webhooks", Request::get(path))
			.await?
			.json::<Vec<WireWebhook>>()?;
		for webhook in webhooks.iter().filter(|webhook| webhook.url == url) {
			let path = CampaignMonitorClient::path("lists", &[
				list,
				"webhooks",
				&webhook.id,
			])?;
			let answer = self
				.0
				.api
				.send("remove webhook", Request::delete(path), Resend::Safe)
				.await;
			match answer {
				// one gone already is as asked
				Err(err) if !CampaignMonitorClient::is_not_found(&err) => {
					return Err(err);
				}
				_ => {}
			}
		}
		OK
	}
}

impl ProductProvider for CampaignMonitorHook {
	fn id(&self) -> &'static str { self.0.id() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeHook for CampaignMonitorHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![CampaignMonitorClient::SUBSCRIPTIONS.into()]
	}

	fn proof(&self, _: StoredSecret) -> HookProof { HookProof::Unproven }

	fn read(&self, _: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async { HookDelivery::Wake.xok() })
	}

	/// Of each list there is now, one made later needing it asked again. A
	/// webhook it stopped, a week of failures behind it, is replaced.
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let url = url.to_string();
			for list in this.0.lists().await? {
				this.remove(&list.id, &url).await?;
				let path = CampaignMonitorClient::path("lists", &[
					&list.id, "webhooks",
				])?;
				let request = Request::post(path).with_json_body(&json!({
					// an `Update` is of details, which the feed tells nothing of
					"Events": ["Subscribe", "Deactivate"],
					"Url": url,
					"PayloadFormat": "json",
				}))?;
				this.0
					.api
					.send("add webhook", request, Resend::Once {
						look: "register it again, which replaces it",
					})
					.await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let url = url.to_string();
			for list in this.0.lists().await? {
				this.remove(&list.id, &url).await?;
			}
			OK
		})
	}
}
