//! [`CloudbedsHook`], what Cloudbeds posts when a reservation changes.
use crate::feed::*;
use crate::product::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feed of the property a delivery speaks of, by
/// [the webhooks page](https://developers.cloudbeds.com/docs/webhooks-1). One
/// is dated when it happened rather than when it was kept, so it lands nothing
/// itself.
pub(crate) struct CloudbedsHook {
	pub property: CloudbedsProperty,
}

/// Every event names its property, each spelling it one of two ways.
#[derive(Deserialize)]
struct Delivery {
	#[serde(rename = "propertyID", alias = "propertyId")]
	property: WireText,
}

/// A subscription as `getWebhooks` lists it.
#[derive(Deserialize)]
struct WireSubscription {
	id: WireText,
	#[serde(rename = "subscriptionData", default)]
	data: Option<WireSubscriptionData>,
}

#[derive(Deserialize)]
struct WireSubscriptionData {
	#[serde(default)]
	endpoint: Option<String>,
}

impl CloudbedsHook {
	/// The header a delivery proves itself by, since none is signed.
	pub const HEADER: &'static str = "x-beet-hook";

	/// Everything that happens to a reservation, each subscribed by itself.
	pub const ACTIONS: [&'static str; 12] = [
		"created",
		"status_changed",
		"dates_changed",
		"accommodation_status_changed",
		"accommodation_type_changed",
		"accommodation_changed",
		"accommodation_removed",
		"deleted",
		"notes_changed",
		"custom_fields_changed",
		"allotment_block_changed",
		"changed",
	];
}

impl ProductProvider for CloudbedsHook {
	fn id(&self) -> &'static str { self.property.id() }
	fn describe(&self) -> String { self.property.describe() }
}

impl ChangeHook for CloudbedsHook {
	fn resources(&self) -> Vec<SmolStr> { vec![BOOKINGS.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Token {
			field: HookField::header(Self::HEADER),
			secret: minted,
		}
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let property = self.property.clone();
		Box::pin(async move {
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			match delivery.property.0 == property.property_id().await? {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	/// Asked again, each subscription is kept and its secret written over.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let property = self.property.clone();
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			for action in Self::ACTIONS {
				let fields = [
					("object", "reservation"),
					("action", action),
					("endpointUrl", &url.to_string()),
					("authHeaderName", Self::HEADER),
					("authHeaderValue", secret.expose()),
				]
				.map(|(name, value)| (name.to_string(), value.to_string()))
				.into();
				property
					.write::<WireDone>(
						"subscribe a webhook",
						Request::post("postWebhook"),
						fields,
						Resend::Safe,
					)
					.await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let property = self.property.clone();
		Box::pin(async move {
			let id = property.property_id().await?;
			let url = url.to_string();
			let request =
				Request::get("getWebhooks").with_param("propertyID", &id);
			let ours = property
				.read::<WireList<WireSubscription>>("list webhooks", request)
				.await?
				.data
				.into_iter()
				.filter(|held| {
					held.data.as_ref().and_then(|data| data.endpoint.as_ref())
						== Some(&url)
				});
			for held in ours {
				let request = Request::delete("deleteWebhook")
					.with_param("propertyIDs", &id)
					.with_param("subscriptionID", &held.id.0);
				property.read::<WireDone>("end a webhook", request).await?;
			}
			OK
		})
	}
}
