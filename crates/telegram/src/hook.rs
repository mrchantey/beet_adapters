//! [`TelegramHook`], what is said as Telegram posts it.
use crate::link::*;
use crate::posts::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The bot's one [webhook](https://core.telegram.org/bots/api#setwebhook). While
/// it stands nothing may be asked for, and a delivery holds the update itself,
/// so it lands as the feed would have landed it.
pub(crate) struct TelegramHook(pub TelegramLink);

impl TelegramHook {
	/// Where updates are posted now, `None` where they are asked for, by
	/// <https://core.telegram.org/bots/api#getwebhookinfo>.
	async fn address(link: &TelegramLink) -> Result<Option<SmolStr>> {
		#[derive(Deserialize)]
		struct Info {
			url: SmolStr,
		}
		let info = link
			.client()
			.call::<Info>("getWebhookInfo", &json!({}), Resend::Safe)
			.await?;
		Some(info.url).filter(|url| !url.is_empty()).xok()
	}
}

impl ProductProvider for TelegramHook {
	fn id(&self) -> &'static str { Telegram::ID }
	fn describe(&self) -> String { format!("{} webhook", self.0.describe()) }
}

impl ChangeHook for TelegramHook {
	fn resources(&self) -> Vec<SmolStr> { vec![TelegramPosts::RESOURCE.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Token {
			field: HookField::header("x-telegram-bot-api-secret-token"),
			secret: minted,
		}
	}

	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let link = self.0.clone();
		Box::pin(async move {
			let update = serde_json::from_slice(&body)?;
			HookDelivery::Changes(link.changes(vec![update]).await?).xok()
		})
	}

	/// One address is all a bot has, so another's is never taken.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let link = self.0.clone();
		Box::pin(async move {
			let url = url.to_string();
			if let Some(held) = Self::address(&link).await?
				&& held != url
			{
				bevybail!(
					"Telegram posts what this bot hears to {held}, and a bot \
					 has one such address: unregister it there first, or call \
					 https://core.telegram.org/bots/api#deletewebhook"
				);
			}
			let secret = minted
				.get()
				.await?
				.ok_or_else(|| bevyhow!("no secret to prove a delivery by"))?;
			link.client()
				.call::<bool>(
					"setWebhook",
					&json!({
						"url": url,
						"secret_token": secret.expose(),
						"allowed_updates": TelegramPosts::UPDATES,
						// one at a time keeps what is said in order
						"max_connections": 1,
					}),
					Resend::Safe,
				)
				.await?;
			None.xok()
		})
	}

	/// What waits to be told is kept, for whoever asks next.
	fn unregister(&self, url: Url) -> Reply {
		let link = self.0.clone();
		Box::pin(async move {
			if Self::address(&link).await? == Some(url.to_string().into()) {
				link.client()
					.call::<bool>("deleteWebhook", &json!({}), Resend::Safe)
					.await?;
			}
			OK
		})
	}
}
