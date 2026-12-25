//! [`LineHook`], the one way a message comes.
use crate::link::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The channel's one [webhook](https://developers.line.biz/en/docs/messaging-api/receiving-messages/),
/// LINE having no call that asks what was said.
pub(crate) struct LineHook {
	pub link: LineLink,
	/// The channel secret.
	pub secret: StoredSecret,
}

/// Where LINE posts, by
/// [Get webhook endpoint information](https://developers.line.biz/en/reference/messaging-api/#get-webhook-endpoint-information).
#[derive(Deserialize)]
struct LineEndpoint {
	endpoint: SmolStr,
	/// Whether "Use webhook" is on.
	active: bool,
}

impl LineHook {
	const PATH: &'static str = "v2/bot/channel/webhook/endpoint";
	/// Where "Use webhook" is, which no call turns.
	const CONSOLE: &'static str = "\"Use webhook\" on the channel's Messaging \
		API tab at https://developers.line.biz/console/";

	/// `None` where the channel was never given one.
	async fn endpoint(link: &LineLink) -> Result<Option<LineEndpoint>> {
		let request = Request::get(Self::PATH);
		link.client()
			.call::<LineEndpoint>("get webhook", request, Resend::Safe)
			.await
			.xmap(LineLink::known)
	}
}

impl ProductProvider for LineHook {
	fn id(&self) -> &'static str { Line::ID }
	fn describe(&self) -> String { format!("{} webhook", self.link.describe()) }
}

impl ChangeHook for LineHook {
	fn resources(&self) -> Vec<SmolStr> { vec![Line::POSTS.into()] }

	/// By [Verify webhook signature](https://developers.line.biz/en/docs/messaging-api/verify-webhook-signature/),
	/// which signs no time.
	fn proof(&self, _: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.secret.clone(),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Base64,
			signature: HookField::header("x-line-signature"),
			timestamp: None,
			covers: vec![HookPiece::Body],
		})
	}

	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let link = self.link.clone();
		Box::pin(async move {
			let delivery = serde_json::from_slice::<LineDelivery>(&body)?;
			HookDelivery::Changes(link.changes(delivery).await?).xok()
		})
	}

	/// One address is all a channel has, so one in use elsewhere is never
	/// taken.
	///
	/// # Errors
	/// Errors also where the address was taken and "Use webhook" is off, so
	/// that nothing would come, or where LINE does not show it yet, a change
	/// taking up to a minute
	/// ([Set webhook endpoint URL](https://developers.line.biz/en/reference/messaging-api/#set-webhook-endpoint-url)).
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let link = self.link.clone();
		Box::pin(async move {
			let url = url.to_string();
			if let Some(held) = Self::endpoint(&link).await?
				&& held.active
				&& held.endpoint != url
			{
				bevybail!(
					"LINE posts what this channel hears to {}, and a channel \
					 has one such address: turn off {} for it to be given \
					 another",
					held.endpoint,
					Self::CONSOLE
				);
			}
			let request = Request::put(Self::PATH)
				.with_json_body(&json!({ "endpoint": url }))?;
			link.client()
				.call::<Json>("set webhook", request, Resend::Safe)
				.await?;
			match Self::endpoint(&link).await? {
				Some(held) if held.endpoint == url => match held.active {
					true => None.xok(),
					false => bevybail!(
						"LINE holds {url} and posts nothing to it until {} is \
						 on: turn it on, then register again",
						Self::CONSOLE
					),
				},
				_ => bevybail!(
					"LINE has been given {url} and does not show it yet, a \
					 change taking up to a minute: register again"
				),
			}
		})
	}

	/// LINE has no call for it, so this only says so where it still posts to
	/// `url`.
	fn unregister(&self, url: Url) -> Reply {
		let link = self.link.clone();
		Box::pin(async move {
			match Self::endpoint(&link).await? {
				Some(held)
					if held.active && held.endpoint == url.to_string() =>
				{
					bevybail!(
						"LINE posts to {url} until {} is turned off, no call \
						 of its own ending it",
						Self::CONSOLE
					)
				}
				_ => OK,
			}
		})
	}
}
