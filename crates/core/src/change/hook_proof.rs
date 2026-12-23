//! Whether a delivery came from its vendor, checked over the raw bytes and in
//! constant time.
use crate::prelude::*;
use base64::Engine;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::GeneralPurpose;
use base64::engine::GeneralPurposeConfig;
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// What a delivery's proof came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookTrust {
	/// The vendor sent these very bytes.
	Proven,
	/// Its vendor proves nothing, so it may only wake a feed.
	Unproven,
	/// It is not what the vendor would send, so it is answered `401`.
	Refused,
}

impl HookProof {
	/// Check a delivery that arrived at `arrived`, `url` being what the vendor
	/// was given to post to.
	///
	/// ## Errors
	/// Errors where the secret cannot be read, never where the proof fails.
	pub async fn check(
		&self,
		parts: &RequestParts,
		body: &Bytes,
		url: &str,
		arrived: Timestamp,
	) -> Result<HookTrust> {
		let holds = match self {
			Self::Unproven => return Ok(HookTrust::Unproven),
			Self::Signed(signature) => {
				let secret = Self::secret(&signature.secret).await?;
				signature.holds(secret.expose(), parts, body, url, arrived)?
			}
			Self::StandardWebhooks(secret) => {
				let secret = Self::secret(secret).await?;
				StandardWebhook::holds(secret.expose(), parts, body, arrived)?
			}
			Self::Token { field, secret } => {
				let secret = Self::secret(secret).await?;
				field.values(parts).iter().any(|value| {
					digest_ext::constant_time_eq(
						value.as_bytes(),
						secret.expose().as_bytes(),
					)
				})
			}
			Self::Checked(verifier) => {
				verifier
					.verify(parts.clone(), body.clone(), arrived)
					.await?
			}
		};
		match holds {
			true => HookTrust::Proven,
			false => HookTrust::Refused,
		}
		.xok()
	}

	/// The value of `secret`. An empty one is refused, since every signature
	/// under it could be forged.
	async fn secret(secret: &StoredSecret) -> Result<SecretValue> {
		secret
			.get()
			.await?
			.filter(|value| !value.expose().is_empty())
			.ok_or_else(|| {
				bevyhow!(
					"no secret at {}, so no webhook can be proven",
					secret.describe()
				)
			})
	}
}

impl HookSignature {
	fn holds(
		&self,
		secret: &str,
		parts: &RequestParts,
		body: &Bytes,
		url: &str,
		arrived: Timestamp,
	) -> Result<bool> {
		// 1. the time it claims, where the vendor signs one
		let signed_at = match &self.timestamp {
			None => None,
			Some(time) => match time.read(parts, arrived) {
				Some(text) => Some(text),
				None => return Ok(false),
			},
		};
		// 2. the bytes it covers
		let mut message = Vec::new();
		for piece in &self.covers {
			match piece {
				HookPiece::Method => message
					.extend_from_slice(parts.method().as_str().as_bytes()),
				HookPiece::Url => message.extend_from_slice(url.as_bytes()),
				HookPiece::Timestamp => match &signed_at {
					Some(text) => message.extend_from_slice(text.as_bytes()),
					None => bevybail!(
						"a webhook's signature covers a time its adapter does \
						 not say where to find"
					),
				},
				HookPiece::Header(name) => {
					match parts.headers.first_raw(name) {
						Some(value) => {
							message.extend_from_slice(value.as_bytes())
						}
						None => return Ok(false),
					}
				}
				HookPiece::Body => message.extend_from_slice(body),
				HookPiece::Literal(text) => {
					message.extend_from_slice(text.as_bytes())
				}
			}
		}
		// 3. any one of the signatures sent, two being sent as a secret rolls
		let key = self.algorithm.key(secret)?;
		self.signature
			.values(parts)
			.iter()
			.filter_map(|value| self.encoding.decode(value))
			.any(|signature| self.algorithm.verify(&key, &message, &signature))
			.xok()
	}
}

impl HookTime {
	/// The time as its field writes it, `None` where it is missing, is no time
	/// or is further than `within` from `arrived`.
	fn read(
		&self,
		parts: &RequestParts,
		arrived: Timestamp,
	) -> Option<SmolStr> {
		let text = self.field.values(parts).into_iter().next()?;
		let number = text.parse::<i64>().ok()?;
		let millis = match self.millis {
			true => number,
			false => number.checked_mul(1_000)?,
		};
		let apart = arrived.millis().abs_diff(millis);
		(u128::from(apart) <= self.within.as_millis()).then_some(text)
	}
}

