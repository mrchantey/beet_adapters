//! [`WixReader`], what a reply of Wix's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [status and code](https://dev.wix.com/docs/api-reference/articles/work-with-wix-apis/troubleshooting/about-errors).
#[derive(Debug, Default, Clone, Copy)]
pub struct WixReader;

#[derive(Deserialize)]
struct WireError {
	message: Option<String>,
	details: Option<WireDetails>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDetails {
	application_error: Option<WireApplicationError>,
	validation_error: Option<WireValidationError>,
}

#[derive(Deserialize)]
struct WireApplicationError {
	code: Option<SmolStr>,
	description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireValidationError {
	#[serde(default)]
	field_violations: Vec<WireViolation>,
}

#[derive(Deserialize)]
struct WireViolation {
	field: Option<SmolStr>,
	description: Option<String>,
}

impl WixReader {
	/// The code of a contact whose email or phone
	/// [another has](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/create-contact).
	pub(crate) const DUPLICATE: &'static str = "DUPLICATE_CONTACT_EXISTS";
}

impl ReplyReader for WixReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		// 1. in its words, an error of Wix's own having none
		if let Ok(error) = serde_json::from_slice::<WireError>(body) {
			let details = error.details;
			let (application, validation) = match details {
				Some(details) => {
					(details.application_error, details.validation_error)
				}
				None => (None, None),
			};
			let violation = validation
				.and_then(|error| error.field_violations.into_iter().next());
			let description = application
				.as_ref()
				.and_then(|error| error.description.clone());
			if let Some(message) = [error.message, description]
				.into_iter()
				.flatten()
				.find(|message| !message.is_empty())
			{
				failure.message = message;
			}
			if let Some(code) = application.and_then(|error| error.code) {
				failure.code = code;
			}
			if let Some(violation) = violation {
				failure.field = violation.field;
				if let Some(description) = violation
					.description
					.filter(|text| !failure.message.contains(text.as_str()))
				{
					failure.message =
						format!("{}: {description}", failure.message);
				}
			}
		}
		// 2. what its status alone does not say
		match status.as_u16() {
			// a key without the permission, there being no other
			403 => failure.kind = ApiFailureKind::MissingScope,
			// the site is not ready for it, ie it has no blog
			428 => failure.kind = ApiFailureKind::Invalid,
			_ => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::Value as Json;
	use serde_json::json;

	fn read(status: u16, body: Json) -> ApiFailure {
		WixReader
			.read(
				"list orders",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.to_string().as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn tells_refusals_apart() {
		let code = |code: &str| {
			json!({
				"message": "Refused.",
				"details": { "applicationError": {
					"code": code, "description": "Refused.", "data": {},
				} },
			})
		};
		for (status, body, kind) in [
			(404, code("ORDER_NOT_FOUND"), ApiFailureKind::NotFound),
			(409, code(WixReader::DUPLICATE), ApiFailureKind::Conflict),
			(428, code("BLOG_NOT_INSTALLED"), ApiFailureKind::Invalid),
			(403, code("PERMISSION_DENIED"), ApiFailureKind::MissingScope),
		] {
			let failure = read(status, body.clone());
			failure.kind.xpect_eq(kind);
			failure.message.xpect_eq("Refused.");
			failure.code.as_str().xpect_eq(
				body["details"]["applicationError"]["code"]
					.as_str()
					.unwrap(),
			);
		}
		// one of Wix's own, which says nothing
		read(500, json!({ "message": "", "details": {} }))
			.message
			.is_empty()
			.xpect_false();
	}

	#[beet::test]
	fn names_the_field() {
		let failure = read(
			400,
			json!({
				"message": "INVALID_ARGUMENT",
				"details": { "validationError": { "fieldViolations": [{
					"field": "draftPost.title",
					"description": "must not be over 200 characters",
				}] } },
			}),
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("draftPost.title".into()));
		failure.message.xpect_contains("over 200 characters");
	}
}
