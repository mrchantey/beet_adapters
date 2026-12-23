//! [`AsanaReader`], what a reply of Asana's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [status](https://developers.asana.com/docs/errors), with what Asana says of
/// it.
///
/// A `412` is how `/events` hands over the token to follow it by, so it is
/// read as a reply. A `402` is something the workspace does not pay for.
#[derive(Debug, Default, Clone, Copy)]
pub struct AsanaReader;

#[derive(Deserialize)]
struct Refusal {
	errors: Vec<RefusalError>,
}

#[derive(Deserialize)]
struct RefusalError {
	#[serde(default)]
	message: String,
	/// Of a `500`, by which Asana's support finds what happened.
	#[serde(default)]
	phrase: Option<String>,
}

impl Refusal {
	fn message(&self) -> String {
		self.errors
			.iter()
			.map(|error| match &error.phrase {
				Some(phrase) => format!("{} ({phrase})", error.message),
				None => error.message.clone(),
			})
			.collect::<Vec<_>>()
			.join(", ")
	}
}

impl ReplyReader for AsanaReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		if status.as_u16() == 412 {
			return None;
		}
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if status.as_u16() == 402 {
			failure.kind = ApiFailureKind::Forbidden;
		}
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body)
			&& !refusal.errors.is_empty()
		{
			failure.message = refusal.message();
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		let mut headers = HeaderMap::default();
		headers.set_raw("retry-after", "30");
		AsanaReader.read(
			"read task",
			StatusCode::new(status),
			&headers,
			body.as_bytes(),
		)
	}

	/// The bodies are those of
	/// [errors](https://developers.asana.com/docs/errors) and
	/// [rate limits](https://developers.asana.com/docs/rate-limits).
	#[beet::test]
	fn keeps_what_asana_says() {
		let invalid = read(
			400,
			r#"{"errors": [{"message": "workspace: Missing input"}]}"#,
		)
		.unwrap();
		invalid.kind.xpect_eq(ApiFailureKind::Invalid);
		invalid.message.xpect_eq("workspace: Missing input");

		let throttled = read(
			429,
			r#"{"errors": [{"message": "You've made too many requests and hit a rate limit. Please retry after the given amount of time."}]}"#,
		)
		.unwrap();
		throttled.kind.xpect_eq(ApiFailureKind::Throttled);
		throttled.retry_at.xpect_some();

		read(
			500,
			r#"{"errors": [{"message": "Server Error", "phrase": "6 sad squid snuggle softly"}]}"#,
		)
		.unwrap()
		.message
		.xpect_eq("Server Error (6 sad squid snuggle softly)");
	}

	/// What is not paid for is refused however often it is asked, and a token
	/// handed over is no refusal.
	#[beet::test]
	fn reads_its_own_statuses() {
		read(402, "")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
		read(412, r#"{"errors": [], "sync": "de4774f6"}"#).xpect_none();
	}
}
