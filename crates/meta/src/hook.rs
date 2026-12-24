//! [`MetaHook`], what an app's webhooks share, whichever product they tell of.
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The one address an app gives for each kind of thing it hears of, ie its
/// Pages
/// ([Subscriptions](https://developers.facebook.com/docs/graph-api/reference/v27.0/app/subscriptions)).
#[derive(Clone)]
pub(crate) struct MetaHook {
	/// Signs in as the app itself.
	app: ApiClient,
	app_id: SmolStr,
	app_secret: StoredSecret,
	/// The kind of thing, ie `page`.
	object: &'static str,
	/// What of it is told, ie `messages`.
	field: &'static str,
}

/// What an app hears of, and where.
#[derive(Deserialize)]
struct Subscription {
	object: SmolStr,
	callback_url: SmolStr,
	#[serde(default)]
	fields: Vec<SubscribedField>,
}

/// A field told of, a string by the reference's type of `fields`, and also read
/// where it is an object naming one.
#[derive(Deserialize)]
#[serde(untagged)]
enum SubscribedField {
	Name(SmolStr),
	Versioned { name: SmolStr },
}

impl SubscribedField {
	fn into_name(self) -> SmolStr {
		match self {
			Self::Name(name) | Self::Versioned { name } => name,
		}
	}
}

impl MetaHook {
	/// The hook of the app `mount`'s account names, `None` where it names no
	/// app, or not its secret.
	pub fn new(
		mount: &ProductMount,
		object: &'static str,
		field: &'static str,
	) -> Result<Option<Self>> {
		let account = mount.vendor::<MetaAccount>()?;
		let (Some(app_id), Some(app_secret)) =
			(account.app_id, account.app_secret)
		else {
			return None.xok();
		};
		// an app's own token is the two of them
		// (https://developers.facebook.com/documentation/facebook-login/guides/access-tokens#apptokens)
		let placement = KeyPlacement::Header {
			name: "authorization".into(),
			before: format!("Bearer {app_id}|").into(),
			after: default(),
		};
		Self {
			app: mount.keyed_api(
				Url::parse(MetaAccount::BASE)?,
				&app_secret,
				placement,
				MetaReader,
			)?,
			app_id,
			app_secret: mount.secret(&app_secret),
			object,
			field,
		}
		.xsome()
		.xok()
	}

	#[cfg(any(feature = "instagram", feature = "messenger"))]
	pub fn app_id(&self) -> &SmolStr { &self.app_id }

	fn path(&self) -> String { format!("{}/subscriptions", self.app_id) }

