//! [`RaiselyReader`], what a reply of Raisely's means.
use beet::prelude::*;

/// Reads a refusal by its
/// [code](https://developers.raisely.com/docs/error-handling).
#[derive(Debug, Default, Clone, Copy)]
pub struct RaiselyReader;

#[derive(Deserialize)]
struct WireError {
	/// Written for whoever asked.
	#[serde(default)]
	detail: String,
	/// Of several words, ie `invalid value`.
	#[serde(default)]
	code: SmolStr,
	/// Each fault, which also quotes the value it is of.
	#[serde(default)]
	errors: Vec<WireFault>,
}

#[derive(Deserialize)]
struct WireFault {
	#[serde(default)]
	field: Option<SmolStr>,
}

impl ReplyReader for RaiselyReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let Ok(error) = serde_json::from_slice::<WireError>(body) else {
			return Some(failure);
		};
		failure.message = error.detail;
		failure.field = error.errors.into_iter().find_map(|fault| fault.field);
		// a paid plan's, which asking again does not get
		if error.code == "payment required" {
			failure.kind = ApiFailureKind::Forbidden;
		}
		failure.code = error.code;
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		RaiselyReader
			.read(
				"get donation",
				StatusCode::new(status),
				&HeaderMap::new(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// The published example, with a value of the kind it says may be there.
	#[beet::test]
	fn says_which_field() {
		let failure = read(
			400,
			r#"{
				"detail": "2 fields are invalid (profileUuid,userUuid)",
				"code": "invalid value",
				"type": "/errors/types/invalid-value",
				"status": 400,
				"errors": [{
					"code": "invalid value",
					"message": "profileUuid is a required field",
					"status": 400,
					"subcode": "required",
					"field": "profileUuid",
					"value": "Dear Wren"
				}]
			}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("invalid value");
		failure.field.xpect_eq(Some("profileUuid".into()));
		failure
			.message
			.xpect_eq("2 fields are invalid (profileUuid,userUuid)");
	}

	#[beet::test]
	fn reads_each_kind() {
		for (status, code, kind) in [
			(401, "invalid token", ApiFailureKind::Unauthorized),
			(402, "payment required", ApiFailureKind::Forbidden),
			(403, "forbidden", ApiFailureKind::Forbidden),
			(404, "not found", ApiFailureKind::NotFound),
			(410, "gone", ApiFailureKind::NotFound),
			(429, "rate limit exceeded", ApiFailureKind::Throttled),
			(503, "internal error", ApiFailureKind::Unavailable),
		] {
			read(status, &format!(r#"{{"code":"{code}","detail":"No"}}"#))
				.kind
				.xpect_eq(kind);
		}
		// what stands before it answers in HTML
		read(502, "<html>")
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}
}
