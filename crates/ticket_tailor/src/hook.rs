//! [`TicketTailorHook`], what Ticket Tailor posts as a ticket is sold or an
//! order changes, by its
//! [webhooks](https://developers.tickettailor.com/docs/webhook/introduction).
use crate::feed::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;

/// Lands the ticket a delivery holds as its feed would, and has an order's feed
/// look again, since that tells an order by how it differs.
pub(crate) struct TicketTailorHook {
	pub client: TicketTailorClient,
	/// The signing secret the account names.
	pub declared: Option<StoredSecret>,
}

/// Proves a delivery by its
/// [signature](https://developers.tickettailor.com/docs/webhook/security),
/// whose header is two parts read by their place, no page naming either.
struct TicketTailorProof(StoredSecret);

#[derive(Deserialize)]
struct Delivery {
	/// Upper case as a delivery is documented, and lower in the release log.
	event: SmolStr,
	#[serde(default)]
	payload: Json,
}

impl TicketTailorHook {
	const WHERE: &'static str = "Settings > API > Webhooks of its box office";
}

impl TicketTailorProof {
	const HEADER: &'static str = "tickettailor-webhook-signature";
	/// How old a delivery may be.
	const WITHIN: Duration = Duration::from_secs(5 * 60);

	/// Whether `header` signs `body` with any of `secrets`, not long before it
	/// arrived.
	fn holds(
		header: &str,
		secrets: &str,
		body: &[u8],
		arrived: Timestamp,
	) -> bool {
		// 1. the time and the signature, in that order
		let mut parts = header
			.split(',')
			.filter_map(|part| part.trim().split_once('='))
			.map(|(_, value)| value);
		let (Some(time), Some(signature)) = (parts.next(), parts.next()) else {
			return false;
		};
		let (Ok(secs), Ok(signature)) =
			(time.parse::<i64>(), digest_ext::from_hex(signature))
		else {
			return false;
		};
		// 2. a time long gone is one somebody kept
		if arrived.secs().abs_diff(secs) > Self::WITHIN.as_secs() {
			return false;
		}
		// 3. over the time and the body, nothing between them
		let mut message = time.as_bytes().to_vec();
		message.extend_from_slice(body);
		secrets.split_whitespace().any(|secret| {
			HmacSha256::verify(secret.as_bytes(), &message, &signature)
		})
	}
}

impl HookVerifier for TicketTailorProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let stored = self.0.clone();
		Box::pin(async move {
			let secrets = stored
				.get()
				.await?
				.filter(|secrets| !secrets.expose().trim().is_empty())
				.ok_or_else(|| {
					bevyhow!(
						"no secret at {}, so no webhook can be proven",
						stored.describe()
					)
				})?;
			parts
				.headers
				.first_raw(Self::HEADER)
				.is_some_and(|header| {
					Self::holds(header, secrets.expose(), &body, arrived)
				})
				.xok()
		})
	}
}

impl ProductProvider for TicketTailorHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for TicketTailorHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![ATTENDEES.into(), ORDERS.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(TicketTailorProof(
			self.declared.clone().unwrap_or(minted),
		)))
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			let Delivery { event, payload } =
				serde_json::from_slice::<Delivery>(&body)?;
			let event = event.to_ascii_uppercase();
			let kind = event.split('.').next().unwrap_or_default();
			match kind {
				"ISSUED_TICKET" => {
					match serde_json::from_value::<WireTicket>(payload) {
						Ok(ticket) if ticket.is_admission() => {
							HookDelivery::Changes(vec![Change::changed(
								ATTENDEES,
								ticket.id.clone(),
								ticket.changed().millis(),
							)])
						}
						Ok(_) => HookDelivery::Changes(Vec::new()),
						// its feed then reads what this does not say
						Err(_) => HookDelivery::Wake,
					}
				}
				"ORDER_V2" | "ORDER" => HookDelivery::Wake,
				// an event, a membership, a waitlist or a basket left behind
				_ => HookDelivery::Changes(Vec::new()),
			}
			.xok()
		})
	}

	/// Added by hand, no call doing so.
	fn register(&self, url: Url, _: StoredSecret) -> Reply<Option<Timestamp>> {
		let declared = self.declared.clone();
		Box::pin(async move {
			if let Some(secret) = &declared
				&& secret.get().await?.is_some()
			{
				// pasted already, and it lapses never
				return None.xok();
			}
			bevybail!(
				"Ticket Tailor takes a webhook only from its dashboard: in {}, \
				 add `{url}` once for each of the order and issued ticket \
				 events, then keep the shared secret it shows as the secret \
				 `hook_secret` names",
				Self::WHERE
			)
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		Box::pin(async move {
			bevybail!(
				"Ticket Tailor ends a webhook only from its dashboard: remove \
				 `{url}` in {}",
				Self::WHERE
			)
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The header by position whatever its parts are called, by any one of the
	/// secrets kept, and never one old or of other bytes.
	#[beet::test]
	fn proves_a_delivery() {
		let now = Timestamp::from_secs(1_800_000_000);
		let sign = |names: [&str; 2], secs: i64, secret: &str| {
			let mac = HmacSha256::sign(
				secret.as_bytes(),
				format!("{secs}watered").as_bytes(),
			);
			let [time, signature] = names;
			format!("{time}={secs},{signature}={}", digest_ext::to_hex(&mac))
		};
		let holds = |header: &str, secrets: &str, body: &[u8]| {
			TicketTailorProof::holds(header, secrets, body, now)
		};
		for names in [["t", "v1"], ["timestamp", "signature"], ["s", "s"]] {
			let good = sign(names, 1_800_000_000, "ABCD123");
			holds(&good, "ABCD123", b"watered").xpect_true();
			holds(&good, "EFGH456 ABCD123", b"watered").xpect_true();
			holds(&good, "EFGH456", b"watered").xpect_false();
			holds(&good, "", b"watered").xpect_false();
			holds(&good, "ABCD123", b"wilted").xpect_false();
		}
		let old = sign(["t", "v1"], 1_800_000_000 - 301, "ABCD123");
		holds(&old, "ABCD123", b"watered").xpect_false();
		for header in ["", "t=1800000000", "t=soon,v1=00", "1800000000,00"] {
			holds(header, "ABCD123", b"watered").xpect_false();
		}
	}
}
