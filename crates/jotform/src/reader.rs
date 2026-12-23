//! [`JotformReader`], what a reply of Jotform's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal as Jotform words one, by the
/// [status and the message](https://www.jotform.com/developers/api/troubleshooting/)
/// of its body, the body's status counting where the reply's own says all is
/// well.
#[derive(Debug, Default, Clone, Copy)]
pub struct JotformReader;

/// What wraps every answer, less the answer.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Envelope {
	#[serde(rename = "responseCode")]
	response_code: Option<u16>,
	message: Json,
	/// Where an account of another region is kept.
	location: Json,
}

impl ReplyReader for JotformReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let said = serde_json::from_slice::<Envelope>(body).unwrap_or_default();
		// 1. an account kept elsewhere, as Jotform's own
		// [script](https://js.jotform.com/JotForm.js) reads it
		if said.response_code == Some(301) {
			let place = said.location.as_str().unwrap_or("another region");
			let message = format!(
				"the account is kept at `{place}`, so name that as its `host`"
			);
			return ApiFailure::new(ApiFailureKind::Invalid, message).xsome();
		}
		// 2. a refusal, by whichever status is one
		let status = said
			.response_code
			.filter(|code| status.is_success() && *code >= 400)
			.map_or(status, StatusCode::new);
		let failure = StatusReader.read(action, status, headers, body)?;
		let message = said.message.as_str().unwrap_or_default();
		ApiFailure {
			// ["API-Limit exceeded"](https://www.jotform.com/help/406-daily-api-call-limits/),
			// of the day's calls
			kind: match message.to_lowercase().contains("api-limit") {
				true => ApiFailureKind::QuotaSpent,
				false => failure.kind,
			},
			message: message.into(),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		JotformReader.read(
			"get form",
			StatusCode::new(status),
			&HeaderMap::default(),
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn reads_a_refusal() {
		let kind = |status, body| read(status, body).unwrap().kind;
		read(
			200,
			r#"{"responseCode":200,"message":"success","content":[]}"#,
		)
		.xpect_none();
		kind(404, r#"{"responseCode":404,"message":"User not found"}"#)
			.xpect_eq(ApiFailureKind::NotFound);
		kind(200, r#"{"responseCode":401,"message":"Not authorized"}"#)
			.xpect_eq(ApiFailureKind::Unauthorized);
		kind(429, r#"{"message":"API-Limit exceeded"}"#)
			.xpect_eq(ApiFailureKind::QuotaSpent);
		// a gateway's own page
		kind(503, "<html>").xpect_eq(ApiFailureKind::Unavailable);
		read(
			200,
			r#"{"responseCode":301,"location":"eu-api.jotform.com"}"#,
		)
		.unwrap()
		.message
		.xpect_contains("eu-api.jotform.com");
	}
}
