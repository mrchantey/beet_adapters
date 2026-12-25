//! [`LineReader`], what a reply of LINE's means.
use beet::prelude::*;

/// Reads the `{message, details}` of
/// [Error responses](https://developers.line.biz/en/reference/messaging-api/#error-responses),
/// told apart by its status, and by its words where a status covers several.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct LineReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	message: String,
	details: Vec<RefusalDetail>,
	/// Of the token endpoint, which words its own.
	error: SmolStr,
	error_description: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusalDetail {
	message: String,
	/// Where in the request, ie `messages[0].text`.
	property: Option<SmolStr>,
}

impl LineReader {
	/// What reading a file is called, which alone is answered `202` for one not
	/// ready.
	pub const READ_FILE: &'static str = "read file";
	/// Says that a push of the same key was taken before, by
	/// [Retrying an API request](https://developers.line.biz/en/docs/messaging-api/retrying-api-request/).
	const ACCEPTED: &'static str = "x-line-accepted-request-id";
	/// What LINE asks to be told of a call.
	const REQUEST: &'static str = "x-line-request-id";
	/// How it refuses a reply token that was used or lapsed.
	const SPENT_REPLY: &'static str = "Invalid reply token";
	/// How it refuses to send, among other reasons to somebody or somewhere
	/// that is not there.
	const NOT_SENT: &'static str = "Failed to send messages";
	/// How it refuses a page asked for by a token of the day before.
	const LAPSED_PAGE: &'static str = "Invalid start param";
	const MONTHLY: &'static str = "monthly limit";
	/// How long before a file not ready is asked for again.
	const FILE_WAIT: Duration = Duration::from_secs(2);

	/// Whether `err` is of a reply token no longer good, so nothing was sent.
	pub fn is_spent_reply(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			err.failure.status == 400
				&& err.failure.message.starts_with(Self::SPENT_REPLY)
		})
	}

	fn kind(status: u16, message: &str) -> Option<ApiFailureKind> {
		match status {
			400 if message == Self::NOT_SENT => ApiFailureKind::NotFound,
			400 if message == Self::LAPSED_PAGE => {
				ApiFailureKind::CursorExpired
			}
			429 if message.contains(Self::MONTHLY) => {
				ApiFailureKind::QuotaSpent
			}
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for LineReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		// 1. what its status alone does not say
		if status.as_u16() == 202 && action == Self::READ_FILE {
			return ApiFailure {
				retry_at: Some(Timestamp::now() + Self::FILE_WAIT),
				..ApiFailure::new(
					ApiFailureKind::Unavailable,
					"LINE is still making the file ready",
				)
			}
			.xsome();
		}
		if status.as_u16() == 409 && headers.contains_raw(Self::ACCEPTED) {
			return None;
		}
		let mut failure = StatusReader.read(action, status, headers, body)?;
		// 2. what LINE says of it
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		if let Some(kind) = Self::kind(status.as_u16(), &refusal.message) {
			failure.kind = kind;
		}
		failure.code = refusal.error;
		failure.field = refusal
			.details
			.first()
			.and_then(|detail| detail.property.clone());
		let said = core::iter::once(refusal.message)
			.chain(refusal.details.into_iter().map(|detail| {
				match detail.property {
					Some(property) => {
						format!("`{property}`: {}", detail.message)
					}
					None => detail.message,
				}
			}))
			.chain([refusal.error_description])
			.filter(|said| !said.is_empty())
			.collect::<Vec<_>>();
		if !said.is_empty() {
			failure.message = said.join(", ");
		}
		if let Some(request) = headers.first_raw(Self::REQUEST) {
			failure
				.message
				.push_str(&format!(" (LINE's request id {request})"));
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(
		action: &str,
		status: u16,
		header: Option<(&str, &str)>,
		body: &str,
	) -> Option<ApiFailure> {
		let mut headers = HeaderMap::new();
		if let Some((name, value)) = header {
			headers.set_raw(name, value);
		}
		LineReader.read(
			action,
			StatusCode::new(status),
			&headers,
			body.as_bytes(),
		)
	}

	/// Each by its page's words.
	#[beet::test]
	fn a_refusal_is_told_by_its_status_then_its_words() {
		for (status, message, kind) in [
			(400, "Failed to send messages", ApiFailureKind::NotFound),
			(400, "Invalid start param", ApiFailureKind::CursorExpired),
			(400, "Invalid reply token", ApiFailureKind::Invalid),
			(
				401,
				"Authentication failed due to the following reason: XXX",
				ApiFailureKind::Unauthorized,
			),
			(
				403,
				"Access to this API is not available for your account",
				ApiFailureKind::Forbidden,
			),
			(404, "Not found", ApiFailureKind::NotFound),
			(
				429,
				"The API rate limit has been exceeded. Try again later.",
				ApiFailureKind::Throttled,
			),
			(
				429,
				"You have reached your monthly limit.",
				ApiFailureKind::QuotaSpent,
			),
		] {
			let body = serde_json::json!({ "message": message }).to_string();
			let failure = read("push message", status, None, &body).unwrap();
			failure.kind.xpect_eq(kind);
			failure.message.as_str().xpect_eq(message);
		}
	}

	#[beet::test]
	fn says_where_and_by_which_request() {
		let failure = read(
			"push message",
			400,
			Some(("x-line-request-id", "8e36bade")),
			r#"{"message": "The request body has 1 error(s)", "details": [{"message": "May not be empty", "property": "messages[0].text"}]}"#,
		)
		.unwrap();
		failure.message.as_str().xpect_eq(
			"The request body has 1 error(s), `messages[0].text`: May not be \
			 empty (LINE's request id 8e36bade)",
		);
		failure.field.unwrap().as_str().xpect_eq("messages[0].text");
		// the token endpoint's own shape
		let failure = read(
			"token",
			400,
			None,
			r#"{"error": "invalid_request", "error_description": "Invalid 'client_credentials'."}"#,
		)
		.unwrap();
		failure.code.as_str().xpect_eq("invalid_request");
		failure
			.message
			.as_str()
			.xpect_eq("Invalid 'client_credentials'.");
	}

	/// One status is an answer in one place and none in another.
	#[beet::test]
	fn an_answer_is_told_from_a_refusal() {
		let accepted = Some(("x-line-accepted-request-id", "8e36bade"));
		read("push message", 409, accepted, "{}").xpect_none();
		read("push message", 409, None, "{}")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Conflict);
		read("show typing", 202, None, "{}").xpect_none();
		read(LineReader::READ_FILE, 202, None, "")
			.unwrap()
			.retry_at
			.xpect_some();
	}
}
