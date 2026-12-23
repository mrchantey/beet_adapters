//! [`DeputyHook`], what Deputy posts when a shift changes.
use crate::feed::*;
use crate::product::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Lands the shifts a delivery is about, by
/// [the webhooks page](https://developer.deputy.com/docs/webhook-overview).
pub(crate) struct DeputyHook {
	pub business: DeputyBusiness,
}

/// What happened, and what it happened to: one record, or several.
#[derive(Deserialize)]
struct Delivery {
	topic: SmolStr,
	data: DeliveredShifts,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum DeliveredShifts {
	Several(Vec<WireModified>),
	One(WireModified),
}

impl DeputyHook {
	/// The header a delivery proves itself by. Deputy signs one too, for its
	/// Enterprise installs alone.
	pub const HEADER: &'static str = "x-beet-hook";

	/// What happens to a shift, each a webhook of its own.
	pub const TOPICS: [&'static str; 3] =
		["Roster.Insert", "Roster.Update", "Roster.Delete"];
}

impl ProductProvider for DeputyHook {
	fn id(&self) -> &'static str { self.business.id() }
	fn describe(&self) -> String { self.business.describe() }
}

impl ChangeHook for DeputyHook {
	fn resources(&self) -> Vec<SmolStr> { vec![SHIFTS.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Token {
			field: HookField::header(Self::HEADER),
			secret: minted,
		}
	}

	/// The change a feed would find. One of a shift removed is told apart from
	/// its last, and it then reads as none.
	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			let delivery = serde_json::from_slice::<Delivery>(&body)?;
			let is_removed = delivery.topic.ends_with(".Delete");
			let shifts = match delivery.data {
				DeliveredShifts::Several(shifts) => shifts,
				DeliveredShifts::One(shift) => vec![shift],
			};
			shifts
				.into_iter()
				.map(|shift| {
					let item = shift.item()?;
					let version = item.modified.millis();
					match is_removed {
						true => Change::changed(
							SHIFTS,
							item.id,
							format!("{version}-removed"),
						),
						false => Change::changed(SHIFTS, item.id, version),
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()
				.map(HookDelivery::Changes)
		})
	}

	/// Those of an older secret are ended first, since Deputy keeps every one
	/// it is given.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let business = self.business.clone();
		Box::pin(async move {
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("the hook has no secret yet"))?;
			business.end_webhooks(&url).await?;
			for topic in Self::TOPICS {
				let request = Request::post("v1/resource/Webhook")
					.with_json_body(&json!({
						"Topic": topic,
						"Enabled": 1,
						"Type": "URL",
						"Address": url.to_string(),
						"Headers": format!("{}: {}", Self::HEADER, secret.expose()),
					}))?;
				let look = Resend::Once {
					look: "register it again, which ends any there is",
				};
				business.api.send("add a webhook", request, look).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let business = self.business.clone();
		Box::pin(async move { business.end_webhooks(&url).await })
	}
}

impl DeputyBusiness {
	/// End every webhook of this crate's that posts to `url`.
	async fn end_webhooks(&self, url: &Url) -> Result {
		let url = url.to_string();
		let mut held = Vec::new();
		let mut page = None;
		loop {
			let found = self
				.search::<WireWebhook>(
					"list webhooks",
					"Webhook",
					&default(),
					page.as_ref(),
				)
				.await?;
			held.extend(found.items.into_iter().filter(|webhook| {
				webhook.address == url
					&& DeputyHook::TOPICS.contains(&webhook.topic.as_str())
			}));
			page = found.next;
			if page.is_none() {
				break;
			}
		}
		for webhook in held {
			let path = format!("v1/resource/Webhook/{}", webhook.id.as_str());
			self.api
				.send("end a webhook", Request::delete(path), Resend::Safe)
				.await?;
		}
		OK
	}
}
