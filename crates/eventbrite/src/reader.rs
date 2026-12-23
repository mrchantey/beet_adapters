//! [`EventbriteReader`], what a reply of Eventbrite's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by the
/// [error](https://www.eventbrite.com/platform/api#/introduction/errors) its
/// body names, many of them a `400` whatever they are of.
#[derive(Debug, Default, Clone, Copy)]
pub struct EventbriteReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	/// A constant, ie `VENUE_AND_ONLINE`.
	error: SmolStr,
	error_description: String,
	/// The fields it is about and what is wrong with each, in no documented
	/// shape.
	error_detail: Json,
}

impl Refusal {
	/// The first field `held` speaks of, by its innermost name.
	fn field(held: &Json) -> Option<SmolStr> {
		let (name, inner) = held.as_object()?.iter().next()?;
		Self::field(inner).unwrap_or_else(|| name.into()).xsome()
	}
}

impl ReplyReader for EventbriteReader {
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
		let kind = match refusal.error.as_str() {
			"INVALID_AUTH" | "INVALID_AUTH_HEADER" => {
				ApiFailureKind::Unauthorized
			}
			"BAD_CONTINUATION_TOKEN" => ApiFailureKind::CursorExpired,
			// no longer to be bought
			"ORDER_EXPIRED" => ApiFailureKind::NotFound,
			"ALREADY_PUBLISHED_OR_DELETED"
			| "NOT_PUBLISHED"
			| "CANNOT_UNPUBLISH"
			| "ALREADY_CANCELED"
			| "CANNOT_CANCEL" => ApiFailureKind::Conflict,
			// of an hour, the only limit there is
			"HIT_RATE_LIMIT" => ApiFailureKind::QuotaSpent,
			_ => failure.kind,
		};
		ApiFailure {
			kind,
			field: Refusal::field(&refusal.error_detail).or(failure.field),
			message: match refusal.error_description.is_empty() {
				true => failure.message,
				false => refusal.error_description,
			},
			code: match refusal.error.is_empty() {
				true => failure.code,
				false => refusal.error,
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
		EventbriteReader
			.read(
				"get event",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Errors the status alone would read as another thing.
	#[beet::test]
	fn reads_what_a_status_does_not_say() {
		for (status, error, kind) in [
			(400, "INVALID_AUTH", ApiFailureKind::Unauthorized),
			(401, "NO_AUTH", ApiFailureKind::Unauthorized),
			(400, "BAD_CONTINUATION_TOKEN", ApiFailureKind::CursorExpired),
			(400, "ORDER_EXPIRED", ApiFailureKind::NotFound),
			(400, "CANNOT_CANCEL", ApiFailureKind::Conflict),
			(400, "NO_VENUE", ApiFailureKind::Invalid),
			(403, "NOT_AUTHORIZED", ApiFailureKind::Forbidden),
			(429, "HIT_RATE_LIMIT", ApiFailureKind::QuotaSpent),
		] {
			let failure = read(status, &format!(r#"{{"error": "{error}"}}"#));
			failure.kind.xpect_eq(kind);
			failure.code.xpect_eq(error);
		}
	}

	#[beet::test]
	fn names_the_field() {
		let failure = read(
			400,
			r#"{"error": "ARGUMENTS_ERROR", "status_code": 400,
			"error_description": "There are errors with your arguments.",
			"error_detail": {"ARGUMENTS_ERROR": {"event.name.html": ["MISSING"]}}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("event.name.html".into()));
		failure
			.message
			.xpect_eq("There are errors with your arguments.");
	}
}
