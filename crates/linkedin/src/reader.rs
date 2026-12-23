//! [`LinkedInReader`], what a reply of LinkedIn's means.
use beet::prelude::*;

/// Reads a refusal by its status, its `code` and its words
/// ([Error handling](https://learn.microsoft.com/en-us/linkedin/shared/api-guide/concepts/error-handling),
/// [Posts](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/posts-api#api-error-details)).
#[derive(Debug, Default, Clone, Copy)]
pub struct LinkedInReader;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Refusal {
	#[serde(default)]
	message: String,
	/// ie `ACCESS_DENIED`.
	code: Option<SmolStr>,
	/// A number, on an older answer in place of the code.
	service_error_code: Option<i64>,
}

impl ReplyReader for LinkedInReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body) {
			if !refusal.message.is_empty() {
				failure.message = refusal.message;
			}
			failure.code = refusal
				.code
				.or(refusal
					.service_error_code
					.map(|code| code.to_string().into()))
				.unwrap_or_default();
		}
		let says = |words: &str| failure.message.contains(words);
		let (kind, hint) = match status.as_u16() {
			403 if says("Not enough permissions") => {
				(ApiFailureKind::MissingScope, None)
			}
			// "Content is a duplicate of {share or UGC URN}"
			422 if says("duplicate") => (ApiFailureKind::Conflict, None),
			// a year or more after the version came out
			426 => (
				ApiFailureKind::Invalid,
				Some("give the account a newer `api_version`"),
			),
			// every limit there is is a day's
			429 => (
				ApiFailureKind::QuotaSpent,
				Some("LinkedIn counts by the day, from midnight UTC"),
			),
			_ => (failure.kind, None),
		};
		failure.kind = kind;
		if let Some(hint) = hint {
			failure.message = format!("{}: {hint}", failure.message);
			failure.retry_at = None;
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		LinkedInReader
			.read(
				"get post",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// By the samples and tables of the pages above, and of
	/// [UGC posts](https://learn.microsoft.com/en-us/linkedin/marketing/community-management/shares/ugc-post-api#common-creation-errors).
	#[beet::test]
	fn tells_refusals_apart() {
		for (status, body, kind) in [
			(
				401,
				r#"{ "message": "Empty oauth2_access_token", "serviceErrorCode": 401, "status": 401 }"#,
				ApiFailureKind::Unauthorized,
			),
			(
				403,
				r#"{ "message": "Not enough permissions to access: POST /posts", "status": 403 }"#,
				ApiFailureKind::MissingScope,
			),
			(
				403,
				r#"{ "message": "Accessing this image resource is forbidden. Please check your permissions for this resource", "status": 403 }"#,
				ApiFailureKind::Forbidden,
			),
			(
				404,
				r#"{ "message": "Could not find entity", "status": 404, "code": "NOT_FOUND" }"#,
				ApiFailureKind::NotFound,
			),
			(
				422,
				r#"{ "message": "Content is a duplicate of urn:li:share:1", "status": 422 }"#,
				ApiFailureKind::Conflict,
			),
			(
				422,
				r#"{ "message": "Error validating the post", "status": 422 }"#,
				ApiFailureKind::Invalid,
			),
			(
				429,
				r#"{ "message": "Resource level throttle DAY limit for calls to this resource is reached.", "status": 429 }"#,
				ApiFailureKind::QuotaSpent,
			),
			(503, "<html>", ApiFailureKind::Unavailable),
		] {
			read(status, body).kind.xpect_eq(kind);
		}
		let lapsed = read(
			426,
			r#"{ "status": 426, "code": "NONEXISTENT_VERSION", "message": "Requested version 20240101 is not active" }"#,
		);
		lapsed.code.as_str().xpect_eq("NONEXISTENT_VERSION");
		lapsed
			.message
			.xpect_contains("20240101")
			.xpect_contains("`api_version`");
	}
}
