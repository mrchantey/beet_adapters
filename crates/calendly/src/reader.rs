//! [`CalendlyReader`], what a reply of Calendly's means.
use beet::prelude::*;

/// Reads a refusal as Calendly words one, by its `title` where its status
/// covers several.
#[derive(Debug, Default, Clone, Copy)]
pub struct CalendlyReader;

/// A refusal's body, by
/// [the schema](https://developer.calendly.com/openapi/calendly-api.yaml).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	title: SmolStr,
	message: String,
	details: Vec<RefusedDetail>,
	required_scopes: Vec<SmolStr>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedDetail {
	message: String,
	parameter: Option<SmolStr>,
}

impl Refusal {
	/// What it says, each detail with the field it is of.
	fn message(&self) -> String {
		let scopes = match self.required_scopes.is_empty() {
			true => None,
			false => {
				Some(format!("it needs {}", self.required_scopes.join(" ")))
			}
		};
		core::iter::once(self.message.clone())
			.chain(self.details.iter().map(|detail| match &detail.parameter {
				Some(field) => format!("{field}: {}", detail.message),
				None => detail.message.clone(),
			}))
			.chain(scopes)
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(", ")
	}
}

impl CalendlyReader {
	/// When a `429` is over, said in
	/// [seconds](https://developer.calendly.com/api-docs/overview/rate-limits)
	/// by a header of Calendly's own.
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		headers
			.first_raw("x-ratelimit-reset")?
			.trim()
			.parse::<u64>()
			.ok()
			.map(|secs| Timestamp::now() + Duration::from_secs(secs))
	}
}

impl ReplyReader for CalendlyReader {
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
		let field = refusal
			.details
			.iter()
			.find_map(|detail| detail.parameter.clone());
		ApiFailure {
			kind: match refusal.title.as_str() {
				"Insufficient scope" => ApiFailureKind::MissingScope,
				_ => failure.kind,
			},
			message: refusal.message(),
			code: refusal.title,
			field: field.or(failure.field),
			retry_at: match failure.kind {
				ApiFailureKind::Throttled => {
					failure.retry_at.or_else(|| Self::retry_at(headers))
				}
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

	fn read(status: u16, headers: &HeaderMap, body: &str) -> ApiFailure {
		CalendlyReader
			.read(
				"list events",
				StatusCode::new(status),
				headers,
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Each as the schema has it.
	#[beet::test]
	fn reads_a_refusal() {
		let none = HeaderMap::default();
		let failure = read(
			403,
			&none,
			r#"{"title": "Insufficient scope", "message": "This operation requires the scopes listed in the 'required_scopes' array.", "required_scopes": ["scheduled_events:read"]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::MissingScope);
		failure
			.message
			.xpect_ends_with("it needs scheduled_events:read");
		let failure = read(
			400,
			&none,
			r#"{"title": "Invalid Argument", "message": "The supplied parameters are invalid.", "details": [{"parameter": "start_time", "message": "must be in the future"}]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("start_time".into()));
		failure
			.message
			.xpect_ends_with("start_time: must be in the future");
	}

	#[beet::test]
	fn reads_how_long_to_wait() {
		let mut headers = HeaderMap::default();
		headers.set_raw("x-ratelimit-reset", "60");
		let failure = read(429, &headers, "");
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		(failure.retry_at.unwrap() > Timestamp::now()).xpect_true();
	}
}
