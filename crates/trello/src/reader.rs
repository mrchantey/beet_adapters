//! [`TrelloReader`], what a reply of Trello's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [status](https://developer.atlassian.com/cloud/trello/guides/rest-api/status-codes/),
/// with what Trello says of it.
///
/// A `401` is a token that is no good and also a member who may not do that,
/// told apart by its message alone, so both are
/// [`Unauthorized`](ApiFailureKind::Unauthorized). A `429` says no time to wait.
#[derive(Debug, Default, Clone, Copy)]
pub struct TrelloReader;

/// A refusal with a body of JSON, `error` its code in the
/// [rate limits](https://developer.atlassian.com/cloud/trello/guides/rest-api/rate-limits/)
/// and `code` in the schema.
#[derive(Deserialize)]
struct Refusal {
	#[serde(default, alias = "error")]
	code: SmolStr,
	#[serde(default)]
	message: String,
}

impl TrelloReader {
	/// The longest text without JSON taken for a message, ie `invalid token`.
	const LONGEST: usize = 200;

	/// A refusal of one line of text, and never a page of HTML.
	fn line(body: &[u8]) -> Option<String> {
		core::str::from_utf8(body)
			.ok()
			.map(str::trim)
			.filter(|text| {
				!text.is_empty()
					&& text.len() <= Self::LONGEST
					&& !text.starts_with(['<', '{', '['])
					&& !text.contains(char::is_control)
			})
			.map(Into::into)
	}
}

impl ReplyReader for TrelloReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		match serde_json::from_slice::<Refusal>(body) {
			Ok(refusal) => {
				failure.code = refusal.code;
				if !refusal.message.is_empty() {
					failure.message = refusal.message;
				}
			}
			Err(_) => {
				if let Some(line) = Self::line(body) {
					failure.message = line;
				}
			}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		TrelloReader
			.read(
				"read card",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// The first by the
	/// [rate limits](https://developer.atlassian.com/cloud/trello/guides/rest-api/rate-limits/),
	/// the second by
	/// [revoking tokens](https://developer.atlassian.com/cloud/trello/guides/rest-api/authorization/#revoking-tokens).
	#[beet::test]
	fn keeps_what_trello_says() {
		let throttled = read(
			429,
			r#"{"error": "API_TOKEN_LIMIT_EXCEEDED", "message": "Rate limit exceeded"}"#,
		);
		throttled.kind.xpect_eq(ApiFailureKind::Throttled);
		throttled.code.xpect_eq("API_TOKEN_LIMIT_EXCEEDED");
		throttled.message.xpect_eq("Rate limit exceeded");
		throttled.retry_at.xpect_none();

		let revoked = read(401, "invalid token");
		revoked.kind.xpect_eq(ApiFailureKind::Unauthorized);
		revoked.message.xpect_eq("invalid token");
	}

	#[beet::test]
	fn quotes_no_page() {
		read(500, "<html><body>oops</body></html>")
			.message
			.xnot()
			.xpect_contains("oops");
	}
}