	/// Proves a delivery by the app's secret, and an address asked after by
	/// `minted`.
	pub fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(MetaProof {
			minted,
			signed: HookProof::Signed(HookSignature {
				secret: self.app_secret.clone(),
				algorithm: HookAlgorithm::HmacSha256,
				encoding: HookEncoding::Hex,
				signature: HookField::part("x-hub-signature-256", "sha256"),
				timestamp: None,
				covers: vec![HookPiece::Body],
			}),
		}))
	}

	/// What to answer Meta asking after an address, `None` for a delivery.
	pub fn handshake(parts: &RequestParts) -> Option<HookDelivery> {
		let challenge = parts.get_param(MetaProof::CHALLENGE)?;
		HookDelivery::Answer(Response::ok_text(challenge.to_string())).xsome()
	}

	async fn held(&self) -> Result<Option<Subscription>> {
		#[derive(Deserialize)]
		struct Answer {
			data: Vec<Subscription>,
		}
		self.app
			.send(
				"list subscriptions",
				Request::get(self.path()),
				Resend::Safe,
			)
			.await?
			.json::<Answer>()?
			.data
			.into_iter()
			.find(|held| held.object == self.object)
			.xok()
	}

	/// What the app hears of already at `url`, `None` where it hears nothing of
	/// this kind.
	///
	/// # Errors
	/// Errors where the app is told somewhere else already, there being one
	/// address and another machine's not ours to take.
	async fn told_at(&self, url: &str) -> Result<Option<Vec<SmolStr>>> {
		let Some(held) = self.held().await? else {
			return None.xok();
		};
		if held.callback_url != url {
			bevybail!(
				"the app has Meta post to {} already, and an app has one \
				 address: remove it in the dashboard, beneath Webhooks, or \
				 unregister it where it was registered",
				held.callback_url
			);
		}
		held.fields
			.into_iter()
			.map(SubscribedField::into_name)
			.collect::<Vec<_>>()
			.xsome()
			.xok()
	}

	/// Whether the app hears of the field at `url`, given in the dashboard.
	///
	/// # Errors
	/// Errors as [`register`](Self::register) does.
	#[cfg(any(feature = "instagram", feature = "messenger"))]
	pub async fn is_told_at(&self, url: &Url) -> Result<bool> {
		self.told_at(&url.to_string())
			.await?
			.is_some_and(|fields| {
				fields.iter().any(|field| field == self.field)
			})
			.xok()
	}

	/// Whether `url` is the app's address for this kind of thing.
	pub async fn is_held_at(&self, url: &Url) -> Result<bool> {
		self.held()
			.await?
			.is_some_and(|held| held.callback_url == url.to_string())
			.xok()
	}

	/// Have the app told at `url`, which Meta asks after before it answers.
	///
	/// # Errors
	/// Errors where the app is told somewhere else already.
	pub async fn register(&self, url: &Url, minted: StoredSecret) -> Result {
		let url = url.to_string();
		let mut fields = vec![SmolStr::new(self.field)];
		// those asked for otherwise go on
		fields.extend(
			self.told_at(&url)
				.await?
				.unwrap_or_default()
				.into_iter()
				.filter(|name| name != self.field),
		);
		let token = minted.get().await?.ok_or_else(|| {
			bevyhow!(
				"no secret at {}, so no address can be proven",
				minted.describe()
			)
		})?;
		let form = Multipart::default()
			.with_part(MultipartPart::field("object", self.object))
			.with_part(MultipartPart::field("callback_url", &url))
			.with_part(MultipartPart::field("fields", fields.join(",")))
			.with_part(MultipartPart::field("verify_token", token.expose()));
		let (content_type, body) = form.encode_form();
		let request = Request::post(self.path())
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		// the same again changes nothing
		self.app.send("subscribe", request, Resend::Safe).await?;
		OK
	}

	/// Have the app told no more at `url`, wherever else it is told going on.
	pub async fn unregister(&self, url: &Url) -> Result {
		if self.is_held_at(url).await? {
			let request =
				Request::delete(self.path()).with_param("object", self.object);
			self.app.send("unsubscribe", request, Resend::Safe).await?;
		}
		OK
	}
}

/// That a request is Meta's: a delivery by the signature over its body, and
/// one asking after an address by the secret it was given with it
/// ([Verification requests](https://developers.facebook.com/docs/graph-api/webhooks/getting-started#verification-requests)).
struct MetaProof {
	minted: StoredSecret,
	signed: HookProof,
}

impl MetaProof {
	const CHALLENGE: &'static str = "hub.challenge";
	const TOKEN: &'static str = "hub.verify_token";
}

impl HookVerifier for MetaProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let (minted, signed) = (self.minted.clone(), self.signed.clone());
		Box::pin(async move {
			// the signature covers no address, so nothing is proven of one
			if parts.get_param(Self::CHALLENGE).is_none() {
				let trust = signed.check(&parts, &body, "", arrived).await?;
				return (trust == HookTrust::Proven).xok();
			}
			let known = minted
				.get()
				.await?
				.filter(|known| !known.expose().is_empty());
			let (Some(known), Some(said)) =
				(known, parts.get_param(Self::TOKEN))
			else {
				return false.xok();
			};
			digest_ext::constant_time_eq(
				said.as_bytes(),
				known.expose().as_bytes(),
			)
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn reads_the_fields_told_of() {
		for fields in [
			json!(["feed"]),
			json!([{"name": "feed", "version": "v27.0"}]),
		] {
			serde_json::from_value::<Subscription>(json!({
				"object": "page",
				"callback_url": "https://us.example.com/changes/hook",
				"active": true,
				"fields": fields,
			}))
			.unwrap()
			.fields
			.into_iter()
			.map(SubscribedField::into_name)
			.collect::<Vec<_>>()
			.xpect_eq(vec![SmolStr::new("feed")]);
		}
	}
}
