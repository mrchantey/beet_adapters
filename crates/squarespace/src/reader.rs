//! [`SquarespaceReader`], what a reply of Squarespace's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [type and subtype](https://developers.squarespace.com/commerce-apis/responses-error-handling).
#[derive(Debug, Default, Clone, Copy)]
pub struct SquarespaceReader;

#[derive(Deserialize)]
struct WireError {
	r#type: Option<SmolStr>,
	subtype: Option<SmolStr>,
	message: Option<String>,
}

impl SquarespaceReader {
	/// How long a site refuses everything after one request past its
	/// [limit](https://developers.squarespace.com/commerce-apis/rate-limits).
	const COOL_DOWN: Duration = Duration::from_secs(60);

	/// Whether `failure` is of an address another contact of the site has, and
	/// no other conflict, ie two writes of one moment.
	pub(crate) fn is_taken(failure: &ApiFailure) -> bool {
		failure.kind == ApiFailureKind::Conflict
			&& ["DUPLICATE_USER_CONFLICT", "CONFLICT"]
				.contains(&failure.code.as_str())
	}
}

impl ReplyReader for SquarespaceReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(error) = serde_json::from_slice::<WireError>(body) {
			if let Some(message) = error.message {
				failure.message = message;
			}
			if let Some(code) = error.subtype.or(error.r#type) {
				failure.code = code;
			}
		}
		match (status.as_u16(), failure.code.as_str()) {
			// the site's own plan lapsed, and no key would do better
			(402, _) => failure.kind = ApiFailureKind::Forbidden,
			// a key says nothing of what it may do but by this
			(403, "FORBIDDEN_RESOURCE") => {
				failure.kind = ApiFailureKind::Forbidden
			}
			(403, _) => failure.kind = ApiFailureKind::MissingScope,
			// no reply is said to name the time, and asking sooner is refused
			(429, _) => {
				failure.retry_at = failure
					.retry_at
					.or_else(|| Some(Timestamp::now() + Self::COOL_DOWN))
			}
			_ => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, kind: &str, subtype: &str) -> ApiFailure {
		let body = format!(
			r#"{{"type": "{kind}", "subtype": {subtype},
			"message": "Refused.", "details": null, "contextId": "RUPSUSPOW"}}"#
		);
		SquarespaceReader
			.read(
				"list orders",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn tells_refusals_apart() {
		for (status, kind, subtype, expected) in [
			(
				401,
				"AUTHORIZATION_ERROR",
				"null",
				ApiFailureKind::Unauthorized,
			),
			(402, "WEBSITE_EXPIRED", "null", ApiFailureKind::Forbidden),
			(
				403,
				"AUTHORIZATION_ERROR",
				r#""MISSING_SCOPE""#,
				ApiFailureKind::MissingScope,
			),
			(
				403,
				"AUTHORIZATION_ERROR",
				r#""FORBIDDEN_RESOURCE""#,
				ApiFailureKind::Forbidden,
			),
			(
				404,
				"INVALID_REQUEST_ERROR",
				"null",
				ApiFailureKind::NotFound,
			),
		] {
			let failure = read(status, kind, subtype);
			failure.kind.xpect_eq(expected);
			failure.message.xpect_eq("Refused.");
		}
		read(429, "TOO_MANY_REQUESTS", "null")
			.kind
			.xpect_eq(ApiFailureKind::Throttled);
	}

	#[beet::test]
	fn waits_out_a_throttle() {
		let failure = read(429, "TOO_MANY_REQUESTS", "null");
		let wait =
			failure.retry_at.unwrap().millis() - Timestamp::now().millis();
		(55_000..=60_000).contains(&wait).xpect_true();
	}

	#[beet::test]
	fn tells_an_address_taken() {
		let is_taken = |subtype: &str| {
			SquarespaceReader::is_taken(&read(409, "CONFLICT", subtype))
		};
		is_taken(r#""DUPLICATE_USER_CONFLICT""#).xpect_true();
		is_taken("null").xpect_true();
		is_taken(r#""CONCURRENT_MODIFICATION""#).xpect_false();
		is_taken(r#""PROFILE_CANNOT_ACCEPT_MARKETING""#).xpect_false();
	}
}
