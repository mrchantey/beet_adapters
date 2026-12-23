//! [`HumanitixHook`], what Humanitix posts as a ticket is bought or scanned.
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Lands the order and ticket a delivery is about, by
/// [the webhooks guide](https://developer.humanitix.com/guides/webhooks.md).
pub(crate) struct HumanitixHook {
	pub client: HumanitixClient,
	/// The signing secret the account names.
	pub declared: Option<StoredSecret>,
}

#[derive(Deserialize)]
struct Delivery {
	/// When it happened, the same however often it is sent.
	timestamp: SmolStr,
	data: DeliveredData,
}

/// What the kinds hold between them, an event's own or a test holding none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveredData {
	#[serde(default)]
	order: Option<WireOrder>,
	#[serde(default)]
	ticket: Option<WireTicket>,
	/// The ticket of `order` it is about, where not the whole of one.
	#[serde(default)]
	ticket_id: Option<SmolStr>,
}

impl ProductProvider for HumanitixHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for HumanitixHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![ATTENDEES.into(), ORDERS.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::StandardWebhooks(self.declared.clone().unwrap_or(minted))
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			let Delivery { timestamp, data } =
				serde_json::from_slice::<Delivery>(&body)?;
			let mut changes = Vec::new();
			// 1. as its feed would tell it, so it is told once
			if let Some(ticket) = &data.ticket {
				changes.push(Change::changed(
					ATTENDEES,
					ticket.id()?.as_str(),
					ticket.changed()?.millis(),
				));
			}
			if let Some(order) = &data.order {
				let Some(event) = &order.event_id else {
					bevybail!("a delivery's order names no event");
				};
				changes.push(Change::changed(
					ORDERS,
					order.id(event)?.as_str(),
					order.changed()?.millis(),
				));
				// 2. a ticket named by its id alone, by when it happened
				if let Some(ticket) = &data.ticket_id {
					changes.push(Change::changed(
						ATTENDEES,
						EventPart::join(event, ticket),
						timestamp,
					));
				}
			}
			HookDelivery::Changes(changes).xok()
		})
	}

	/// Added by hand, no call doing so.
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let declared = self.declared.clone();
		Box::pin(async move {
			if let Some(secret) = &declared
				&& secret.get().await?.is_some()
			{
				// pasted already, and it lapses never
				return None.xok();
			}
			bevybail!(
				"Humanitix takes a webhook only from its console: add `{url}` \
				 at https://console.humanitix.com/console/account/advanced/webhooks \
				 for the order and ticket events, then keep the signing secret \
				 it shows as the secret `hook_secret` names"
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"Humanitix ends a webhook only from its console: delete `{url}` \
				 at https://console.humanitix.com/console/account/advanced/webhooks"
			)
		})
	}
}
