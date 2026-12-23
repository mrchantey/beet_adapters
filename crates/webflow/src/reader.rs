//! [`WebflowReader`], what a reply of Webflow's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by the
/// [code](https://developers.webflow.com/data/reference/error-handling) its
/// body gives, and what its details say of it.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebflowReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: SmolStr,
	message: String,
	/// Each a text, or an object naming a field and what is wrong with it.
	details: Vec<Json>,
}

impl WebflowReader {
	/// "[Typically, this reset time is 60 seconds](https://developers.webflow.com/data/reference/rate-limits)",
	/// for a refusal whose header says nothing.
	const WAIT: Duration = Duration::from_secs(60);
}

impl ReplyReader for WebflowReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		if refusal.code.is_empty() {
			return failure.xsome();
		}
		let kind = match refusal.code.as_str() {
			"missing_scopes" => ApiFailureKind::MissingScope,
			_ => failure.kind,
		};
		// 1. what it says, whole
		let details = refusal.details.iter().filter_map(|detail| {
			let text = detail.as_str().or(detail["description"].as_str())?;
			match detail["param"].as_str() {
				Some(param) => format!("{param}: {text}"),
				None => text.to_string(),
			}
			.xsome()
		});
		let message = [refusal.message.clone()]
			.into_iter()
			.chain(details)
			.collect::<Vec<_>>()
			.join("; ");
		// 2. and the field it is of
		ApiFailure {
			kind,
			code: refusal.code,
			message,
			field: refusal
				.details
				.iter()
				.find_map(|detail| detail["param"].as_str())
				.map(Into::into)
				.or(failure.field),
			retry_at: match kind {
				ApiFailureKind::Throttled => failure
					.retry_at
					.or_else(|| Some(Timestamp::now() + Self::WAIT)),
				_ => failure.retry_at,
			},
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		WebflowReader
			.read(
				"update article",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn says_what_is_wrong() {
		let failure = read(
			400,
			r#"{"code": "validation_error", "message": "Validation Error",
			"details": [{"param": "slug", "description": "Already taken"},
			"or something else"]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("validation_error");
		failure.message.xpect_eq(
			"Validation Error; slug: Already taken; or something else",
		);
		failure.field.unwrap().xpect_eq("slug");
	}

	#[beet::test]
	fn tells_a_missing_scope() {
		read(403, r#"{"code": "missing_scopes", "message": "Missing"}"#)
			.kind
			.xpect_eq(ApiFailureKind::MissingScope);
		read(403, r#"{"code": "forbidden", "message": "Forbidden"}"#)
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}
}
