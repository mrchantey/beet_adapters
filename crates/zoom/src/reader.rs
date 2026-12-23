//! [`ZoomReader`], what a reply of Zoom's means.
use beet::prelude::*;

/// Reads a refusal by its status, then by the
/// [code](https://developers.zoom.us/docs/api/errors/) in its body.
///
/// A token that lacks a scope is refused with the code of one that is not
/// valid, so its message tells them apart, as it does the end of
/// [a day's allowance](https://developers.zoom.us/docs/api/rate-limits/) from
/// that of a second's.
#[derive(Debug, Default, Clone, Copy)]
pub struct ZoomReader;

#[derive(Deserialize)]
struct Refusal {
	code: i64,
	#[serde(default)]
	message: String,
	#[serde(default)]
	errors: Vec<RefusedField>,
}

#[derive(Deserialize)]
struct RefusedField {
	field: Option<SmolStr>,
	#[serde(default)]
	message: String,
}

impl ReplyReader for ZoomReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body) {
			failure.code = refusal.code.to_string().into();
			failure.message = refusal
				.errors
				.iter()
				.map(|error| error.message.as_str())
				.fold(refusal.message, |message, error| {
					format!("{message} {error}")
				});
			failure.field =
				refusal.errors.into_iter().find_map(|error| error.field);
		}
		// 1. a token that is gone, or good for less than was asked
		if ["124", "4700", "4711"].contains(&failure.code.as_str()) {
			failure.kind = match failure.message.contains("scopes") {
				true => ApiFailureKind::MissingScope,
				false => ApiFailureKind::Unauthorized,
			};
		}
		// 2. a day's allowance, whose header says when it is whole again
		if failure.kind == ApiFailureKind::Throttled
			&& failure.message.contains("daily")
		{
			failure.kind = ApiFailureKind::QuotaSpent;
			failure.retry_at = failure.retry_at.or_else(|| {
				Timestamp::parse_rfc3339(headers.first_raw("retry-after")?)
			});
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		ZoomReader
			.read(
				"list events",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// The bodies are those of [errors](https://developers.zoom.us/docs/api/errors/)
	/// and [rate limits](https://developers.zoom.us/docs/api/rate-limits/).
	#[beet::test]
	fn keeps_what_zoom_says() {
		let invalid = read(
			400,
			r#"{"code": 300, "message": "Validation Failed.", "errors": [
				{"field": "user_info.email", "message": "Invalid field."}
			]}"#,
		);
		invalid.kind.xpect_eq(ApiFailureKind::Invalid);
		invalid.code.as_str().xpect_eq("300");
		invalid
			.message
			.xpect_eq("Validation Failed. Invalid field.");
		invalid.field.unwrap().as_str().xpect_eq("user_info.email");

		let throttled = |message: &str| {
			read(429, &format!(r#"{{"code": 429, "message": "{message}"}}"#))
				.kind
		};
		throttled(
			"You have reached the maximum per-second rate limit for this API. \
			 Try again later.",
		)
		.xpect_eq(ApiFailureKind::Throttled);
		throttled(
			"You have reached the maximum daily rate limit for this API. \
			 Refer to the response header for details on when you can make \
			 another request.",
		)
		.xpect_eq(ApiFailureKind::QuotaSpent);
	}

	/// One code is of a token gone and of one that lacks a scope.
	#[beet::test]
	fn tells_a_scope_from_a_token() {
		read(
			401,
			r#"{"code": 4700, "message": "Token cannot be empty."}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::Unauthorized);
		read(
			401,
			r#"{"code": 4700, "message": "The access token is missing required scopes."}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::MissingScope);
	}
}
