//! [`MailchimpHook`], what Mailchimp posts when an audience changes, by
//! [webhooks](https://mailchimp.com/developer/marketing/guides/sync-audience-data-webhooks/).
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Wakes the feeds of the audience a delivery speaks of, since it says neither
/// when a member was changed nor the contact's own id.
#[derive(Clone)]
pub(crate) struct MailchimpHook(pub MailchimpClient);

/// Proves a delivery by the key of the audience it names, Mailchimp making one
/// for each webhook and an audience having its own.
struct AudienceKeys {
	/// The secret each key is named after.
	minted: StoredSecret,
}

impl AudienceKeys {
	/// Where the key of `audience` is kept.
	fn key(minted: &StoredSecret, audience: &str) -> StoredSecret {
		let name = format!("{}-{audience}", minted.secret());
		StoredSecret::new(minted.store().clone(), SecretRef::new(name))
	}

	/// The audience a delivery names, `None` for what is no delivery. An id is
	/// letters and digits, and any other could name another secret.
	fn audience(body: &[u8]) -> Option<SmolStr> {
		let form = RequestParams::parse_query(core::str::from_utf8(body).ok()?);
		form.get("data[list_id]")
			.filter(|id| !id.is_empty())
			.filter(|id| id.chars().all(|char| char.is_ascii_alphanumeric()))
			.map(SmolStr::new)
	}
}

impl HookVerifier for AudienceKeys {
	/// `X-Mailchimp-Signature: t=<seconds>,v1=<hex>`, over the time, a stop and
	/// the body.
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		const HEADER: &str = "x-mailchimp-signature";
		let minted = self.minted.clone();
		Box::pin(async move {
			let Some(audience) = Self::audience(&body) else {
				return false.xok();
			};
			let key = Self::key(&minted, &audience);
			if key.get().await?.is_none() {
				return false.xok();
			}
			let signature = HookProof::Signed(HookSignature {
				secret: key,
				algorithm: HookAlgorithm::HmacSha256,
				encoding: HookEncoding::Hex,
				signature: HookField::part(HEADER, "v1"),
				timestamp: Some(HookTime {
					field: HookField::part(HEADER, "t"),
					millis: false,
					within: HookTime::WITHIN,
				}),
				covers: vec![
					HookPiece::Timestamp,
					HookPiece::Literal(".".into()),
					HookPiece::Body,
				],
			});
			// the address is no part of what is signed
			let trust = signature.check(&parts, &body, "", arrived).await?;
			(trust == HookTrust::Proven).xok()
		})
	}
}

impl MailchimpHook {
	/// The webhooks of `audience` at `url` and no other.
	async fn webhooks_at(
		&self,
		audience: &str,
		url: &str,
	) -> Result<Vec<SmolStr>> {
		let request =
			Request::get(MailchimpClient::beneath(audience, &["webhooks"])?);
		self.0
			.api
			.send("list webhooks", request, Resend::Safe)
			.await?
			.json::<WireWebhooks>()?
			.webhooks
			.into_iter()
			.filter(|webhook| webhook.url == url)
			.map(|webhook| webhook.id)
			.collect::<Vec<_>>()
			.xok()
	}

	async fn remove(&self, audience: &str, url: &str) -> Result {
		for webhook in self.webhooks_at(audience, url).await? {
			let request =
				Request::delete(MailchimpClient::beneath(audience, &[
					"webhooks", &webhook,
				])?);
			let answer = self
				.0
				.api
				.send("remove webhook", request, Resend::Safe)
				.await;
			// one gone already is as asked
			MailchimpClient::found(answer)?;
		}
		OK
	}

	/// A webhook of `audience` at `url`, its key kept, in place of any there
	/// was, since the key is told only as it is made.
	async fn replace(
		&self,
		audience: &str,
		url: &str,
		minted: &StoredSecret,
	) -> Result {
		self.remove(audience, url).await?;
		let request =
			Request::post(MailchimpClient::beneath(audience, &["webhooks"])?)
				.with_json_body(&json!({
				"url": url,
				"events": {
					"subscribe": true,
					"unsubscribe": true,
					"profile": true,
					"cleaned": true,
					"upemail": true,
					"campaign": false,
				},
				"sources": { "user": true, "admin": true, "api": true },
			}))?;
		let made = self
			.0
			.api
			.send("add webhook", request, Resend::Once {
				look: "register it again, which replaces it",
			})
			.await?
			.json::<WireWebhook>()?;
		let Some(value) = made.signing_secret else {
			bevybail!("Mailchimp gave its webhook no key to prove itself by");
		};
		let key = AudienceKeys::key(minted, audience);
		key.store()
			.overwrite(
				key.secret(),
				&value,
				Some("signs what Mailchimp posts of one audience"),
				None,
			)
			.await
	}
}

impl ProductProvider for MailchimpHook {
	fn id(&self) -> &'static str { self.0.id() }
	fn describe(&self) -> String { self.0.describe() }
}

impl ChangeHook for MailchimpHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![
			MailchimpClient::SUBSCRIPTIONS.into(),
			MailchimpClient::CONTACTS.into(),
		]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(AudienceKeys { minted }))
	}

	fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let client = self.0.clone();
		Box::pin(async move {
			let is_watched = match client.is_declared {
				false => true,
				true => {
					let watched = client.audience.get().await?.id;
					AudienceKeys::audience(&body) == Some(watched)
				}
			};
			match is_watched {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	/// Each audience there is now, one made later needing it asked again.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let url = url.to_string();
			for audience in this.0.watched().await? {
				this.replace(&audience, &url, &minted).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let url = url.to_string();
			for audience in this.0.watched().await? {
				this.remove(&audience, &url).await?;
			}
			OK
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn names_no_other_secret() {
		let audience = |body: &str| AudienceKeys::audience(body.as_bytes());
		audience("type=subscribe&data%5Blist_id%5D=a6b5da1054")
			.xpect_eq(Some("a6b5da1054".into()));
		audience("data[list_id]=a6b5da1054")
			.xpect_eq(Some("a6b5da1054".into()));
		for body in
			["", "type=subscribe", "data[list_id]=", "data[list_id]=a/b"]
		{
			audience(body).xpect_none();
		}
	}
}
