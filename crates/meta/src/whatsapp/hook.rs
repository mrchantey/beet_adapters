//! [`WhatsAppHook`], the one way a message comes.
use super::number::*;
use super::product::*;
use super::types::*;
use crate::hook::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Lands what a delivery says, there being no call that asks what was said
/// ([Webhooks](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/overview)).
pub(super) struct WhatsAppHook {
	pub number: WhatsAppNumber,
	pub hook: MetaHook,
	pub business_account_id: Option<SmolStr>,
}

impl WhatsAppHook {
	/// What an app hears of its numbers by.
	pub const OBJECT: &'static str = "whatsapp_business_account";
	/// Messages, and what became of those sent.
	pub const FIELD: &'static str = "messages";

	/// Everything `body` says of `number`.
	fn changes(number: &WhatsAppNumber, body: &[u8]) -> Result<Vec<Change>> {
		let delivery = serde_json::from_slice::<WhatsAppDelivery>(body)?;
		let mut changes = Vec::new();
		if delivery.object != Self::OBJECT {
			return changes.xok();
		}
		let told = delivery
			.entry
			.into_iter()
			.flat_map(|entry| entry.changes)
			.filter(|change| change.field == Self::FIELD);
		for change in told {
			let told = WhatsAppValue::deserialize(change.value)?;
			// another number of the same app
			if told.metadata.phone_number_id == number.id {
				changes.extend(number.changes(told));
			}
		}
		changes.xok()
	}

	/// Refuse a number or an account whose webhooks go somewhere else than
	/// `url`: the number's override would have ours hear nothing, and
	/// subscribing the app removes the account's
	/// ([Webhook overrides](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/override)).
	async fn check_override(number: &WhatsAppNumber, url: &Url) -> Result {
		#[derive(Deserialize)]
		struct Answer {
			#[serde(default)]
			webhook_configuration: Addresses,
		}
		/// The overrides, the number's before the account's.
		#[derive(Default, Deserialize)]
		struct Addresses {
			phone_number: Option<SmolStr>,
			whatsapp_business_account: Option<SmolStr>,
		}
		let request = Request::get(number.id.as_str())
			.with_param("fields", "webhook_configuration");
		let held = number
			.graph
			.send("get webhook address", request, Resend::Safe)
			.await?
			.json::<Answer>()?
			.webhook_configuration;
		let told = [held.phone_number, held.whatsapp_business_account]
			.into_iter()
			.flatten()
			.find(|told| !told.is_empty() && *told != url.to_string());
		match told {
			Some(told) => bevybail!(
				"the number or its account has Meta post to {told}, not to \
				 the app's own: remove that override first, at \
				 https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/override"
			),
			None => OK,
		}
	}

	/// Have the app told of the account
	/// ([Subscribed apps](https://developers.facebook.com/docs/graph-api/reference/whats-app-business-account/subscribed_apps)).
	async fn subscribe(number: &WhatsAppNumber, account: &str) -> Result {
		let request = Request::post(format!("{account}/subscribed_apps"));
		// the same again changes nothing
		number
			.graph
			.send("subscribe app", request, Resend::Safe)
			.await?;
		OK
	}
}

impl ProductProvider for WhatsAppHook {
	fn id(&self) -> &'static str { WhatsApp::ID }
	fn describe(&self) -> String {
		format!("{} webhook", self.number.describe())
	}
}

impl ChangeHook for WhatsAppHook {
	fn resources(&self) -> Vec<SmolStr> { vec![WhatsApp::POSTS.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		self.hook.proof(minted)
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let number = self.number.clone();
		Box::pin(async move {
			match MetaHook::handshake(&parts) {
				Some(answer) => answer,
				None => HookDelivery::Changes(Self::changes(&number, &body)?),
			}
			.xok()
		})
	}

	/// The app's one address for its WhatsApp accounts, then the app on this
	/// one.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (number, hook) = (self.number.clone(), self.hook.clone());
		let account = self.business_account_id.clone();
		Box::pin(async move {
			let account = account.ok_or_else(|| {
				bevyhow!(
					"`<WhatsApp/>` needs its `business_account_id` for Meta to \
					 be asked to tell of it"
				)
			})?;
			Self::check_override(&number, &url).await?;
			hook.register(&url, minted).await?;
			Self::subscribe(&number, &account).await?;
			None.xok()
		})
	}

	/// The address alone, the app staying on the account for whatever else it
	/// does there.
	fn unregister(&self, url: Url) -> Reply {
		let hook = self.hook.clone();
		Box::pin(async move { hook.unregister(&url).await })
	}
}