impl HookField {
	/// Every value sent under this field: the whole header, or each part of it
	/// named `key`.
	fn values(&self, parts: &RequestParts) -> Vec<SmolStr> {
		let Some(header) = parts.headers.first_raw(&self.header) else {
			return Vec::new();
		};
		match &self.key {
			None => vec![header.trim().into()],
			Some(key) => header
				.split([',', ';', ' '])
				.filter_map(|part| part.trim().split_once('='))
				.filter(|(name, _)| name == key)
				.map(|(_, value)| value.into())
				.collect(),
		}
	}
}

impl HookAlgorithm {
	/// The key `secret` writes: its own bytes, or a public key's from hex.
	fn key(&self, secret: &str) -> Result<Vec<u8>> {
		match self {
			Self::HmacSha256 | Self::HmacSha1 => {
				secret.as_bytes().to_vec().xok()
			}
			Self::Ed25519 => {
				digest_ext::from_hex(secret.trim()).map_err(|_| {
					bevyhow!("a webhook's public key is written in hex")
				})
			}
		}
	}

	fn verify(&self, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
		match self {
			Self::HmacSha256 => HmacSha256::verify(key, message, signature),
			Self::HmacSha1 => HmacSha1::verify(key, message, signature),
			Self::Ed25519 => Ed25519::verify(key, message, signature),
		}
	}
}

impl HookEncoding {
	/// The bytes `text` writes, `None` where it is not this encoding.
	fn decode(&self, text: &str) -> Option<Vec<u8>> {
		match self {
			Self::Hex => digest_ext::from_hex(text).ok(),
			Self::Base64 => Self::from_base64(text),
		}
	}

	/// The bytes `text` writes in base64, in either alphabet and padded or not.
	fn from_base64(text: &str) -> Option<Vec<u8>> {
		const CONFIG: GeneralPurposeConfig = GeneralPurposeConfig::new()
			.with_decode_padding_mode(DecodePaddingMode::Indifferent)
			.with_decode_allow_trailing_bits(true);
		let alphabet = match text.contains(['-', '_']) {
			true => &alphabet::URL_SAFE,
			false => &alphabet::STANDARD,
		};
		GeneralPurpose::new(alphabet, CONFIG).decode(text).ok()
	}
}

/// The Standard Webhooks scheme.
struct StandardWebhook;

