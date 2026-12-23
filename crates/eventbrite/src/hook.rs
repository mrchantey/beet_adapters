//! [`EventbriteHook`], what Eventbrite posts as a ticket is bought or scanned.
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Wakes the feeds. A delivery is signed by nothing, and holds an address to
/// read rather than what is there, so it is believed about nothing else.
#[derive(Clone)]
pub(crate) struct EventbriteHook(pub EventbriteClient);

impl EventbriteHook {
	/// Everything that happens to an order or whoever holds its tickets, as
	/// one text.
	const ACTIONS: &'static str = "attendee.checked_in,attendee.checked_out,\
	                               attendee.updated,order.placed,\
	                               order.refunded,order.updated";

	/// Remove the organization's webhooks at `url` and no other.
	async fn remove(&self, url: &str) -> Result {
		let mut cursor = None;
		let mut held = Vec::new();
		loop {
			let request = Request::get(self.0.path("webhooks").await?);
			let page = self
				.0
				.page::<WireWebhook>(
					"list webhooks",
					"webhooks",
					request,
					cursor,
				)
				.await?;
			held.extend(
				page.items
					.into_iter()
					.filter(|webhook| webhook.endpoint_url == url),
			);
			cursor = page.next;
			if cursor.is_none() {
				break;
			}
		}
		for webhook in held {
			if !WireId::is_id(&webhook.id) {
				bevybail!("Eventbrite has no webhook `{}`", webhook.id);
			}
			let path = format!("webhooks/{}/", webhook.id);
			let answer = self
				.0
				.send("remove webhook", Request::delete(path), Resend::Safe)
				.await;
			match answer {
				// one gone already is as asked
				Err(err)
					if EventbriteClient::refusal(&err)
						!= Some(ApiFailureKind::NotFound) =>
				{
					return Err(err);
				}
				_ => {}
			}
		}
		OK
	}
}

impl ProductProvider for EventbriteHook {
	fn id(&self) -> &'static str { self.0.id() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeHook for EventbriteHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![ATTENDEES.into(), ORDERS.into()]
	}

	fn proof(&self, _: StoredSecret) -> HookProof { HookProof::Unproven }

	fn read(&self, _: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async { HookDelivery::Wake.xok() })
	}

	/// In place of any there was at `url`, so asking again adds no second.
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let url = url.to_string();
			this.remove(&url).await?;
			let request = Request::post(this.0.path("webhooks").await?)
				.with_json_body(&json!({
					"endpoint_url": url,
					"actions": Self::ACTIONS,
				}))?;
			this.0
				.send("add webhook", request, Resend::Once {
					look: "register it again, which replaces it",
				})
				.await?;
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.remove(&url.to_string()).await })
	}
}
