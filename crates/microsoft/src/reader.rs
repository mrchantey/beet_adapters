//! [`MicrosoftReader`], what a refusal of Microsoft Graph's means.
use beet::prelude::*;

/// Reads a refusal of any Microsoft Graph api by the codes in its body, else by
/// its status.
///
/// | Code or status | Kind |
/// |---|---|
/// | `ErrorItemNotFound`, `ErrorInvalidIdMalformed` | [`NotFound`](ApiFailureKind::NotFound) |
/// | `410`, `syncStateNotFound`, `syncStateInvalid`, `resyncRequired` | [`CursorExpired`](ApiFailureKind::CursorExpired) |
/// | `509`, `TooManyRequests`, `ApplicationThrottled`, `activityLimitReached` | [`Throttled`](ApiFailureKind::Throttled) |
/// | `507`, `ErrorQuotaExceeded`, `quotaLimitReached` | [`QuotaSpent`](ApiFailureKind::QuotaSpent) |
/// | `nameAlreadyExists` | [`Conflict`](ApiFailureKind::Conflict) |
///
/// An error holds errors, each nearer the cause, and the innermost known is the
/// one read
/// ([Error responses](https://learn.microsoft.com/en-us/graph/errors)).
/// Exchange's own codes are its
/// [ResponseCode](https://learn.microsoft.com/en-us/exchange/client-developer/web-service-reference/responsecode).
#[derive(Debug, Default, Clone, Copy)]
pub struct MicrosoftReader;

/// What a refusal's body holds.
#[derive(Deserialize)]
struct GraphRefusal {
	error: GraphError,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GraphError {
	code: Option<SmolStr>,
	message: Option<String>,
	target: Option<SmolStr>,
	/// Written in either case.
	#[serde(rename = "innerError", alias = "innererror")]
	inner_error: Option<Box<GraphError>>,
}

impl GraphError {
	/// Its own code and that of each error within, the innermost last.
	fn codes(&self) -> Vec<&SmolStr> {
		core::iter::successors(Some(self), |error| error.inner_error.as_deref())
			.filter_map(|error| error.code.as_ref())
			.collect()
	}

	/// What a code means where its status does not say.
	fn kind(code: &str) -> Option<ApiFailureKind> {
		match code {
			// an id that is none at all is refused with a `400`
			"ErrorItemNotFound" | "ErrorInvalidIdMalformed" => {
				ApiFailureKind::NotFound
			}
			code if [
				"syncStateNotFound",
				"syncStateInvalid",
				"resyncRequired",
			]
			.iter()
			.any(|known| known.eq_ignore_ascii_case(code)) =>
			{
				ApiFailureKind::CursorExpired
			}
			"TooManyRequests"
			| "ApplicationThrottled"
			| "activityLimitReached" => ApiFailureKind::Throttled,
			// a workbook's session, by workbook-error-handling, whatever the
			// status and the codes beneath, which only help a person look
			code if code.get(..14).is_some_and(|code| {
				code.eq_ignore_ascii_case("invalidSession")
			}) =>
			{
				ApiFailureKind::Conflict
			}
			// known, so a detail beneath it does not hide it, a drive's codes
			// being looked for at every depth
			// (https://learn.microsoft.com/en-us/onedrive/developer/rest-api/concepts/errors)
			"nameAlreadyExists" => ApiFailureKind::Conflict,
			"ErrorQuotaExceeded" | "quotaLimitReached" => {
				ApiFailureKind::QuotaSpent
			}
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for MicrosoftReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		match status.as_u16() {
			410 => failure.kind = ApiFailureKind::CursorExpired,
			507 => failure.kind = ApiFailureKind::QuotaSpent,
			// an app past its bandwidth, to be asked again later
			509 => failure.kind = ApiFailureKind::Throttled,
			_ => {}
		}
		let Ok(GraphRefusal { error }) = serde_json::from_slice(body) else {
			return Some(failure);
		};
		let codes = error.codes();
		let known = codes.iter().rev().find_map(|code| {
			GraphError::kind(code).map(|kind| (kind, SmolStr::clone(code)))
		});
		match known {
			Some((kind, code)) => {
				failure.kind = kind;
				failure.code = code;
			}
			None => {
				failure.code =
					codes.last().copied().cloned().unwrap_or_default();
			}
		}
		failure.retry_at = match failure.kind {
			ApiFailureKind::Throttled | ApiFailureKind::Unavailable => {
				ApiFailure::retry_after(headers)
			}
			_ => None,
		};
		if let Some(message) = error.message.filter(|text| !text.is_empty()) {
			failure.message = message;
		}
		failure.field = error.target;
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		let mut headers = HeaderMap::new();
		headers.set_raw("Retry-After", "10");
		MicrosoftReader
			.read("list", StatusCode::new(status), &headers, body.as_bytes())
			.unwrap()
	}

	/// The innermost code known is the cause, as the page cited has it.
	#[beet::test]
	fn reads_the_innermost_code() {
		let failure = read(
			400,
			r#"{"error": {"code": "badRequest", "message": "No.",
				"innererror": {"code": "invalidRange",
					"innererror": {"code": "syncStateNotFound",
						"request-id": "1"}}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::CursorExpired);
		failure.code.as_str().xpect_eq("syncStateNotFound");
		failure.message.as_str().xpect_eq("No.");
		// one known is found above a detail that is not
		let failure = read(
			409,
			r#"{"error": {"code": "nameAlreadyExists",
				"innererror": {"code": "accessRestricted"}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Conflict);
		failure.code.as_str().xpect_eq("nameAlreadyExists");
		// one it does not know is still told
		let failure = read(
			400,
			r#"{"error": {"code": "badRequest",
				"innerError": {"code": "invalidRange"}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.as_str().xpect_eq("invalidRange");
	}

	#[beet::test]
	fn reads_what_a_status_does_not_say() {
		for (status, code, kind) in [
			(400, "ErrorInvalidIdMalformed", ApiFailureKind::NotFound),
			(403, "ErrorAccessDenied", ApiFailureKind::Forbidden),
			(429, "ApplicationThrottled", ApiFailureKind::Throttled),
			(403, "quotaLimitReached", ApiFailureKind::QuotaSpent),
		] {
			let failure =
				read(status, &format!(r#"{{"error": {{"code": "{code}"}}}}"#));
			failure.kind.xpect_eq(kind);
			failure
				.retry_at
				.is_some()
				.xpect_eq(kind == ApiFailureKind::Throttled);
		}
	}

	#[beet::test]
	fn falls_back_to_the_status() {
		read(410, "").kind.xpect_eq(ApiFailureKind::CursorExpired);
		read(404, "<html>").kind.xpect_eq(ApiFailureKind::NotFound);
		read(507, "{}").kind.xpect_eq(ApiFailureKind::QuotaSpent);
		read(509, "{}").kind.xpect_eq(ApiFailureKind::Throttled);
		MicrosoftReader
			.read("list", StatusCode::new(202), &HeaderMap::new(), b"")
			.xpect_none();
	}
}
