//! [`StripeReader`], what a reply of Stripe's means.
use beet::prelude::*;

/// Reads a refusal as Stripe [words one](https://docs.stripe.com/api/errors),
/// by its code before its status.
#[derive(Debug, Default, Clone, Copy)]
pub struct StripeReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	error: RefusalError,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusalError {
	r#type: SmolStr,
	code: Option<SmolStr>,
	/// Why a card's issuer said no.
	decline_code: Option<SmolStr>,
	message: Option<String>,
	param: Option<SmolStr>,
}

impl StripeReader {
	/// The code of an id nothing has, whether in a path or a parameter.
	pub(crate) const MISSING: &'static str = "resource_missing";

	/// `message` less any key in it, which Stripe quotes the ends of.
	fn scrub(message: &str) -> String {
		message
			.split(' ')
			.map(|word| {
				let is_key = ["sk_", "rk_", "pk_", "whsec_"]
					.iter()
					.any(|prefix| word.contains(prefix));
				if is_key { "[redacted]" } else { word }
			})
			.collect::<Vec<_>>()
			.join(" ")
	}
}

impl ReplyReader for StripeReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let error = serde_json::from_slice::<Refusal>(body)
			.unwrap_or_default()
			.error;
		let code = error.code.unwrap_or_default();
		failure.kind = match (status.as_u16(), code.as_str()) {
			(_, Self::MISSING) => ApiFailureKind::NotFound,
			// an earlier request under this key is still at work
			(_, "idempotency_key_in_use") => ApiFailureKind::Unavailable,
			// a 429 for a lock another request holds, which waiting frees
			(_, "lock_timeout") => ApiFailureKind::Throttled,
			(403, "account_invalid" | "action_blocked") => {
				ApiFailureKind::Forbidden
			}
			(403, _) => ApiFailureKind::MissingScope,
			// something of Stripe's own it depends on failed
			(424, _) => ApiFailureKind::Unavailable,
			_ if error.r#type == "idempotency_error" => {
				ApiFailureKind::Conflict
			}
			_ => failure.kind,
		};
		failure.code = match error.decline_code {
			Some(decline) if !code.is_empty() => {
				format!("{code}/{decline}").into()
			}
			_ => code,
		};
		if let Some(message) = error.message {
			failure.message = Self::scrub(&message);
		}
		failure.field = error.param;
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		StripeReader
			.read(
				"refund",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_code_before_a_status() {
		for (status, code, kind) in [
			(400, "resource_missing", ApiFailureKind::NotFound),
			(404, "resource_missing", ApiFailureKind::NotFound),
			(409, "idempotency_key_in_use", ApiFailureKind::Unavailable),
			(429, "rate_limit", ApiFailureKind::Throttled),
			(403, "action_blocked", ApiFailureKind::Forbidden),
			(403, "", ApiFailureKind::MissingScope),
			(400, "parameter_invalid_empty", ApiFailureKind::Invalid),
			(402, "card_declined", ApiFailureKind::Unknown),
		] {
			let failure =
				read(status, &format!(r#"{{"error": {{"code": "{code}"}}}}"#));
			(failure.kind, failure.code.as_str()).xpect_eq((kind, code));
		}
		read(400, r#"{"error": {"type": "idempotency_error"}}"#)
			.kind
			.xpect_eq(ApiFailureKind::Conflict);
	}

	/// Even the ends of a key are nobody's to read in a log.
	#[beet::test]
	fn quotes_no_part_of_a_key() {
		read(
			401,
			r#"{"error": {"message": "Invalid API Key provided: rk_test_*****mock",
			"type": "invalid_request_error"}}"#,
		)
		.message
		.xpect_eq("Invalid API Key provided: [redacted]");
	}

	#[beet::test]
	fn names_the_parameter_and_the_decline() {
		let failure = read(
			402,
			r#"{"error": {"code": "card_declined", "param": "amount",
			"decline_code": "insufficient_funds"}}"#,
		);
		failure.field.xpect_eq(Some("amount".into()));
		failure.code.xpect_eq("card_declined/insufficient_funds");
	}
}
