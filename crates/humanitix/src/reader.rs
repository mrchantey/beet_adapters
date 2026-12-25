//! [`HumanitixReader`], what a reply of Humanitix's means.
use beet::prelude::*;

/// Reads a refusal by its status, and by the
/// [code](https://developer.humanitix.com/v1/documentation/json) in its body.
#[derive(Debug, Default, Clone, Copy)]
pub struct HumanitixReader;

impl HumanitixReader {
	/// The code of an account that no other key would open.
	pub(crate) const DISABLED: &'static str = "account_disabled";
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: SmolStr,
	message: String,
}

impl ReplyReader for HumanitixReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let kind = match refusal.code.as_str() {
			"api_key_malformed" => ApiFailureKind::Unauthorized,
			// a `401` too
			Self::DISABLED => ApiFailureKind::Forbidden,
			// a `401` too, of another host's event
			"event_not_in_reach" => ApiFailureKind::NotFound,
			"scope_required" => ApiFailureKind::MissingScope,
			// ten in a day, where the other `429` is of a minute
			"transfer_limit_reached" => ApiFailureKind::QuotaSpent,
			_ => failure.kind,
		};
		ApiFailure {
			// said by a header, or else
			// [a minute](https://developer.humanitix.com/guides/overview.md)
			retry_at: match kind {
				ApiFailureKind::Throttled => failure.retry_at.or_else(|| {
					Some(Timestamp::now() + Duration::from_secs(60))
				}),
				_ => failure.retry_at,
			},
			kind,
			message: match refusal.message.is_empty() {
				true => failure.message,
				false => refusal.message,
			},
			code: match refusal.code.is_empty() {
				true => failure.code,
				false => refusal.code,
			},
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, code: &str) -> ApiFailureKind {
		let body = format!(
			r#"{{"statusCode": {status}, "error": "", "code": "{code}", "message": "", "requestId": ""}}"#
		);
		HumanitixReader
			.read(
				"get event",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
			.kind
	}

	/// Codes the status alone would read as another thing.
	#[beet::test]
	fn reads_what_a_status_does_not_say() {
		for (status, code, kind) in [
			(400, "api_key_malformed", ApiFailureKind::Unauthorized),
			(401, "api_key_revoked", ApiFailureKind::Unauthorized),
			(401, "account_disabled", ApiFailureKind::Forbidden),
			(401, "event_not_in_reach", ApiFailureKind::NotFound),
			(403, "scope_required", ApiFailureKind::MissingScope),
			(
				403,
				"staff_verification_required",
				ApiFailureKind::Forbidden,
			),
			(409, "ticket_not_complete", ApiFailureKind::Conflict),
			(429, "rate_limited", ApiFailureKind::Throttled),
			(429, "transfer_limit_reached", ApiFailureKind::QuotaSpent),
		] {
			read(status, code).xpect_eq(kind);
		}
	}
}
