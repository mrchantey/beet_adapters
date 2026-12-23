//! [`PayPalReader`], what a reply of PayPal's means.
use beet::prelude::*;

/// Reads a refusal as PayPal
/// [words one](https://developer.paypal.com/api/rest/responses/), by the issue
/// it names before its status.
#[derive(Debug, Default, Clone, Copy)]
pub struct PayPalReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	name: SmolStr,
	message: String,
	/// What PayPal's support asks for.
	debug_id: SmolStr,
	details: Vec<RefusalDetail>,
	/// Of the token endpoint, which words its own.
	error: SmolStr,
	error_description: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusalDetail {
	issue: SmolStr,
	description: String,
	/// Where in the request, ie `/amount/value`.
	field: Option<SmolStr>,
}

impl ReplyReader for PayPalReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let name = match refusal.name.is_empty() {
			true => refusal.error,
			false => refusal.name,
		};
		let detail = refusal.details.into_iter().next().unwrap_or_default();
		failure.kind = match (status.as_u16(), detail.issue.as_str()) {
			// another under the same id is still at work, which waiting ends
			(_, "PREVIOUS_REQUEST_IN_PROGRESS") => ApiFailureKind::Unavailable,
			// the item is another's, whatever the app may do
			(403, "PERMISSION_DENIED") => ApiFailureKind::Forbidden,
			// "Authorization failed due to insufficient permissions"
			(403, _) if name.ends_with("AUTHORIZED") => {
				ApiFailureKind::MissingScope
			}
			// what may never succeed as it was asked
			(422, _) => ApiFailureKind::Invalid,
			_ => failure.kind,
		};
		failure.code = match detail.issue.is_empty() {
			true => name,
			false => detail.issue,
		};
		// the most said of it, and never the value it quotes back
		let said = [
			detail.description,
			refusal.message,
			refusal.error_description,
		]
		.into_iter()
		.find(|said| !said.is_empty());
		if let Some(said) = said {
			failure.message = match refusal.debug_id.is_empty() {
				true => said,
				false => format!("{said} (debug id {})", refusal.debug_id),
			};
		}
		failure.field = detail.field;
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(status: u16, body: serde_json::Value) -> ApiFailure {
		PayPalReader
			.read(
				"refund",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.to_string().as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_an_issue_before_a_status() {
		for (status, name, issue, kind) in [
			(
				422,
				"UNPROCESSABLE_ENTITY",
				"REFUND_AMOUNT_EXCEEDED",
				ApiFailureKind::Invalid,
			),
			(
				409,
				"RESOURCE_CONFLICT",
				"PREVIOUS_REQUEST_IN_PROGRESS",
				ApiFailureKind::Unavailable,
			),
			(
				403,
				"NOT_AUTHORIZED",
				"PERMISSION_DENIED",
				ApiFailureKind::Forbidden,
			),
		] {
			let failure = read(
				status,
				json!({ "name": name, "details": [{ "issue": issue }] }),
			);
			(failure.kind, failure.code.as_str()).xpect_eq((kind, issue));
		}
		for (status, name, kind) in [
			(401, "AUTHENTICATION_FAILURE", ApiFailureKind::Unauthorized),
			(403, "NOT_AUTHORIZED", ApiFailureKind::MissingScope),
			(403, "UNAUTHORIZED", ApiFailureKind::MissingScope),
			(404, "RESOURCE_NOT_FOUND", ApiFailureKind::NotFound),
			(429, "RATE_LIMIT_REACHED", ApiFailureKind::Throttled),
			(500, "INTERNAL_SERVER_ERROR", ApiFailureKind::Unavailable),
		] {
			let failure = read(status, json!({ "name": name }));
			(failure.kind, failure.code.as_str()).xpect_eq((kind, name));
		}
	}

	/// What was sent wrong is named, and never said back.
	#[beet::test]
	fn names_the_field_and_not_its_value() {
		let failure = read(
			400,
			json!({
				"name": "INVALID_REQUEST",
				"message": "Request is not well-formed.",
				"debug_id": "78916e688cf7f",
				"details": [{
					"issue": "INVALID_STRING_LENGTH",
					"field": "/note_to_payer",
					"value": "Dear Wren",
					"description": "The value of a field is too long.",
				}],
			}),
		);
		failure.field.xpect_eq(Some("/note_to_payer".into()));
		failure.message.xpect_eq(
			"The value of a field is too long. (debug id 78916e688cf7f)",
		);
	}

	#[beet::test]
	fn reads_a_token_refused() {
		let failure = read(
			401,
			json!({
				"error": "invalid_client",
				"error_description": "Client Authentication failed",
			}),
		);
		failure.code.xpect_eq("invalid_client");
		failure.message.xpect_eq("Client Authentication failed");
	}
}