impl StandardWebhook {
	fn holds(
		secret: &str,
		parts: &RequestParts,
		body: &Bytes,
		arrived: Timestamp,
	) -> Result<bool> {
		// `svix-` is what the scheme's headers were first called
		let field = |name: &str| {
			["webhook", "svix"].iter().find_map(|prefix| {
				parts.headers.first_raw(&format!("{prefix}-{name}"))
			})
		};
		let (Some(id), Some(time), Some(signatures)) =
			(field("id"), field("timestamp"), field("signature"))
		else {
			return Ok(false);
		};
		// the time it claims
		let Some(millis) = time
			.parse::<i64>()
			.ok()
			.and_then(|secs| secs.checked_mul(1_000))
		else {
			return Ok(false);
		};
		let apart = arrived.millis().abs_diff(millis);
		if u128::from(apart) > HookTime::WITHIN.as_millis() {
			return Ok(false);
		}
		// any of its signatures, a `v1a` being another algorithm's
		let key = HookEncoding::from_base64(
			secret.trim().trim_start_matches("whsec_"),
		)
		.ok_or_else(|| {
			bevyhow!("a Standard Webhooks secret is `whsec_` and base64")
		})?;
		let mut message = format!("{id}.{time}.").into_bytes();
		message.extend_from_slice(body);
		signatures
			.split_whitespace()
			.filter_map(|signature| signature.strip_prefix("v1,"))
			.filter_map(HookEncoding::from_base64)
			.any(|signature| HmacSha256::verify(&key, &message, &signature))
			.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use base64::prelude::BASE64_STANDARD;

	const URL: &str = "https://example.com/changes/hook/shop";
	const NOW: Timestamp = Timestamp::UNIX_EPOCH;

	fn stored(value: &str) -> StoredSecret {
		let secret = SecretRef::new("hook");
		StoredSecret::new(
			SecretStore::new(
				MemorySecretStore::default().with_value(&secret, &value.into()),
			),
			secret,
		)
	}

	fn delivery(headers: &[(&str, &str)]) -> RequestParts {
		let mut parts = RequestParts::post("/changes/hook/shop");
		for (name, value) in headers {
			parts.headers_mut().set_raw(*name, *value);
		}
		parts
	}

	/// As Stripe signs: `t.body`, the time and signature in one header.
	fn timed() -> HookProof {
		HookProof::Signed(HookSignature {
			secret: stored("key"),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Hex,
			signature: HookField::part("x-signature", "v1"),
			timestamp: Some(HookTime {
				field: HookField::part("x-signature", "t"),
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

	fn sign(time: i64, body: &str) -> String {
		let mac = HmacSha256::sign(b"key", format!("{time}.{body}").as_bytes());
		format!("t={time},v1=00,v1={}", digest_ext::to_hex(&mac))
	}

	async fn check(
		proof: &HookProof,
		header: &str,
		body: &'static str,
	) -> HookTrust {
		proof
			.check(
				&delivery(&[("x-signature", header)]),
				&Bytes::from_static(body.as_bytes()),
				URL,
				NOW,
			)
			.await
			.unwrap()
	}

	#[beet::test]
	async fn a_signature_covers_its_bytes_and_time() {
		let proof = timed();
		check(&proof, &sign(0, "paid"), "paid")
			.await
			.xpect_eq(HookTrust::Proven);
		// a byte changed
		check(&proof, &sign(0, "paid"), "pain")
			.await
			.xpect_eq(HookTrust::Refused);
		// signed long ago
		check(&proof, &sign(-600, "paid"), "paid")
			.await
			.xpect_eq(HookTrust::Refused);
		// unsigned
		check(&proof, "", "paid").await.xpect_eq(HookTrust::Refused);
	}

	/// As Trello signs: the body, then the url it was given.
	#[beet::test]
	async fn a_signature_covers_its_url() {
		let proof = HookProof::Signed(HookSignature {
			secret: stored("key"),
			algorithm: HookAlgorithm::HmacSha256,
			encoding: HookEncoding::Hex,
			signature: HookField::header("x-signature"),
			timestamp: None,
			covers: vec![HookPiece::Body, HookPiece::Url],
		});
		let mac = HmacSha256::sign(b"key", format!("paid{URL}").as_bytes());
		check(&proof, &digest_ext::to_hex(&mac), "paid")
			.await
			.xpect_eq(HookTrust::Proven);
		let mac = HmacSha256::sign(b"key", b"paidhttps://example.com/other");
		check(&proof, &digest_ext::to_hex(&mac), "paid")
			.await
			.xpect_eq(HookTrust::Refused);
	}

	#[beet::test]
	async fn a_token_is_compared_whole() {
		let proof = HookProof::Token {
			field: HookField::header("x-signature"),
			secret: stored("hush"),
		};
		check(&proof, "hush", "").await.xpect_eq(HookTrust::Proven);
		check(&proof, "hus", "").await.xpect_eq(HookTrust::Refused);
		check(&HookProof::Unproven, "hush", "")
			.await
			.xpect_eq(HookTrust::Unproven);
	}

	/// An empty secret would let anybody sign.
	#[beet::test]
	async fn an_empty_secret_proves_nothing() {
		HookProof::Token {
			field: HookField::header("x-signature"),
			secret: stored(""),
		}
		.check(&delivery(&[]), &Bytes::new(), URL, NOW)
		.await
		.unwrap_err()
		.to_string()
		.xpect_contains("no secret");
	}

	#[beet::test]
	async fn standard_webhooks() {
		// `whsec_` and the base64 of `key`
		let proof = HookProof::StandardWebhooks(stored("whsec_a2V5"));
		let mac = HmacSha256::sign(b"key", b"id1.0.paid");
		let signature = BASE64_STANDARD.encode(mac);
		let parts = |id: &str| {
			delivery(&[
				("webhook-id", id),
				("webhook-timestamp", "0"),
				("webhook-signature", &format!("v1,AAAA v1,{signature}")),
			])
		};
		let body = Bytes::from_static(b"paid");
		proof
			.check(&parts("id1"), &body, URL, NOW)
			.await
			.unwrap()
			.xpect_eq(HookTrust::Proven);
		proof
			.check(&parts("id2"), &body, URL, NOW)
			.await
			.unwrap()
			.xpect_eq(HookTrust::Refused);
	}

	#[beet::test]
	fn reads_base64() {
		let decode = HookEncoding::from_base64;
		decode("a2V5").xpect_eq(Some(b"key".to_vec()));
		decode("a2U=").xpect_eq(Some(b"ke".to_vec()));
		decode("a2U").xpect_eq(Some(b"ke".to_vec()));
		decode("-_8").xpect_eq(decode("+/8="));
		decode("a").xpect_none();
		decode("a b").xpect_none();
		let mac = HmacSha256::sign(b"key", b"paid");
		decode(&BASE64_STANDARD.encode(mac)).xpect_eq(Some(mac.to_vec()));
	}
}
