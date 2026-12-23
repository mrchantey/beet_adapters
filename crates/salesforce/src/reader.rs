//! [`SalesforceReader`], what a reply of Salesforce's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [code](https://developer.salesforce.com/docs/atlas.en-us.api.meta/api/sforce_api_calls_concepts_core_data_objects.htm),
/// and by its [status](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/errorcodes.htm)
/// where the code says no more.
#[derive(Debug, Default, Clone, Copy)]
pub struct SalesforceReader;

/// One of the list each refusal is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Refusal {
	#[serde(default)]
	message: String,
	error_code: SmolStr,
	#[serde(default)]
	fields: Vec<SmolStr>,
}

impl ReplyReader for SalesforceReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if status.as_u16() == 420 {
			// "doesn't have routing information available for this host"
			failure.kind = ApiFailureKind::Unavailable;
		}
		let Some(said) = serde_json::from_slice::<Vec<Refusal>>(body)
			.ok()
			.and_then(|said| said.into_iter().next())
		else {
			return failure.xsome();
		};
		failure.kind = match said.error_code.as_str() {
			// two that no fresh token puts right, by what
			// [jsforce](https://github.com/jsforce/jsforce/blob/main/src/http-api.ts)
			// tells apart
			"INVALID_SESSION_ID"
				if said.message.contains("not valid for use with the REST") =>
			{
				ApiFailureKind::MissingScope
			}
			"INVALID_SESSION_ID"
				if said.message.contains("not attached to Agent") =>
			{
				ApiFailureKind::Forbidden
			}
			"INVALID_SESSION_ID" => ApiFailureKind::Unauthorized,
			// of those running together, or of a day's
			"REQUEST_LIMIT_EXCEEDED" if said.message.contains("Concurrent") => {
				ApiFailureKind::Throttled
			}
			"REQUEST_LIMIT_EXCEEDED" => ApiFailureKind::QuotaSpent,
			// what was deleted since is no longer all known, or is too much to
			// answer at once
			"INVALID_REPLICATION_DATE" | "EXCEEDED_ID_LIMIT" => {
				ApiFailureKind::CursorExpired
			}
			// another was writing the record, so nothing was written
			"UNABLE_TO_LOCK_ROW" => ApiFailureKind::Throttled,
			"API_CURRENTLY_DISABLED"
			| "SERVER_UNAVAILABLE"
			| "QUERY_TIMEOUT"
			| "REQUEST_RUNNING_TOO_LONG" => ApiFailureKind::Unavailable,
			"DUPLICATES_DETECTED" | "DUPLICATE_VALUE" => {
				ApiFailureKind::Conflict
			}
			"ENTITY_IS_DELETED" | "NOT_FOUND" => ApiFailureKind::NotFound,
			code if code.starts_with("INSUFFICIENT_ACCESS") => {
				ApiFailureKind::Forbidden
			}
			_ => failure.kind,
		};
		failure.code = said.error_code;
		failure.message = said.message;
		failure.field = said.fields.into_iter().next();
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, code: &str, message: &str) -> ApiFailureKind {
		let body =
			format!(r#"[{{ "message": "{message}", "errorCode": "{code}" }}]"#);
		SalesforceReader
			.read(
				"read contact",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
			.kind
	}

	#[beet::test]
	fn tells_refusals_of_one_status_apart() {
		let session = "INVALID_SESSION_ID";
		for (status, code, message, kind) in [
			(
				401,
				session,
				"Session expired or invalid",
				ApiFailureKind::Unauthorized,
			),
			(
				401,
				session,
				"This session is not valid for use with the REST API",
				ApiFailureKind::MissingScope,
			),
			(
				403,
				"REQUEST_LIMIT_EXCEEDED",
				"TotalRequests Limit exceeded.",
				ApiFailureKind::QuotaSpent,
			),
			(
				403,
				"REQUEST_LIMIT_EXCEEDED",
				"ConcurrentRequests (Concurrent API Requests) Limit exceeded.",
				ApiFailureKind::Throttled,
			),
			(
				400,
				"UNABLE_TO_LOCK_ROW",
				"unable to obtain exclusive access to this record",
				ApiFailureKind::Throttled,
			),
			(
				400,
				"DUPLICATES_DETECTED",
				"Use one of these records?",
				ApiFailureKind::Conflict,
			),
			(
				400,
				"INVALID_REPLICATION_DATE",
				"startDate before org replication enabled date",
				ApiFailureKind::CursorExpired,
			),
			(
				400,
				"MALFORMED_QUERY",
				"unexpected token",
				ApiFailureKind::Invalid,
			),
		] {
			read(status, code, message).xpect_eq(kind);
		}
	}

	/// The [example](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/errorcodes.htm)
	/// its errors are explained by.
	#[beet::test]
	fn reads_the_field_refused() {
		let failure = SalesforceReader
			.read(
				"update contact",
				StatusCode::BAD_REQUEST,
				&HeaderMap::default(),
				br#"[{ "fields": ["Id"],
					"message": "Account ID: id value of incorrect type: 001900K0001pPuOAAU",
					"errorCode": "MALFORMED_ID" }]"#,
			)
			.unwrap();
		failure.code.xpect_eq("MALFORMED_ID");
		failure.field.xpect_eq(Some("Id".into()));
	}
}
