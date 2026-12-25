//! [`MatrixReader`], a homeserver's refusals.
use beet::prelude::*;

/// Reads the `{errcode, error}` of
/// <https://spec.matrix.org/latest/client-server-api/#standard-error-response>.
///
/// "Errors are generally best expressed by their error code rather than the
/// HTTP status code returned", but for `M_UNKNOWN`, which says to go by the
/// status.
pub(crate) struct MatrixReader;

#[derive(Deserialize)]
struct Refused {
	errcode: SmolStr,
	#[serde(default)]
	error: String,
	/// How long to wait where no `Retry-After` says.
	#[serde(default)]
	retry_after_ms: Option<u32>,
}

impl MatrixReader {
	/// The refusal of whatever the account may not do, and of a room it is not
	/// in, which is told no apart from one that is not there.
	pub const FORBIDDEN: &'static str = "M_FORBIDDEN";

	fn kind(code: &str) -> Option<ApiFailureKind> {
		match code {
			"M_MISSING_TOKEN" | "M_UNKNOWN_TOKEN" | "M_USER_LOCKED" => {
				ApiFailureKind::Unauthorized
			}
			Self::FORBIDDEN
			| "M_USER_SUSPENDED"
			| "M_USER_DEACTIVATED"
			| "M_GUEST_ACCESS_FORBIDDEN"
			| "M_UNAUTHORIZED"
			| "M_INVITE_BLOCKED" => ApiFailureKind::Forbidden,
			"M_NOT_FOUND" => ApiFailureKind::NotFound,
			"M_LIMIT_EXCEEDED" => ApiFailureKind::Throttled,
			"M_RESOURCE_LIMIT_EXCEEDED" | "M_USER_LIMIT_EXCEEDED" => {
				ApiFailureKind::QuotaSpent
			}
			"M_BAD_JSON"
			| "M_NOT_JSON"
			| "M_INVALID_PARAM"
			| "M_MISSING_PARAM"
			| "M_TOO_LARGE"
			| "M_BAD_STATE"
			| "M_UNSUPPORTED_ROOM_VERSION" => ApiFailureKind::Invalid,
			"M_NOT_YET_UPLOADED" => ApiFailureKind::Unavailable,
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for MatrixReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let Ok(refused) = serde_json::from_slice::<Refused>(body) else {
			return failure.xsome();
		};
		ApiFailure {
			kind: Self::kind(&refused.errcode).unwrap_or(failure.kind),
			code: refused.errcode,
			message: refused.error,
			retry_at: failure.retry_at.or_else(|| {
				refused.retry_after_ms.map(|millis| {
					Timestamp::from_millis(
						Timestamp::now().millis() + i64::from(millis),
					)
				})
			}),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		MatrixReader.read(
			"sync",
			StatusCode::new(status),
			&HeaderMap::new(),
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn a_refusal_is_told_by_its_code_then_its_status() {
		let kind = |status: u16, code: &str| {
			let body = serde_json::json!({ "errcode": code, "error": "no" });
			read(status, &body.to_string()).unwrap().kind
		};
		read(200, "{}").xpect_none();
		kind(401, "M_UNKNOWN_TOKEN").xpect_eq(ApiFailureKind::Unauthorized);
		kind(403, "M_FORBIDDEN").xpect_eq(ApiFailureKind::Forbidden);
		kind(413, "M_TOO_LARGE").xpect_eq(ApiFailureKind::Invalid);
		// a server past a limit of its own, whatever status it says so with
		kind(403, "M_RESOURCE_LIMIT_EXCEEDED")
			.xpect_eq(ApiFailureKind::QuotaSpent);
		kind(502, "M_UNKNOWN").xpect_eq(ApiFailureKind::Unavailable);
		// a proxy before it
		read(502, "<html>")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}

	#[beet::test]
	fn a_throttle_says_how_long() {
		let failure = read(
			429,
			r#"{"errcode": "M_LIMIT_EXCEEDED", "error": "Too many requests", "retry_after_ms": 2000}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		(failure.retry_at.unwrap().millis() > Timestamp::now().millis())
			.xpect_true();
	}
}
