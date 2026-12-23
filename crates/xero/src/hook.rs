//! [`XeroHook`], what Xero posts when an invoice or a contact changes.
use crate::feed::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feeds of the organization a delivery speaks of, since it names
/// what changed and neither its direction nor when it was kept.
pub(crate) struct XeroHook {
	pub organization: XeroOrganization,
	/// The app's webhook signing key.
	pub key: StoredSecret,
}

/// A delivery, by
/// [its schema](https://raw.githubusercontent.com/XeroAPI/Xero-OpenAPI/master/xero-webhooks.yaml).
/// One proving the address is ours holds no events.
#[derive(Deserialize)]
struct Delivery {
	events: Vec<DeliveredEvent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveredEvent {
	tenant_id: SmolStr,
	event_category: SmolStr,
}

impl DeliveredEvent {
	fn is_watched(&self) -> bool {
		matches!(self.event_category.as_str(), "INVOICE" | "CONTACT")
	}
}

impl ProductProvider for XeroHook {
	fn id(&self) -> &'static str { self.organization.id() }
	fn describe(&self) -> String { self.organization.describe() }
}

impl ChangeHook for XeroHook {
	fn resources(&self) -> Vec<SmolStr> {
		XeroResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	/// Signed over the body alone, with no time to refuse an old one by.
	fn proof(&self, _minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.key.clone(),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header("x-xero-signature"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let tenant = self.organization.tenant.clone();
		Box::pin(async move {
			let events = serde_json::from_slice::<Delivery>(&body)?.events;
			if events.is_empty() {
				return HookDelivery::Changes(default()).xok();
			}
			// one app is told of every organization it is connected to
			let tenant = tenant.get().await?.id;
			let is_ours = events
				.iter()
				.any(|event| event.tenant_id == tenant && event.is_watched());
			match is_ours {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	fn register(
		&self,
		url: Url,
		_minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		Box::pin(async move {
			bevybail!(
				"Xero has no call to subscribe a webhook: paste {url} into the \
				 Webhooks page of the app at \
				 https://developer.xero.com/app/manage, contacts and invoices \
				 ticked"
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"Xero has no call to end a webhook: remove {url} from the \
				 Webhooks page of the app at \
				 https://developer.xero.com/app/manage"
			)
		})
	}
}
