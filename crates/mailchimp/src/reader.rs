//! [`MailchimpReader`], what a reply of Mailchimp's means.
use beet::prelude::*;

/// Reads a refusal as Mailchimp's
/// [errors](https://mailchimp.com/developer/marketing/api-concepts/errors/)
/// word one.
#[derive(Debug, Default, Clone, Copy)]
pub struct MailchimpReader;

/// A problem document, `errors` naming each field of a body refused.
#[derive(Deserialize)]
struct Problem {
	title: SmolStr,
	#[serde(default)]
	detail: String,
	#[serde(default)]
	errors: Vec<ProblemField>,
}

#[derive(Deserialize)]
struct ProblemField {
	#[serde(default)]
	field: SmolStr,
	#[serde(default)]
	message: String,
}

impl Problem {
	/// What each field was refused for, else the whole.
	fn message(&self) -> String {
		let fields = self
			.errors
			.iter()
			.map(|error| match error.field.is_empty() {
				true => error.message.clone(),
				false => format!("{}: {}", error.field, error.message),
			})
			.collect::<Vec<_>>();
		match fields.is_empty() {
			true => self.detail.clone(),
			false => fields.join(", "),
		}
	}
}

impl ReplyReader for MailchimpReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		match serde_json::from_slice::<Problem>(body) {
			Ok(problem) => {
				failure.message = problem.message();
				failure.field = problem
					.errors
					.into_iter()
					.map(|error| error.field)
					.find(|field| !field.is_empty());
				failure.code = problem.title;
			}
			// a throttle met before the API itself, by its
			// [limits](https://mailchimp.com/developer/marketing/api-concepts/rate-limits-and-timeouts/)
			Err(_) if status.as_u16() == 403 => {
				failure.kind = ApiFailureKind::Throttled;
				failure.retry_at = ApiFailure::retry_after(headers);
			}
			Err(_) => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		MailchimpReader
			.read(
				"add member",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_each_field_refused() {
		let failure = read(
			400,
			r#"{"type": "/marketing/api-concepts/errors",
			"title": "Invalid Resource", "status": 400,
			"detail": "The resource submitted could not be validated.",
			"instance": "3b4dcb40-0b6b-4820-bfaa-41267b3826ea",
			"errors": [{"field": "status", "message": "Data did not match."}]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("Invalid Resource");
		failure.message.xpect_eq("status: Data did not match.");
		failure.field.xpect_eq(Some("status".into()));
	}

	/// A refusal with no problem in it is the throttle before the API.
	#[beet::test]
	fn tells_a_throttle_from_a_refusal() {
		read(403, "").kind.xpect_eq(ApiFailureKind::Throttled);
		read(403, r#"{"title": "Forbidden", "detail": "no access"}"#)
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}
}
