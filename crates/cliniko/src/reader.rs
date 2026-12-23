//! [`ClinikoReader`], what a reply of Cliniko's means.
use beet::prelude::*;

/// Reads a refusal by its status, and by the fields Cliniko names in one.
#[derive(Debug, Default, Clone, Copy)]
pub struct ClinikoReader;

/// A refusal's body, by
/// [the schema](https://docs.api.cliniko.com/_bundle/openapi.yaml).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	message: String,
	/// What is wrong with each field, by its name.
	errors: std::collections::BTreeMap<SmolStr, String>,
}

impl ClinikoReader {
	/// When a `429` is over, said in seconds since 1970 by
	/// [a header of its own](https://docs.api.cliniko.com/).
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		headers
			.first_raw("x-ratelimit-reset")?
			.trim()
			.parse::<i64>()
			.ok()
			.map(Timestamp::from_secs)
	}
}

impl ReplyReader for ClinikoReader {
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
		let message = core::iter::once(refusal.message)
			.filter(|text| !text.is_empty())
			.chain(
				refusal
					.errors
					.iter()
					.map(|(field, wrong)| format!("{field}: {wrong}")),
			)
			.collect::<Vec<_>>()
			.join(", ");
		ApiFailure {
			message: match message.is_empty() {
				true => failure.message,
				false => message,
			},
			field: refusal.errors.into_keys().next().or(failure.field),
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

	/// As the schema has it.
	#[beet::test]
	fn reads_what_is_wrong_with_a_field() {
		let failure = ClinikoReader
			.read(
				"create patient",
				StatusCode::new(422),
				&HeaderMap::default(),
				br#"{"message": "Validation Failed", "errors": {"last_name": "can't be blank"}}"#,
			)
			.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("last_name".into()));
		failure
			.message
			.xpect_eq("Validation Failed, last_name: can't be blank");
	}
}
