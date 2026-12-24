//! [`AirtableReader`], what a reply of Airtable's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by the
/// [error](https://airtable.com/developers/web/api/errors) its body names,
/// which is a word alone or one with an explanation.
#[derive(Debug, Default, Clone, Copy)]
pub struct AirtableReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	error: Json,
}

impl AirtableReader {
	/// How long everything asked of a base is refused after one request too
	/// many, by [its limits](https://airtable.com/developers/web/api/rate-limits).
	/// No header says so.
	const PENALTY: Duration = Duration::from_secs(30);
}

impl ReplyReader for AirtableReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let error = serde_json::from_slice::<Refusal>(body)
			.unwrap_or_default()
			.error;
		let code = error.as_str().or_else(|| error["type"].as_str());
		let kind = match code {
			// a base, a table or a row, whichever the path names last
			Some("INVALID_PERMISSIONS_OR_MODEL_NOT_FOUND") => {
				ApiFailureKind::NotFound
			}
			Some("LIST_RECORDS_ITERATOR_NOT_AVAILABLE") => {
				ApiFailureKind::CursorExpired
			}
			// a month's calls are spent, by
			// https://support.airtable.com/docs/airtable-api-common-troubleshooting
			Some("PUBLIC_API_BILLING_LIMIT_EXCEEDED") => {
				ApiFailureKind::QuotaSpent
			}
			_ => failure.kind,
		};
		ApiFailure {
			kind,
			code: code.map_or(failure.code, SmolStr::new),
			message: error["message"]
				.as_str()
				.map_or(failure.message, ToString::to_string),
			retry_at: match kind {
				ApiFailureKind::Throttled => failure
					.retry_at
					.or_else(|| Some(Timestamp::now() + Self::PENALTY)),
				_ => failure.retry_at,
			},
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		AirtableReader
			.read(
				"list rows",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_an_error_of_either_shape() {
		let missing = read(404, r#"{"error": "NOT_FOUND"}"#);
		missing.kind.xpect_eq(ApiFailureKind::NotFound);
		missing.code.xpect_eq("NOT_FOUND");
		let refused = read(
			403,
			r#"{"error": {"type": "INVALID_PERMISSIONS_OR_MODEL_NOT_FOUND",
			"message": "Invalid permissions, or the model was not found."}}"#,
		);
		refused.kind.xpect_eq(ApiFailureKind::NotFound);
		refused.message.xpect_contains("Invalid permissions");
		read(
			422,
			r#"{"error": {"type": "LIST_RECORDS_ITERATOR_NOT_AVAILABLE"}}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::CursorExpired);
	}

	#[beet::test]
	fn a_spent_month_is_not_waited_out() {
		let spent = read(
			429,
			r#"{"error": {"type": "PUBLIC_API_BILLING_LIMIT_EXCEEDED"}}"#,
		);
		spent.kind.xpect_eq(ApiFailureKind::QuotaSpent);
		spent.retry_at.xpect_none();
	}

	/// One request too many is half a minute of refusals, which nothing says.
	#[beet::test]
	fn waits_out_a_throttle() {
		let failure = read(429, r#"{"error": "RATE_LIMIT_REACHED"}"#);
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		let wait =
			failure.retry_at.unwrap().millis() - Timestamp::now().millis();
		(25_000..=30_000).contains(&wait).xpect_true();
	}
}
