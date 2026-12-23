//! [`MessengerHook`], what Meta posts as somebody writes.
use crate::hook::*;
use crate::inbox::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feed. A delivery holds the message, and neither its author's name
/// nor its files as the conversation has them
/// ([Webhooks](https://developers.facebook.com/documentation/business-messaging/messenger-platform/webhooks)).
pub(super) struct MessengerHook {
	pub inbox: MetaInbox,
	pub hook: MetaHook,
}

/// A delivery, of which only whom it is about is read
/// ([Event notifications](https://developers.facebook.com/docs/graph-api/webhooks/getting-started#event-notifications)).
#[derive(Deserialize)]
struct Delivery {
	object: SmolStr,
	entry: Vec<DeliveryEntry>,
}

#[derive(Deserialize)]
struct DeliveryEntry {
	id: SmolStr,
}

impl MessengerHook {
	/// What an app hears of its Pages by.
	pub const OBJECT: &'static str = "page";
	/// Told of as a person writes, and not as the Page does.
	pub const FIELD: &'static str = "messages";

	/// Whether `body` tells of the Page `id`, an app hearing of each it is
	/// installed on at one address.
	fn tells_of(body: &[u8], id: &str) -> Result<bool> {
		let delivery = serde_json::from_slice::<Delivery>(body)?;
		(delivery.object == Self::OBJECT
			&& delivery.entry.iter().any(|entry| entry.id == id))
		.xok()
	}

	/// Install the app on the Page, with whatever it hears of there already
	/// ([Page subscribed apps](https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps)).
	async fn install(inbox: &MetaInbox, app_id: &str) -> Result {
		#[derive(Deserialize)]
		struct Answer {
			data: Vec<Installed>,
		}
		#[derive(Deserialize)]
		struct Installed {
			id: SmolStr,
			#[serde(default)]
			subscribed_fields: Vec<SmolStr>,
		}
		const PATH: &str = "me/subscribed_apps";
		let mut fields = inbox
			.graph()
			.send("list installed apps", Request::get(PATH), Resend::Safe)
			.await?
			.json::<Answer>()?
			.data
			.into_iter()
			.find(|installed| installed.id == app_id)
			.map(|installed| installed.subscribed_fields)
			.unwrap_or_default();
		if fields.iter().any(|field| field == Self::FIELD) {
			return OK;
		}
		fields.push(Self::FIELD.into());
		let request = Request::post(PATH)
			.with_param("subscribed_fields", &fields.join(","));
		inbox
			.graph()
			.send("install app", request, Resend::Safe)
			.await?;
		OK
	}
}

impl ProductProvider for MessengerHook {
	fn id(&self) -> &'static str { Messenger::ID }
	fn describe(&self) -> String {
		format!("{} webhook", self.inbox.describe())
	}
}

impl ChangeHook for MessengerHook {
	fn resources(&self) -> Vec<SmolStr> { vec![InboxPosts::RESOURCE.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		self.hook.proof(minted)
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let inbox = self.inbox.clone();
		Box::pin(async move {
			if let Some(answer) = MetaHook::handshake(&parts) {
				return answer.xok();
			}
			let page = inbox.owner().await?;
			match Self::tells_of(&body, &page.id)? {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	/// The app's one address for its Pages, then the app on this Page.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (inbox, hook) = (self.inbox.clone(), self.hook.clone());
		Box::pin(async move {
			hook.register(&url, minted).await?;
			Self::install(&inbox, hook.app_id()).await?;
			None.xok()
		})
	}

	/// The address alone, the app staying on the Page for whatever else it does
	/// there.
	fn unregister(&self, url: Url) -> Reply {
		let hook = self.hook.clone();
		Box::pin(async move { hook.unregister(&url).await })
	}
}
