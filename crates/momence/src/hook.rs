//! [`MomenceHook`], what Momence posts as a place at a class is taken, given up
//! or used.
use crate::feed::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feed on a delivery about a class, by
/// [the webhooks page](https://api.docs.momence.com/reference/outoging-webhooks).
pub(crate) struct MomenceHook {
	client: MomenceClient,
	/// The secret the account names.
	declared: Option<StoredSecret>,
}

/// A delivery holds what it says as text, which is what is signed.
#[derive(Deserialize)]
struct Delivery {
	payload: String,
}

#[derive(Deserialize)]
struct Said {
	event: SmolStr,
	#[serde(default)]
	payload: DeliveredClass,
}

/// Every event about a class names it.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveredClass {
	#[serde(default)]
	session_id: Option<i64>,
}

impl MomenceHook {
	/// The header a delivery proves itself by, holding the secret itself. It is
	/// signed too, no page saying by which key or how that is written.
	pub const HEADER: &'static str = "x-webhook-secret";

	/// What tells of a class or a place at one, none telling of an appointment
	/// ([Events reference](https://api.docs.momence.com/reference/webhooks-reference)).
	pub const EVENTS: [&'static str; 6] = [
		"session-booked",
		"session-booking-cancelled",
		"session-booking-checked-in",
		"session-booking-no-show",
		"session-created",
		"session-updated",
	];

	const WHERE: &'static str = "the Webhooks Configuration of the studio's \
	                             dashboard, which Momence's support turns on";

	pub fn new(client: MomenceClient, declared: Option<StoredSecret>) -> Self {
		Self { client, declared }
	}
}

impl ProductProvider for MomenceHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for MomenceHook {
	fn resources(&self) -> Vec<SmolStr> { vec![BOOKINGS.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Token {
			field: HookField::header(Self::HEADER),
			secret: self.declared.clone().unwrap_or(minted),
		}
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.client.clone();
		Box::pin(async move {
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			let said = serde_json::from_str::<Said>(&delivery.payload)?;
			// one page writes `session.booked` and the other `session-booked`
			let event = said.event.replace('.', "-");
			if !Self::EVENTS.contains(&event.as_str()) {
				return HookDelivery::Changes(Vec::new()).xok();
			}
			if let Some(class) = said.payload.session_id {
				client.told().insert(class);
			}
			HookDelivery::Wake.xok()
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
				"Momence takes a webhook only in {}: add `{url}` there, then \
				 keep the secret it shows once as the secret `hook_secret` \
				 names on the account's tag",
				Self::WHERE
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"Momence ends a webhook only in {}: remove `{url}` there",
				Self::WHERE
			)
		})
	}
}
