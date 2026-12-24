//! [`InboxHook`], what Meta posts as somebody writes.
use super::link::*;
use super::platform::*;
use super::posts::*;
use crate::hook::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feed. A delivery holds the message, and neither its author's name
/// nor its files as the conversation has them
/// ([Webhooks](https://developers.facebook.com/documentation/business-messaging/messenger-platform/webhooks)).
pub(crate) struct InboxHook {
	inbox: MetaInbox,
	hook: MetaHook,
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

impl InboxHook {
	/// Told of as a person writes. Instagram tells of what the account itself
	/// says too, which wakes the feed and lands nothing.
	const FIELD: &'static str = "messages";

	/// The hook of `inbox`, `None` where `mount`'s account names no app, or not
	/// its secret.
	pub fn new(
		mount: &ProductMount,
		inbox: &MetaInbox,
	) -> Result<Option<Self>> {
		MetaHook::new(mount, inbox.platform().object, Self::FIELD)?
			.map(|hook| Self {
				inbox: inbox.clone(),
				hook,
			})
			.xok()
	}

	/// Whether `body` tells of the Page or the account `id`, an app hearing of
	/// each it is subscribed to at one address.
	fn tells_of(
		platform: &InboxPlatform,
		body: &[u8],
		id: &str,
	) -> Result<bool> {
		let delivery = serde_json::from_slice::<Delivery>(body)?;
		(delivery.object == platform.object
			&& delivery.entry.iter().any(|entry| entry.id == id))
		.xok()
	}

	/// Have the app told of the Page or the account, with whatever it hears of
	/// there already
	/// ([Page subscribed apps](https://developers.facebook.com/docs/graph-api/reference/page/subscribed_apps),
	/// [an Instagram account's](https://developers.facebook.com/documentation/instagram-platform/webhooks/setup#unified-login)).
	async fn subscribe(inbox: &MetaInbox, app_id: &str) -> Result {
		#[derive(Deserialize)]
		struct Answer {
			data: Vec<Subscribed>,
		}
		/// What it holds is documented of a Page's alone.
		#[derive(Deserialize)]
		struct Subscribed {
			#[serde(default)]
			id: SmolStr,
			#[serde(default)]
			subscribed_fields: Vec<SmolStr>,
		}
		let path = inbox.edge("subscribed_apps").await?;
		let mut fields = inbox
			.graph()
			.send(
				"list subscribed apps",
				Request::get(path.clone()),
				Resend::Safe,
			)
			.await?
			.json::<Answer>()?
			.data
			.into_iter()
			.find(|subscribed| subscribed.id == app_id)
			.map(|subscribed| subscribed.subscribed_fields)
			.unwrap_or_default();
		if fields.iter().any(|field| field == Self::FIELD) {
			return OK;
		}
		fields.push(Self::FIELD.into());
		let request = Request::post(path)
			.with_param("subscribed_fields", &fields.join(","));
		inbox
			.graph()
			.send("subscribe app", request, Resend::Safe)
			.await?;
		OK
	}
}

impl ProductProvider for InboxHook {
	fn id(&self) -> &'static str { self.inbox.platform().product }
	fn describe(&self) -> String {
		format!("{} webhook", self.inbox.describe())
	}
}

impl ChangeHook for InboxHook {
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
			let owner = inbox.owner().await?;
			match Self::tells_of(inbox.platform(), &body, &owner.id)? {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	/// The app's one address for its Pages or its accounts, then the app on
	/// this one.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (inbox, hook) = (self.inbox.clone(), self.hook.clone());
		Box::pin(async move {
			let Some(dashboard) = inbox.platform().dashboard else {
				hook.register(&url, minted).await?;
				Self::subscribe(&inbox, hook.app_id()).await?;
				return None.xok();
			};
			let is_told = hook.is_told_at(&url).await?;
			Self::subscribe(&inbox, hook.app_id()).await?;
			if !is_told {
				bevybail!(
					"Meta takes this address in its dashboard alone: at \
					 https://developers.facebook.com/apps open the app, then \
					 {dashboard}, and give it `{url}`, the verify token kept \
					 as the secret `{}` and the field `{}`. Then register again",
					minted.secret(),
					Self::FIELD
				);
			}
			None.xok()
		})
	}

	/// The address alone, the app staying on the Page or the account for
	/// whatever else it does there.
	fn unregister(&self, url: Url) -> Reply {
		let (inbox, hook) = (self.inbox.clone(), self.hook.clone());
		Box::pin(async move {
			match inbox.platform().dashboard {
				None => hook.unregister(&url).await,
				Some(dashboard) if hook.is_held_at(&url).await? => bevybail!(
					"Meta ends this webhook in its dashboard alone: remove \
					 `{url}` at https://developers.facebook.com/apps, beneath \
					 {dashboard}"
				),
				Some(_) => OK,
			}
		})
	}
}
