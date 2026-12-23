//! [`SquareReader`], what a reply of Square's means.
use beet::prelude::*;

/// Reads a refusal by the code of the first of Square's
/// [errors](https://developer.squareup.com/docs/build-basics/general-considerations/handling-errors)
/// before its status.
#[derive(Debug, Default, Clone, Copy)]
pub struct SquareReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	errors: Vec<WireError>,
}

/// One of Square's
/// [errors](https://developer.squareup.com/reference/square/objects/Error).
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct WireError {
	category: SmolStr,
	code: SmolStr,
	detail: String,
	/// Where in the request, ie `amount_money.amount`.
	field: Option<SmolStr>,
}

impl WireError {
	/// What it makes of a failure known by its status alone. An answer to
	/// several asks at once has an error for each, and one status for all.
	pub fn blame(self, mut failure: ApiFailure) -> ApiFailure {
		failure.kind = match self.code.as_str() {
			"INSUFFICIENT_SCOPES" => ApiFailureKind::MissingScope,
			"UNAUTHORIZED"
			| "ACCESS_TOKEN_EXPIRED"
			| "ACCESS_TOKEN_REVOKED"
			| "CLIENT_DISABLED" => ApiFailureKind::Unauthorized,
			"NOT_FOUND" => ApiFailureKind::NotFound,
			"VERSION_MISMATCH" | "CONFLICT" => ApiFailureKind::Conflict,
			"INVALID_CURSOR" => ApiFailureKind::CursorExpired,
			"RATE_LIMITED" => ApiFailureKind::Throttled,
			"TEMPORARY_ERROR" | "SERVICE_UNAVAILABLE" => {
				ApiFailureKind::Unavailable
			}
			// a payment turned away is so whatever its status, ie 402
			_ => match self.category.as_str() {
				"INVALID_REQUEST_ERROR" | "REFUND_ERROR"
					if !matches!(
						failure.kind,
						ApiFailureKind::Forbidden | ApiFailureKind::Conflict
					) =>
				{
					ApiFailureKind::Invalid
				}
				_ => failure.kind,
			},
		};
		failure.code = self.code;
		if !self.detail.is_empty() {
			failure.message = self.detail;
		}
		failure.field = self.field;
		failure
	}
}

impl ReplyReader for SquareReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		match serde_json::from_slice::<Refusal>(body)
			.unwrap_or_default()
			.errors
			.into_iter()
			.next()
		{
			Some(error) => error.blame(failure),
			None => failure,
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(status: u16, category: &str, code: &str) -> ApiFailure {
		let body = json!({ "errors": [{
			"category": category,
			"code": code,
			"detail": "What is said of it.",
			"field": "amount_money.amount",
		}]});
		SquareReader
			.read(
				"refund",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.to_string().as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_code_before_a_status() {
		const REQUEST: &str = "INVALID_REQUEST_ERROR";
		const SIGN_IN: &str = "AUTHENTICATION_ERROR";
		for (status, category, code, kind) in [
			(401, SIGN_IN, "UNAUTHORIZED", ApiFailureKind::Unauthorized),
			(
				403,
				SIGN_IN,
				"INSUFFICIENT_SCOPES",
				ApiFailureKind::MissingScope,
			),
			(403, SIGN_IN, "FORBIDDEN", ApiFailureKind::Forbidden),
			(403, REQUEST, "FORBIDDEN", ApiFailureKind::Forbidden),
			(404, REQUEST, "NOT_FOUND", ApiFailureKind::NotFound),
			(400, REQUEST, "VERSION_MISMATCH", ApiFailureKind::Conflict),
			(
				400,
				REQUEST,
				"INVALID_CURSOR",
				ApiFailureKind::CursorExpired,
			),
			(400, REQUEST, "BAD_REQUEST", ApiFailureKind::Invalid),
			(
				400,
				"REFUND_ERROR",
				"REFUND_AMOUNT_INVALID",
				ApiFailureKind::Invalid,
			),
			(
				429,
				"RATE_LIMIT_ERROR",
				"RATE_LIMITED",
				ApiFailureKind::Throttled,
			),
			(
				503,
				"API_ERROR",
				"SERVICE_UNAVAILABLE",
				ApiFailureKind::Unavailable,
			),
		] {
			let failure = read(status, category, code);
			(failure.kind, failure.code.as_str()).xpect_eq((kind, code));
			failure.message.xpect_eq("What is said of it.");
			failure.field.xpect_eq(Some("amount_money.amount".into()));
		}
	}
}
