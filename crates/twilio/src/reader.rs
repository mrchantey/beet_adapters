//! [`TwilioReader`], Twilio's refusals.
use beet::prelude::*;

/// Reads the `{code, message, more_info, status}` of
/// <https://www.twilio.com/docs/usage/twilios-response#response-formats-exceptions>.
pub(crate) struct TwilioReader;

#[derive(Deserialize)]
struct Refused {
	#[serde(default)]
	code: Option<u32>,
	message: String,
}

impl TwilioReader {
	/// The two numbers are talking in another conversation already.
	pub const PAIR_IN_USE: &'static str = "50416";

	/// What a [code](https://www.twilio.com/docs/api/errors) means where its
	/// status may not say, `None` for any other.
	fn kind(code: u32) -> Option<ApiFailureKind> {
		match code {
			20404 | 50050 | 50200 | 50300 | 50350 | 50402 | 50432 | 50500
			| 50507 => ApiFailureKind::NotFound,
			20429 | 50063 | 50074 => ApiFailureKind::Throttled,
			20409 | 50349 | 50353 | 50391 | 50404 | 50416 | 50419 | 50433
			| 50449 | 50514 => ApiFailureKind::Conflict,
			// closed for good, not yet begun, or not allowed
			50377 | 50386 | 50413 | 50531 => ApiFailureKind::Forbidden,
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for TwilioReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refused) = serde_json::from_slice::<Refused>(body) {
			failure.message = refused.message;
			if let Some(code) = refused.code {
				failure.kind = Self::kind(code).unwrap_or(failure.kind);
				if matches!(code, 20403 | 70051) {
					failure.message.push_str(
						": a restricted key may lack the permission, or the \
						 account be suspended",
					);
				}
				failure.code = code.to_string().into();
			}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_refusal() {
		let read = |status, body: &str| {
			TwilioReader.read(
				"send message",
				StatusCode::new(status),
				&HeaderMap::new(),
				body.as_bytes(),
			)
		};
		read(200, r#"{"message": "hello"}"#).xpect_none();
		// the sample of the page on responses
		let failure = read(
			400,
			r#"{"status": 400, "message": "No to number is specified", "code": 21201, "more_info": "https://www.twilio.com/docs/errors/21201"}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.as_str().xpect_eq("21201");
		failure
			.message
			.as_str()
			.xpect_eq("No to number is specified");
		read(
			400,
			r#"{"status": 400, "message": "Conversation not found", "code": 50350}"#,
		)
		.unwrap()
		.kind
		.xpect_eq(ApiFailureKind::NotFound);
		read(503, "<html>")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}
}
