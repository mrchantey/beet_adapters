//! [`KlaviyoReader`], what a reply of Klaviyo's means.
use beet::prelude::*;

/// Reads a refusal by its status, with what the first of its
/// [errors](https://developers.klaviyo.com/en/docs/rate_limits_and_error_handling)
/// says.
#[derive(Debug, Default, Clone, Copy)]
pub struct KlaviyoReader;

#[derive(Deserialize)]
struct Refusal {
	errors: Vec<RefusalError>,
}

#[derive(Deserialize)]
struct RefusalError {
	code: SmolStr,
	#[serde(default)]
	detail: String,
	#[serde(default)]
	source: Option<RefusalSource>,
}

/// Where in a body, or which parameter, was wrong.
#[derive(Deserialize)]
struct RefusalSource {
	/// Such as `/data/attributes/email`.
	#[serde(default)]
	pointer: Option<SmolStr>,
	#[serde(default)]
	parameter: Option<SmolStr>,
}

impl RefusalSource {
	fn field(self) -> Option<SmolStr> {
		self.pointer
			.as_deref()
			.and_then(|pointer| pointer.rsplit('/').next())
			.filter(|field| !field.is_empty() && *field != "data")
			.map(SmolStr::new)
			.or(self.parameter)
			.filter(|field| !field.is_empty())
	}
}

impl ReplyReader for KlaviyoReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let said = serde_json::from_slice::<Refusal>(body)
			.ok()
			.and_then(|refusal| refusal.errors.into_iter().next());
		if let Some(said) = said {
			failure.code = said.code;
			failure.message = said.detail;
			failure.field = said.source.and_then(RefusalSource::field);
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		KlaviyoReader
			.read(
				"create contact",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_the_field_refused() {
		let refusal = |source: &str| {
			format!(
				r#"{{"errors": [{{
				"id": "67ed6dbf-1653-499b-a11d-30310aa01ff7", "status": 400,
				"code": "invalid", "title": "Invalid input.",
				"detail": "Invalid email address", "source": {source}}}]}}"#
			)
		};
		let failure =
			read(400, &refusal(r#"{"pointer": "/data/attributes/email"}"#));
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("invalid");
		failure.message.xpect_eq("Invalid email address");
		failure.field.xpect_eq(Some("email".into()));
		read(
			400,
			&refusal(r#"{"pointer": "/data/", "parameter": "filter"}"#),
		)
		.field
		.xpect_eq(Some("filter".into()));
		read(400, &refusal(r#"{"pointer": "/data"}"#))
			.field
			.xpect_none();
	}

	/// What no error is in still says what its status does.
	#[beet::test]
	fn reads_a_status_alone() {
		read(503, "<html>")
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
		read(403, "").kind.xpect_eq(ApiFailureKind::Forbidden);
	}
}
