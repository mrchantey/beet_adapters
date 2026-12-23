//! [`CalendlyHook`], what Calendly posts when a booking is made or called off.
use crate::feed::*;
use crate::product::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Lands the booking a delivery is about, by
/// [the webhooks page](https://developer.calendly.com/docs/webhooks/overview).
pub(crate) struct CalendlyHook {
	pub desk: CalendlyDesk,
}

/// One event, which Calendly never batches.
#[derive(Deserialize)]
struct Delivery {
	event: SmolStr,
	/// When it happened, the same however often it is sent.
	created_at: SmolStr,
	payload: DeliveredInvitee,
}

#[derive(Deserialize)]
struct DeliveredInvitee {
	#[serde(flatten)]
	invitee: WireInvitee,
	scheduled_event: WireEvent,
}

/// A subscription as it is listed.
#[derive(Deserialize)]
struct WireSubscription {
	uri: WireUri,
	callback_url: String,
}

impl CalendlyHook {
	pub const HEADER: &'static str = "calendly-webhook-signature";

	/// Everything that happens to a booking.
	pub const EVENTS: [&'static str; 4] = [
		"invitee.created",
		"invitee.canceled",
		"invitee_no_show.created",
		"invitee_no_show.deleted",
	];
}

impl ProductProvider for CalendlyHook {
	fn id(&self) -> &'static str { self.desk.id() }
	fn describe(&self) -> String { self.desk.describe() }
}

impl ChangeHook for CalendlyHook {
	fn resources(&self) -> Vec<SmolStr> { vec![BOOKINGS.into()] }

	/// Signed over its time and body by a key given at
	/// [`register`](ChangeHook::register), so only its own subscription's hold.
	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: minted,
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Hex,
			signature: HookField::part(Self::HEADER, "v1"),
			timestamp: Some(HookTime {
				field: HookField::part(Self::HEADER, "t"),
				millis: false,
				within: HookTime::WITHIN,
			}),
			covers: vec![
				HookPiece::Timestamp,
				HookPiece::Literal(".".into()),
				HookPiece::Body,
			],
		})
	}

	/// The change a feed would find, told by its time from any before it.
	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			let DeliveredInvitee {
				invitee,
				scheduled_event,
			} = delivery.payload;
			let changed = match delivery.event.as_str() {
				"invitee.created" | "invitee.canceled" => {
					invitee.changed(&scheduled_event)?
				}
				// nothing says that being absent moves the invitee's own time
				_ => WireEvent::time(&delivery.created_at)?,
			};
			HookDelivery::Changes(vec![Change::changed(
				BOOKINGS,
				invitee.id()?.as_str(),
				changed.millis(),
			)])
			.xok()
		})
	}

	/// Calendly keeps one for each address and never writes over it, so an
	/// older one is ended first.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let desk = self.desk.clone();
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			let user = desk.user().await?;
			desk.end_webhooks(&user, &url).await?;
			let request = Request::post("webhook_subscriptions")
				.with_json_body(&json!({
					"url": url.to_string(),
					"events": Self::EVENTS,
					"organization": user.current_organization.0,
					"user": user.uri.0,
					"scope": "user",
					"signing_key": secret.expose(),
				}))?;
			let look = Resend::Once {
				look: "register it again, which ends any there is",
			};
			desk.api.send("subscribe a webhook", request, look).await?;
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let desk = self.desk.clone();
		Box::pin(async move {
			let user = desk.user().await?;
			desk.end_webhooks(&user, &url).await
		})
	}
}

impl CalendlyDesk {
	/// End every subscription of `user` that posts to `url`.
	async fn end_webhooks(&self, user: &WireUser, url: &Url) -> Result {
		let url = url.to_string();
		let mut ours = Vec::new();
		let mut page = None;
		loop {
			let request = Request::get("webhook_subscriptions")
				.with_param("organization", &user.current_organization.0)
				.with_param("user", &user.uri.0)
				.with_param("scope", "user");
			let answer = self
				.read::<WirePage<WireSubscription>>(
					"list webhooks",
					WirePage::<WireSubscription>::request(
						request,
						WirePage::<WireSubscription>::MOST,
						page.as_ref(),
					),
				)
				.await?;
			page = answer.next();
			ours.extend(
				answer
					.collection
					.into_iter()
					.filter(|held| held.callback_url == url),
			);
			if page.is_none() {
				break;
			}
		}
		for held in ours {
			let path = format!("webhook_subscriptions/{}", held.uri.id()?);
			self.api
				.send("end a webhook", Request::delete(path), Resend::Safe)
				.await?;
		}
		OK
	}
}
