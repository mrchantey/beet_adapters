//! [`SlackReader`], Slack's refusals.
use beet::prelude::*;

/// Reads the `{ok, error}` of
/// <https://docs.slack.dev/apis/web-api#responses>, a refusal being a `200`
/// but where it is for pace.
pub(crate) struct SlackReader;

#[derive(Deserialize)]
struct Reply {
	ok: bool,
	#[serde(default)]
	error: SmolStr,
	/// The scopes a `missing_scope` wants.
	#[serde(default)]
	needed: Option<SmolStr>,
	/// The argument a `missing_argument` wants.
	#[serde(default)]
	arg: Option<SmolStr>,
}

impl ReplyReader for SlackReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body);
		let Ok(reply) = serde_json::from_slice::<Reply>(body) else {
			// an answer that will not read says so to whoever reads it
			return failure;
		};
		if reply.ok || reply.error.is_empty() {
			return failure;
		}
		let kind = Self::kind(&reply.error);
		let failure = failure.unwrap_or_default();
		ApiFailure {
			kind: match kind {
				ApiFailureKind::Unknown => failure.kind,
				kind => kind,
			},
			message: match &reply.needed {
				Some(needed) => format!("it needs `{needed}`"),
				None => Self::hint(&reply.error).to_string(),
			},
			code: reply.error,
			field: reply.arg,
			retry_at: failure
				.retry_at
				.or_else(|| ApiFailure::retry_after(headers)),
			status: failure.status,
		}
		.xsome()
	}
}

impl SlackReader {
	/// What a code means, from the *Errors* of each method's page, ie
	/// <https://docs.slack.dev/reference/methods/chat.postMessage#errors>.
	fn kind(code: &str) -> ApiFailureKind {
		match code {
			"invalid_auth" | "not_authed" | "account_inactive"
			| "token_revoked" | "token_expired" => ApiFailureKind::Unauthorized,
			"missing_scope" => ApiFailureKind::MissingScope,
			"access_denied"
			| "accesslimited"
			| "no_permission"
			| "channel_is_limited_access"
			| "not_visible"
			| "posting_to_channel_denied"
			| "team_access_not_granted"
			| "enterprise_is_restricted"
			| "ekm_access_denied"
			| "not_allowed_token_type"
			| "app_access_restricted"
			| "not_in_channel"
			| "is_archived"
			| "is_inactive"
			| "restricted_action"
			| "restricted_action_read_only_channel"
			| "restricted_action_thread_only_channel"
			| "restricted_action_non_threadable_channel"
			| "restricted_action_thread_locked"
			| "messages_tab_disabled"
			| "cannot_dm_bot"
			| "user_disabled"
			| "cant_update_message"
			| "cant_delete_message"
			| "edit_window_closed"
			| "file_uploads_disabled"
			| "file_uploads_except_images_disabled"
			| "file_type_not_allowed"
			| "blocked_file_type" => ApiFailureKind::Forbidden,
			"channel_not_found" | "message_not_found" | "thread_not_found"
			| "user_not_found" | "user_not_visible" | "users_not_found"
			| "file_not_found" | "file_deleted" => ApiFailureKind::NotFound,
			"ratelimited" | "rate_limited" => ApiFailureKind::Throttled,
			// "it's possible some aspect of the operation succeeded before the
			// error was raised", so a write is not repeated
			"fatal_error"
			| "internal_error"
			| "service_unavailable"
			| "request_timeout"
			// both pass once a migration is done
			| "team_added_to_org"
			| "org_login_required" => ApiFailureKind::Unavailable,
			"invalid_cursor" => ApiFailureKind::CursorExpired,
			"msg_too_long" | "no_text" | "cant_invite_self" => {
				ApiFailureKind::Invalid
			}
			code if code.starts_with("invalid_")
				|| code.starts_with("missing_")
				|| code.starts_with("bad_") =>
			{
				ApiFailureKind::Invalid
			}
			_ => ApiFailureKind::Unknown,
		}
	}

	/// What to do about a code that alone does not say.
	fn hint(code: &str) -> &'static str {
		match code {
			"not_in_channel" => "invite the app to the channel",
			"channel_not_found" => {
				"there is no such channel, or the app is not in it"
			}
			"messages_tab_disabled" => {
				"let people message the app, under App Home in its settings"
			}
			"account_inactive" | "token_revoked" => {
				"install the app in the workspace again"
			}
			_ => "",
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		let mut headers = HeaderMap::new();
		headers.set_raw("retry-after", "30");
		SlackReader.read(
			"chat.postMessage",
			StatusCode::new(status),
			&headers,
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn a_refusal_is_a_200() {
		read(200, r#"{"ok": true}"#).xpect_none();
		let failure =
			read(200, r#"{"ok": false, "error": "channel_not_found"}"#)
				.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::NotFound);
		failure.code.as_str().xpect_eq("channel_not_found");
		read(200, r#"{"ok": false, "error": "a_new_one"}"#)
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unknown);
	}

	/// <https://docs.slack.dev/apis/web-api/rate-limits> shows no body.
	#[beet::test]
	fn a_wait_is_a_429() {
		for body in ["", r#"{"ok": false, "error": "ratelimited"}"#] {
			let failure = read(429, body).unwrap();
			failure.kind.xpect_eq(ApiFailureKind::Throttled);
			failure.retry_at.is_some().xpect_true();
		}
	}

	/// <https://docs.slack.dev/reference/methods/conversations.history#errors>,
	/// <https://docs.slack.dev/reference/methods/files.info#errors> and
	/// <https://docs.slack.dev/reference/methods/chat.postMessage#errors>.
	#[beet::test]
	fn a_migration_passes_and_a_closed_door_stays() {
		for (code, kind) in [
			("org_login_required", ApiFailureKind::Unavailable),
			("channel_is_limited_access", ApiFailureKind::Forbidden),
			("not_visible", ApiFailureKind::Forbidden),
			("posting_to_channel_denied", ApiFailureKind::Forbidden),
		] {
			let body = format!(r#"{{"ok": false, "error": "{code}"}}"#);
			read(200, &body).unwrap().kind.xpect_eq(kind);
		}
	}

	#[beet::test]
	fn a_missing_scope_is_named() {
		let failure = read(
			200,
			r#"{"ok": false, "error": "missing_scope", "needed": "files:read", "provided": "chat:write"}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::MissingScope);
		failure.message.as_str().xpect_contains("files:read");
	}
}
