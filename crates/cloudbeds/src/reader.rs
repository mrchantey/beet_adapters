//! [`CloudbedsReader`], what a reply of Cloudbeds' means.
use beet::prelude::*;

/// Reads a refusal as Cloudbeds words one: by its status, and by the
/// `success` of a `200`, which
/// [it refuses with too](https://developers.cloudbeds.com/docs/common-api-errors-in-progress).
#[derive(Debug, Default, Clone, Copy)]
pub struct CloudbedsReader;

/// What a refusal of either kind says of itself.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	success: Option<bool>,
	error: Option<SmolStr>,
	error_description: Option<String>,
	message: Option<String>,
}

impl CloudbedsReader {
	/// What a refusal within a `200` means, which its message alone tells.
	/// The first three are documented, and one of a missing record is not.
	fn kind(message: &str) -> ApiFailureKind {
		let message = message.to_lowercase();
		let has = |words: &str| message.contains(words);
		if has("not active anymore") {
			ApiFailureKind::Unauthorized
		} else if has("invalid status") || has("match the access_token") {
			ApiFailureKind::Forbidden
		} else if has("not found") || has("not exist") {
			ApiFailureKind::NotFound
		} else {
			ApiFailureKind::Invalid
		}
	}
}

impl ReplyReader for CloudbedsReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let failure = StatusReader.read(action, status, headers, body);
		if failure.is_none() && refusal.success != Some(false) {
			return None;
		}
		let message = refusal
			.message
			.or(refusal.error_description)
			.unwrap_or_default();
		let kind = match &failure {
			// a missing record may be a bad request, by its message alone
			Some(failure) if failure.kind != ApiFailureKind::Invalid => {
				failure.kind
			}
			_ => Self::kind(&message),
		};
		ApiFailure {
			kind,
			code: refusal.error.unwrap_or_default(),
			message,
			status: status.as_u16(),
			..failure.unwrap_or_default()
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		CloudbedsReader.read(
			"get reservation",
			StatusCode::new(status),
			&HeaderMap::default(),
			body.as_bytes(),
		)
	}

	/// Each as the documentation has it.
	#[beet::test]
	fn reads_a_refusal_within_a_200() {
		read(200, r#"{"success": true, "data": []}"#).xpect_none();
		for (message, kind) in [
			(
				"User who approved this connection is not active anymore",
				ApiFailureKind::Unauthorized,
			),
			(
				"Your request could not be fully completed. The property(ies) \
				 you are accessing have an invalid status. See details: \
				 canceled: XXX",
				ApiFailureKind::Forbidden,
			),
			(
				"None of the included property id's match the access_token \
				 user's property id",
				ApiFailureKind::Forbidden,
			),
			("Something else", ApiFailureKind::Invalid),
		] {
			let body = serde_json::json!({
				"success": false,
				"message": message,
			});
			let failure = read(200, &body.to_string()).unwrap();
			failure.kind.xpect_eq(kind);
			failure.message.xpect_eq(message);
		}
	}

	#[beet::test]
	fn reads_a_refusal_by_status() {
		let failure = read(
			401,
			r#"{"error": "access_denied", "message": "The request was denied."}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Unauthorized);
		failure.code.xpect_eq("access_denied");
		read(429, "")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Throttled);
	}
}
