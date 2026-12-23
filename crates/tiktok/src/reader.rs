//! [`TikTokReader`], what a reply of TikTok's means.
use beet::prelude::*;

/// Reads a refusal by the code in its body, since
/// "[some errors return HTTP status 200](https://developers.tiktok.com/doc/content-posting-api-reference-query-creator-info#error_codes)",
/// and by its status where it has none.
#[derive(Debug, Default, Clone, Copy)]
pub struct TikTokReader;

/// An answer, whose `error` is there and `ok` where nothing is wrong.
#[derive(Deserialize)]
struct Answer {
	error: Refusal,
}

#[derive(Deserialize)]
struct Refusal {
	code: SmolStr,
	#[serde(default)]
	message: String,
}

impl TikTokReader {
	/// The code of an answer that nothing is wrong with.
	const OK: &'static str = "ok";

	/// By [Error handling](https://developers.tiktok.com/doc/tiktok-api-v2-error-handling)
	/// and the codes of each method.
	fn kind(code: &str) -> Option<ApiFailureKind> {
		match code {
			"access_token_invalid" => ApiFailureKind::Unauthorized,
			"scope_not_authorized" | "scope_permission_missed" => {
				ApiFailureKind::MissingScope
			}
			"rate_limit_exceeded" => ApiFailureKind::Throttled,
			"invalid_publish_id" => ApiFailureKind::NotFound,
			"reached_active_user_cap"
			| "spam_risk_too_many_posts"
			| "spam_risk_too_many_pending_share" => ApiFailureKind::QuotaSpent,
			"privacy_level_option_mismatch"
			| "spam_risk"
			| "spam_risk_text"
			| "spam_risk_user_banned_from_posting"
			| "token_not_authorized_for_specified_publish_id"
			| "unaudited_client_can_only_post_to_private_accounts"
			| "url_ownership_unverified" => ApiFailureKind::Forbidden,
			"invalid_param" | "invalid_params" | "invalid_file_upload" => {
				ApiFailureKind::Invalid
			}
			"internal_error" => ApiFailureKind::Unavailable,
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for TikTokReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body);
		// beneath `error`, or by itself as the page of errors has it
		let refusal = serde_json::from_slice::<Answer>(body)
			.map(|answer| answer.error)
			.or_else(|_| serde_json::from_slice::<Refusal>(body))
			.ok()
			.filter(|refusal| refusal.code != Self::OK);
		let Some(Refusal { code, message }) = refusal else {
			return failure;
		};
		let failure = failure.unwrap_or_default();
		ApiFailure {
			kind: Self::kind(&code).unwrap_or(failure.kind),
			code,
			message,
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		TikTokReader.read(
			"publish post",
			StatusCode::new(status),
			&HeaderMap::default(),
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn reads_an_error_by_its_code() {
		for (status, code, kind) in [
			(401, "access_token_invalid", ApiFailureKind::Unauthorized),
			(401, "scope_not_authorized", ApiFailureKind::MissingScope),
			(400, "scope_permission_missed", ApiFailureKind::MissingScope),
			(400, "invalid_publish_id", ApiFailureKind::NotFound),
			(200, "spam_risk_too_many_posts", ApiFailureKind::QuotaSpent),
			(403, "url_ownership_unverified", ApiFailureKind::Forbidden),
			(429, "rate_limit_exceeded", ApiFailureKind::Throttled),
			(500, "internal_error", ApiFailureKind::Unavailable),
			// one on no page
			(200, "something_new", ApiFailureKind::Unknown),
			(400, "something_new", ApiFailureKind::Invalid),
		] {
			let body = format!(
				r#"{{ "error": {{ "code": "{code}", "message": "Why.", "log_id": "2025" }} }}"#
			);
			let failure = read(status, &body).unwrap();
			(failure.kind, failure.code.as_str()).xpect_eq((kind, code));
			failure.message.xpect_eq("Why.");
		}
	}

	#[beet::test]
	fn reads_an_error_by_itself() {
		read(
			401,
			r#"{ "code": "access_token_invalid", "message": "Access token is invalid", "log_id": "2022" }"#,
		)
		.unwrap()
		.kind
		.xpect_eq(ApiFailureKind::Unauthorized);
	}

	#[beet::test]
	fn finds_nothing_wrong() {
		read(
			200,
			r#"{ "data": {}, "error": { "code": "ok", "message": "", "log_id": "2025" } }"#,
		)
		.xpect_none();
		// a piece of a file is answered with no body
		read(206, "").xpect_none();
		read(403, "")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}
}
