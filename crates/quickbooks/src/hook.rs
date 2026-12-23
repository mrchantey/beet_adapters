//! [`QuickBooksHook`], what QuickBooks posts when an invoice, a payment or a
//! contact changes.
use crate::feed::*;
use crate::product::QuickBooksCompany;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feeds of the company a delivery speaks of, since deliveries may
/// come out of order and change data capture says all they do.
pub(crate) struct QuickBooksHook {
	pub company: QuickBooksCompany,
	/// The app's Verifier Token.
	pub token: StoredSecret,
}

/// One event of a
/// [delivery](https://developer.intuit.com/app/developer/qbo/docs/develop/webhooks/configure-webhooks),
/// which may be of any company the app is connected to.
#[derive(Deserialize)]
struct DeliveredEvent {
	/// Ie `qbo.invoice.updated.v1`.
	#[serde(rename = "type")]
	kind: SmolStr,
	#[serde(rename = "intuitaccountid")]
	company: SmolStr,
}

impl DeliveredEvent {
	fn is_watched(&self) -> bool {
		matches!(
			self.kind.split('.').nth(1),
			// a payment changes what is owed of its invoice
			Some(
				"invoice"
					| "bill" | "payment"
					| "billpayment" | "customer"
					| "vendor"
			)
		)
	}
}

impl QuickBooksHook {
	/// Where an app's webhooks are kept.
	const DASHBOARD: &'static str = "https://developer.intuit.com";
}

impl ProductProvider for QuickBooksHook {
	fn id(&self) -> &'static str { self.company.id() }
	fn describe(&self) -> String { self.company.describe() }
}

impl ChangeHook for QuickBooksHook {
	fn resources(&self) -> Vec<SmolStr> {
		QuickBooksResource::ALL
			.iter()
			.map(|resource| resource.as_str().into())
			.collect()
	}

	/// Signed over the body alone, with no time to refuse an old one by.
	fn proof(&self, _minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.token.clone(),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header("intuit-signature"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let tenant = self.company.tenant.clone();
		Box::pin(async move {
			let events = serde_json::from_slice::<Vec<DeliveredEvent>>(&body)?;
			let company = tenant.get().await?.id;
			let is_watched = events
				.iter()
				.any(|event| event.company == company && event.is_watched());
			match is_watched {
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
				"QuickBooks has no call to subscribe a webhook: open the app at \
				 {}, then Webhooks, and give it {url} with invoice, bill, \
				 payment, bill payment, customer and vendor ticked",
				Self::DASHBOARD
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"QuickBooks has no call to end a webhook: remove {url} from the \
				 Webhooks of the app at {}",
				Self::DASHBOARD
			)
		})
	}
}
