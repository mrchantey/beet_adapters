//! [`MindbodyHook`], what Mindbody posts as a booking is made, moved or called
//! off.
use crate::feed::*;
use crate::product::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Wakes the feed on a delivery about this business, by
/// [the webhooks page](https://developers.mindbodyonline.com/WebhooksDocumentation).
/// A developer's subscription hears of every business that let them in.
pub(crate) struct MindbodyHook {
	desk: MindbodyDesk,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
	event_data: DeliveredSite,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveredSite {
	#[serde(default)]
	site_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSubscription {
	subscription_id: SmolStr,
	/// Every ended one begins `Deactivated`.
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	webhook_url: String,
	/// Answered as it is made, and never again.
	#[serde(default)]
	message_signature_key: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireSubscriptions {
	#[serde(default)]
	items: Vec<WireSubscription>,
}

impl MindbodyHook {
	pub const HEADER: &'static str = "x-mindbody-signature";

	/// Everything that happens to a booking.
	pub const EVENTS: [&'static str; 7] = [
		"appointmentBooking.created",
		"appointmentBooking.updated",
		"appointmentBooking.cancelled",
		"classRosterBooking.created",
		"classRosterBookingStatus.updated",
		"classRosterBooking.cancelled",
		"class.updated",
	];

	/// The ids of those that post to `url` and have not ended. An ended one
	/// is still listed, and Mindbody refuses to end it again.
	async fn at(desk: &MindbodyDesk, url: &Url) -> Result<Vec<SmolStr>> {
		let url = url.to_string();
		desk.webhooks
			.send("list webhooks", Request::get("subscriptions"), Resend::Safe)
			.await?
			.json::<WireSubscriptions>()?
			.items
			.into_iter()
			.filter(|held| held.webhook_url == url)
			.filter(|held| !held.status.starts_with("Deactivated"))
			.map(|held| held.subscription_id)
			.collect::<Vec<_>>()
			.xok()
	}

	async fn end(desk: &MindbodyDesk, id: &str) -> Result {
		let request = Request::delete(format!("subscriptions/{id}"));
		desk.webhooks
			.send("end a webhook", request, Resend::Safe)
			.await?;
		OK
	}
}

impl MindbodyDesk {
	pub fn hook(&self) -> MindbodyHook { MindbodyHook { desk: self.clone() } }
}

impl ProductProvider for MindbodyHook {
	fn id(&self) -> &'static str { self.desk.id() }
	fn describe(&self) -> String { self.desk.describe() }
}

impl ChangeHook for MindbodyHook {
	fn resources(&self) -> Vec<SmolStr> { vec![BOOKINGS.into()] }

	/// Signed over its body, `sha256=` and then base64, by the key Mindbody
	/// gives a subscription as it is made. No time is signed.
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

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let site = self.desk.site;
		Box::pin(async move {
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			match delivery.event_data.site_id {
				Some(other) if other != site => {
					HookDelivery::Changes(Vec::new())
				}
				_ => HookDelivery::Wake,
			}
			.xok()
		})
	}

	/// Made, its key kept, then begun, since one waits until it is told to. Any
	/// that were there before go last, so nothing is missed between.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let desk = self.desk.clone();
		Box::pin(async move {
			let before = Self::at(&desk, &url).await?;
			// 1. made
			let request =
				Request::post("subscriptions").with_json_body(&json!({
					"eventIds": Self::EVENTS,
					"eventSchemaVersion": 1,
					"webhookUrl": url.to_string(),
				}))?;
			let look = Resend::Once {
				look: "register it again, which ends any there is",
			};
			let made = desk
				.webhooks
				.send("subscribe a webhook", request, look)
				.await?
				.json::<WireSubscription>()?;
			let id = made.subscription_id;
			// 2. what it signs with, without which no delivery is taken
			let Some(signs_with) = made.message_signature_key else {
				Self::end(&desk, &id).await?;
				bevybail!("Mindbody made a webhook and gave no signing key");
			};
			minted
				.store()
				.overwrite(
					minted.secret(),
					&signs_with,
					Some("what Mindbody signs its webhook with"),
					Some(SecretRoll::Remint),
				)
				.await?;
			// 3. begun
			let request = Request::patch(format!("subscriptions/{id}"))
				.with_json_body(&json!({ "status": "Active" }))?;
			desk.webhooks
				.send("begin a webhook", request, Resend::Safe)
				.await?;
			for id in before {
				Self::end(&desk, &id).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let desk = self.desk.clone();
		Box::pin(async move {
			for id in Self::at(&desk, &url).await? {
				Self::end(&desk, &id).await?;
			}
			OK
		})
	}
}
