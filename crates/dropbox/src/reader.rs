//! [`DropboxReader`], what a reply of Dropbox's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by its
/// [`error_summary`](https://docs.dropboxapi.com/dropbox-api/docs/error-handling),
/// the tags of its error from the outermost in, and by its status where it has
/// none.
#[derive(Debug, Default, Clone, Copy)]
pub struct DropboxReader;

#[derive(Deserialize)]
struct Refusal {
	error_summary: String,
	#[serde(default)]
	error: Json,
	/// Said in words for a person, where there is any.
	#[serde(default)]
	user_message: Json,
}

impl DropboxReader {
	/// The tags of a summary, ie `path/not_found` of `path/not_found/..`, the
	/// dots at its end being of a random number.
	fn code(summary: &str) -> &str { summary.trim_end_matches(['.', '/', ' ']) }

	/// By the errors of each route
	/// ([files](https://github.com/dropbox/dropbox-api-spec/blob/main/files.stone),
	/// [auth](https://github.com/dropbox/dropbox-api-spec/blob/main/auth.stone)).
	fn kind(status: u16, code: &str) -> Option<ApiFailureKind> {
		let tags = code.split('/').collect::<Vec<_>>();
		let has = |any: &[&str]| tags.iter().any(|tag| any.contains(tag));
		match status {
			401 if has(&["invalid_access_token", "expired_access_token"]) => {
				ApiFailureKind::Unauthorized
			}
			401 if has(&["missing_scope"]) => ApiFailureKind::MissingScope,
			// a person or an app put out of use, which no fresh token mends
			401 => ApiFailureKind::Forbidden,
			422 if has(&["no_permission"]) => ApiFailureKind::Forbidden,
			409 if has(&["reset"]) => ApiFailureKind::CursorExpired,
			409 if has(&["conflict"]) => ApiFailureKind::Conflict,
			// of an upload that lapsed, and not of a file
			409 if tags.first() == Some(&"lookup_failed") => {
				ApiFailureKind::Invalid
			}
			409 if has(&["not_found"]) => ApiFailureKind::NotFound,
			409 if has(&["too_many_write_operations"]) => {
				ApiFailureKind::Throttled
			}
			409 if has(&["internal_error", "retry_error"]) => {
				ApiFailureKind::Unavailable
			}
			409 if has(&["upload_traffic_limit_reached"])
				|| tags.iter().any(|tag| {
					tag.ends_with("insufficient_space")
						|| tag.ends_with("insufficient_quota")
				}) =>
			{
				ApiFailureKind::QuotaSpent
			}
			409 if has(&[
				"no_write_permission",
				"access_restricted",
				"restricted_content",
				"operation_suppressed",
				"team_folder",
				"locked",
			]) =>
			{
				ApiFailureKind::Forbidden
			}
			409 => ApiFailureKind::Invalid,
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for DropboxReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let Ok(said) = serde_json::from_slice::<Refusal>(body) else {
			// a request that is wrong is told so in plain text
			if status.as_u16() == 400
				&& let Ok(text) = core::str::from_utf8(body)
				&& !text.trim().is_empty()
			{
				failure.message = text.trim().into();
			}
			return failure.xsome();
		};
		let code = Self::code(&said.error_summary);
		failure.kind =
			Self::kind(status.as_u16(), code).unwrap_or(failure.kind);
		failure.code = code.into();
		// a string, or one beside its locale
		let words = said
			.user_message
			.as_str()
			.or_else(|| said.user_message.get("text").and_then(Json::as_str));
		let scope = said.error.get("required_scope").and_then(Json::as_str);
		failure.message = match (scope, words) {
			(Some(scope), _) => format!(
				"it needs `{scope}`: turn it on for the app and sign in again"
			),
			(None, Some(words)) => words.into(),
			(None, None) => code.replace('_', " "),
		};
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		DropboxReader
			.read(
				"get file",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn tells_refusals_of_one_status_apart() {
		for (status, summary, kind) in [
			(401, "expired_access_token/..", ApiFailureKind::Unauthorized),
			(401, "user_suspended/", ApiFailureKind::Forbidden),
			(409, "path/not_found/...", ApiFailureKind::NotFound),
			(409, "path_lookup/not_found/", ApiFailureKind::NotFound),
			(409, "path/conflict/file/.", ApiFailureKind::Conflict),
			(409, "to/conflict/folder/.", ApiFailureKind::Conflict),
			(409, "reset/", ApiFailureKind::CursorExpired),
			(
				409,
				"path/too_many_write_operations/",
				ApiFailureKind::Throttled,
			),
			(409, "path/insufficient_space/", ApiFailureKind::QuotaSpent),
			(409, "path/no_write_permission/", ApiFailureKind::Forbidden),
			(409, "path/disallowed_name/", ApiFailureKind::Invalid),
			(409, "lookup_failed/not_found/", ApiFailureKind::Invalid),
			(422, "invalid_root/..", ApiFailureKind::Invalid),
			(422, "no_permission/..", ApiFailureKind::Forbidden),
		] {
			read(status, &format!(r#"{{ "error_summary": "{summary}" }}"#))
				.kind
				.xpect_eq(kind);
		}
	}

	#[beet::test]
	fn says_what_is_wrong() {
		let scope = read(
			401,
			r#"{ "error_summary": "missing_scope/.", "error": { ".tag": "missing_scope", "required_scope": "files.content.read" } }"#,
		);
		scope.kind.xpect_eq(ApiFailureKind::MissingScope);
		scope.message.xpect_contains("`files.content.read`");
		read(
			409,
			r#"{ "error_summary": "path/locked/", "user_message": { "locale": "en", "text": "Someone is editing it." } }"#,
		)
		.message
		.xpect_eq("Someone is editing it.");
		read(400, "Error in call to API function: bad path")
			.message
			.xpect_contains("bad path");
	}
}
