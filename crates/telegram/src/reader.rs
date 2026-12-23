//! [`TelegramReader`], Telegram's refusals.
use beet::prelude::*;

/// Reads the `{ok, error_code, description}` of
/// <https://core.telegram.org/bots/api#making-requests>.
///
/// No page lists the refusals there are, so one is told by its status, and by
/// its words where a status covers several.
pub(crate) struct TelegramReader;

#[derive(Deserialize)]
struct Refused {
	ok: bool,
	#[serde(default)]
	error_code: u16,
	#[serde(default)]
	description: String,
	#[serde(default)]
	parameters: Parameters,
}

/// <https://core.telegram.org/bots/api#responseparameters>
#[derive(Default, Deserialize)]
struct Parameters {
	migrate_to_chat_id: Option<i64>,
	/// In seconds.
	retry_after: Option<u32>,
}

impl TelegramReader {
	/// The code of a group that goes on under another id, which its `field`
	/// holds.
	pub const MOVED: &'static str = "migrate_to_chat_id";
	/// What its bare "Not Found" may mean.
	const LOST: &'static str =
		"there is no such method or file, or no bot has this token";
	/// How it refuses to make a message what it already is.
	const UNCHANGED: &'static str = "message is not modified";

	/// Whether `err` is of an edit to what the message already says.
	pub fn is_unchanged(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.message.contains(Self::UNCHANGED))
	}

	fn kind(code: u16, description: &str) -> ApiFailureKind {
		match code {
			401 => ApiFailureKind::Unauthorized,
			404 => ApiFailureKind::NotFound,
			403 => ApiFailureKind::Forbidden,
			409 => ApiFailureKind::Conflict,
			429 => ApiFailureKind::Throttled,
			400 if description.contains("not found") => {
				ApiFailureKind::NotFound
			}
			400 => ApiFailureKind::Invalid,
			500.. => ApiFailureKind::Unavailable,
			_ => ApiFailureKind::Unknown,
		}
	}
}

impl ReplyReader for TelegramReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body);
		let Ok(refused) = serde_json::from_slice::<Refused>(body) else {
			// an answer that will not read says so to whoever reads it
			return failure;
		};
		if refused.ok {
			return failure;
		}
		let Parameters {
			migrate_to_chat_id,
			retry_after,
		} = refused.parameters;
		let failure = failure.unwrap_or_default();
		ApiFailure {
			kind: Self::kind(refused.error_code, &refused.description),
			code: match migrate_to_chat_id {
				Some(_) => Self::MOVED.into(),
				None => refused.error_code.to_string().into(),
			},
			message: match refused.error_code {
				404 => Self::LOST.into(),
				_ => refused.description,
			},
			field: migrate_to_chat_id.map(|id| id.to_string().into()),
			retry_at: retry_after
				.map(|secs| {
					Timestamp::from_millis(
						Timestamp::now().millis() + i64::from(secs) * 1000,
					)
				})
				.or(failure.retry_at),
			status: failure.status,
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		TelegramReader.read(
			"sendMessage",
			StatusCode::new(status),
			&HeaderMap::new(),
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn an_answer_is_no_refusal() {
		read(200, r#"{"ok": true, "result": []}"#).xpect_none();
		// nor is one that will not read a refusal of Telegram's
		read(200, "<html>").xpect_none();
		read(502, "<html>")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}

	#[beet::test]
	fn a_refusal_is_told_by_its_code_then_its_words() {
		let kind = |code: u16, description: &str| {
			let body = serde_json::json!({
				"ok": false, "error_code": code, "description": description,
			});
			read(code, &body.to_string()).unwrap().kind
		};
		kind(401, "Unauthorized").xpect_eq(ApiFailureKind::Unauthorized);
		kind(400, "Bad Request: chat not found")
			.xpect_eq(ApiFailureKind::NotFound);
		kind(400, "Bad Request: message text is empty")
			.xpect_eq(ApiFailureKind::Invalid);
		kind(403, "Forbidden: bot was blocked by the user")
			.xpect_eq(ApiFailureKind::Forbidden);
		kind(409, "Conflict").xpect_eq(ApiFailureKind::Conflict);
	}

	#[beet::test]
	fn says_how_long_and_where_to() {
		let failure = read(
			429,
			r#"{"ok": false, "error_code": 429, "description": "Too Many Requests: retry after 30", "parameters": {"retry_after": 30}}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		(failure.retry_at.unwrap().millis() > Timestamp::now().millis())
			.xpect_true();
		let failure = read(
			400,
			r#"{"ok": false, "error_code": 400, "description": "Bad Request: group chat was upgraded to a supergroup chat", "parameters": {"migrate_to_chat_id": -1001234567890}}"#,
		)
		.unwrap();
		failure.code.as_str().xpect_eq(TelegramReader::MOVED);
		failure.field.unwrap().as_str().xpect_eq("-1001234567890");
	}
}
