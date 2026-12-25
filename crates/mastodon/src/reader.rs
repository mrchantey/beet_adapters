//! [`MastodonReader`], a server's refusals.
use beet::prelude::*;

/// Reads an [Error](https://docs.joinmastodon.org/entities/Error/): words with
/// no code, but where signing in is refused, so the status says what it is.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct MastodonReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	/// Words, or a code beside `error_description`.
	error: Option<String>,
	error_description: Option<String>,
}

impl MastodonReader {
	/// When a `429` is over, "Timestamp when your rate limit will reset", the
	/// page giving no form for it: a date or the seconds of one.
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		let reset = headers.first_raw("x-ratelimit-reset")?.trim();
		match reset.parse::<i64>() {
			Ok(secs) => Timestamp::from_secs(secs).xsome(),
			Err(_) => Timestamp::parse_rfc3339(reset),
		}
	}
}

impl ReplyReader for MastodonReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let Refusal {
			error,
			error_description,
		} = serde_json::from_slice(body).unwrap_or_default();
		let error = error.unwrap_or_default();
		let (code, message) = match error_description {
			Some(description) => (SmolStr::from(error), description),
			None if error.is_empty() => {
				(SmolStr::default(), failure.message.to_string())
			}
			None => (SmolStr::default(), error),
		};
		ApiFailure {
			kind: match failure.status {
				403 if message.contains("authorized scopes") => {
					ApiFailureKind::MissingScope
				}
				413 | 415 => ApiFailureKind::Invalid,
				_ => failure.kind,
			},
			retry_at: match failure.status {
				429 => failure.retry_at.or_else(|| Self::retry_at(headers)),
				_ => failure.retry_at,
			},
			code,
			message: message.into(),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		MastodonReader
			.read(
				"get status",
				StatusCode::new(status),
				&HeaderMap::new(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Every refusal the reference names, by its status and what its words add.
	#[beet::test]
	fn a_refusal_is_told_by_its_status() {
		for (status, error, expected) in [
			(
				401,
				"The access token is invalid",
				ApiFailureKind::Unauthorized,
			),
			(403, "This action is not allowed", ApiFailureKind::Forbidden),
			(
				403,
				"This action is outside the authorized scopes",
				ApiFailureKind::MissingScope,
			),
			(404, "Record not found", ApiFailureKind::NotFound),
			(413, "Too large", ApiFailureKind::Invalid),
			(
				422,
				"Validation failed: Text can't be blank",
				ApiFailureKind::Invalid,
			),
			(429, "Too many requests", ApiFailureKind::Throttled),
			(
				503,
				"Remote data could not be fetched",
				ApiFailureKind::Unavailable,
			),
		] {
			let failure = read(
				status,
				&serde_json::json!({ "error": error }).to_string(),
			);
			failure.kind.xpect_eq(expected);
			failure.message.as_str().xpect_eq(error);
			failure.code.as_str().xpect_eq("");
		}
	}

	/// Signing in is refused with a code, and a proxy's page with neither.
	#[beet::test]
	fn reads_a_code_and_what_is_no_error() {
		let failure = read(
			400,
			r#"{"error": "invalid_grant", "error_description": "It lapsed"}"#,
		);
		failure.code.as_str().xpect_eq("invalid_grant");
		failure.message.as_str().xpect_eq("It lapsed");
		read(502, "<html>")
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
		read(502, "<html>").message.is_empty().xpect_false();
		MastodonReader
			.read("get media", StatusCode::new(206), &HeaderMap::new(), b"{}")
			.xpect_none();
	}

	#[beet::test]
	fn waits_until_a_limit_resets() {
		let retry_at = |name: &str, value: &str| {
			let mut headers = HeaderMap::new();
			headers.set_raw(name, value);
			MastodonReader
				.read("get status", StatusCode::new(429), &headers, b"")
				.unwrap()
				.retry_at
		};
		let reset = "2027-03-01T09:05:00.000000Z";
		let expected = Timestamp::parse_rfc3339(reset);
		expected.xpect_some();
		retry_at("x-ratelimit-reset", reset).xpect_eq(expected);
		retry_at("x-ratelimit-reset", &expected.unwrap().secs().to_string())
			.xpect_eq(expected);
		retry_at("x-ratelimit-reset", "soon").xpect_none();
		retry_at("retry-after", "30").xpect_some();
	}
}
