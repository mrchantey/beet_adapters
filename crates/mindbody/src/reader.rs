//! [`MindbodyReader`], what a reply of Mindbody's means.
use beet::prelude::*;

/// Reads a refusal by its status, and by the code either of Mindbody's APIs
/// names it with.
#[derive(Debug, Default, Clone, Copy)]
pub struct MindbodyReader;

/// A refusal's body: `Error` from the
/// [Public API](https://api.mindbodyonline.com/public/v6/swagger/doc), `errors`
/// from the [Webhooks API](https://developers.mindbodyonline.com/WebhooksDocumentation).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	#[serde(rename = "Error")]
	error: Option<PublicRefusal>,
	errors: Vec<HookRefusal>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct PublicRefusal {
	message: String,
	code: SmolStr,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HookRefusal {
	error_type: SmolStr,
	error_message: String,
}

impl ReplyReader for MindbodyReader {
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
		let (code, message) = match (refusal.error, refusal.errors.first()) {
			(Some(error), _) => (error.code, error.message),
			(None, Some(error)) => {
				(error.error_type.clone(), error.error_message.clone())
			}
			(None, None) => return Some(failure),
		};
		ApiFailure {
			kind: match code.as_str() {
				// a name or a password nobody there has, answered `403`
				"StaffMemberNotFound" => ApiFailureKind::Unauthorized,
				_ => failure.kind,
			},
			code,
			message: match message.is_empty() {
				true => failure.message,
				false => message,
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
		MindbodyReader
			.read(
				"ask",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Each in the shape of the API it is from.
	#[beet::test]
	fn reads_both_shapes() {
		let login = read(
			403,
			r#"{"Error": {"Message": "Staff identity authentication failed.", "Code": "StaffMemberNotFound"}}"#,
		);
		login.kind.xpect_eq(ApiFailureKind::Unauthorized);
		login.message.xpect_contains("authentication failed");
		let level = read(
			403,
			r#"{"Error": {"Message": "No permission.", "Code": "InvalidUserAccessLevel"}}"#,
		);
		level.kind.xpect_eq(ApiFailureKind::Forbidden);
		let hook = read(
			403,
			r#"{"errors": [{"errorCode": "14030002", "errorType": "developerAccountNotActive", "errorMessage": "Your developer account must be activated."}]}"#,
		);
		hook.code.xpect_eq("developerAccountNotActive");
		hook.message.xpect_contains("must be activated");
	}
}
