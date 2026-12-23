//! [`HubSpotReader`], what a reply of HubSpot's means.
use beet::prelude::*;

/// Reads a refusal by its status and by what its
/// [body](https://developers.hubspot.com/docs/api-reference/latest/error-handling)
/// says, every field of which HubSpot calls optional.
#[derive(Debug, Default, Clone, Copy)]
pub struct HubSpotReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	message: String,
	category: SmolStr,
	/// Which limit was met, ie `DAILY`.
	#[serde(rename = "policyName")]
	policy: SmolStr,
	context: RefusalContext,
	errors: Vec<RefusalDetail>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusalDetail {
	code: SmolStr,
	/// The parameter it was found in.
	#[serde(rename = "in")]
	place: Option<SmolStr>,
	context: RefusalContext,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RefusalContext {
	missing_scopes: Vec<SmolStr>,
	property_name: Vec<SmolStr>,
	invalid_property_name: Vec<SmolStr>,
}

impl RefusalContext {
	fn property(&self) -> Option<SmolStr> {
		self.property_name
			.first()
			.or(self.invalid_property_name.first())
			.cloned()
	}
}

impl ReplyReader for HubSpotReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		// 1. statuses of its own
		match status.as_u16() {
			// "locks will last for 2 seconds"
			423 => {
				failure.kind = ApiFailureKind::Unavailable;
				failure.retry_at =
					Some(Timestamp::now() + Duration::from_secs(2));
			}
			// moving between regions, for up to a day
			477 => {
				failure.kind = ApiFailureKind::Unavailable;
				failure.retry_at = ApiFailure::retry_after(headers);
			}
			_ => {}
		}
		// 2. what it says
		let Ok(said) = serde_json::from_slice::<Refusal>(body) else {
			return failure.xsome();
		};
		let contexts = || {
			core::iter::once(&said.context)
				.chain(said.errors.iter().map(|error| &error.context))
		};
		let missing = contexts()
			.flat_map(|context| &context.missing_scopes)
			.map(SmolStr::as_str)
			.collect::<Vec<_>>()
			.join(", ");
		failure.field =
			contexts().find_map(RefusalContext::property).or_else(|| {
				said.errors.iter().find_map(|error| error.place.clone())
			});
		failure.code = said
			.errors
			.iter()
			.map(|error| &error.code)
			.chain([&said.policy, &said.category])
			.find(|code| !code.is_empty())
			.cloned()
			.unwrap_or_default();
		failure.message = said.message;
		// 3. which of two a status may be
		match failure.kind {
			ApiFailureKind::Forbidden if !missing.is_empty() => {
				failure.kind = ApiFailureKind::MissingScope;
				if !failure.message.contains(&missing) {
					failure.message =
						format!("{} (it needs {missing})", failure.message);
				}
			}
			ApiFailureKind::Throttled if said.policy == "DAILY" => {
				failure.kind = ApiFailureKind::QuotaSpent;
			}
			// the limit is of ten seconds, which only its headers say
			ApiFailureKind::Throttled if failure.retry_at.is_none() => {
				failure.retry_at = headers
					.first_raw("X-HubSpot-RateLimit-Interval-Milliseconds")
					.and_then(|millis| millis.parse().ok())
					.map(|millis| {
						Timestamp::now() + Duration::from_millis(millis)
					});
			}
			_ => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		HubSpotReader
			.read(
				"create contact",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// The [example](https://developers.hubspot.com/docs/api-reference/latest/error-handling)
	/// its errors are explained by.
	#[beet::test]
	fn reads_the_property_refused() {
		let failure = read(
			400,
			r#"{
				"status": "error",
				"message": "This will be a human readable message with details about the error.",
				"errors": [{
					"message": "discount was not a valid number",
					"code": "INVALID_INTEGER",
					"context": { "propertyName": ["discount"] }
				}],
				"category": "VALIDATION_ERROR",
				"correlationId": "a43683b0-5717-4ceb-80b4-104d02915d8c"
			}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("INVALID_INTEGER");
		failure.field.xpect_eq(Some("discount".into()));
	}

	#[beet::test]
	fn tells_a_scope_from_a_refusal() {
		let failure = read(
			403,
			r#"{ "message": "This app hasn't been granted all required scopes",
				"category": "MISSING_SCOPES",
				"errors": [{ "message": "One or more is required",
					"context": { "missingScopes": ["crm.objects.contacts.read"] } }] }"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::MissingScope);
		failure.message.xpect_contains("crm.objects.contacts.read");
		read(403, r#"{ "message": "no" }"#)
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}

	/// The [body](https://developers.hubspot.com/docs/developer-tooling/platform/usage-guidelines)
	/// of a day's calls spent, beside one that waiting helps.
	#[beet::test]
	fn tells_a_day_from_ten_seconds() {
		let refusal = |policy: &str| {
			format!(
				r#"{{ "status": "error", "message": "You have reached your limit.",
				"errorType": "RATE_LIMIT", "policyName": "{policy}",
				"correlationId": "c033cdaa-2c40-4a64-ae48-b4cec88dad24" }}"#
			)
		};
		read(429, &refusal("DAILY"))
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
		read(429, &refusal("TEN_SECONDLY_ROLLING"))
			.kind
			.xpect_eq(ApiFailureKind::Throttled);
	}

	#[beet::test]
	fn reads_a_status_alone() {
		read(423, "").retry_at.xpect_some();
		for status in [423, 477, 502, 524] {
			read(status, "<html>")
				.kind
				.xpect_eq(ApiFailureKind::Unavailable);
		}
	}
}
