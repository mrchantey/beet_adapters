//! [`GoogleGroupsReader`], what a refusal within an answer means.
use crate::prelude::*;
use beet::prelude::*;

/// [`GoogleReader`], and the refusal an
/// [Operation](https://docs.cloud.google.com/identity/docs/reference/rest/Shared.Types/Operation)
/// may hold though its status is a success.
///
/// Its code is one of
/// [google.rpc.Code](https://github.com/googleapis/googleapis/blob/master/google/rpc/code.proto).
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct GoogleGroupsReader;

#[derive(Deserialize)]
struct RefusedOperation {
	error: OperationError,
}

#[derive(Deserialize)]
struct OperationError {
	#[serde(default)]
	code: u32,
	#[serde(default)]
	message: String,
}

impl GoogleGroupsReader {
	/// By the status that file maps each code to.
	fn kind(code: u32) -> ApiFailureKind {
		match code {
			// invalid argument, failed precondition, out of range
			3 | 9 | 11 => ApiFailureKind::Invalid,
			5 => ApiFailureKind::NotFound,
			// already exists, aborted
			6 | 10 => ApiFailureKind::Conflict,
			7 => ApiFailureKind::Forbidden,
			8 => ApiFailureKind::Throttled,
			14 => ApiFailureKind::Unavailable,
			16 => ApiFailureKind::Unauthorized,
			_ => ApiFailureKind::Unknown,
		}
	}
}

impl ReplyReader for GoogleGroupsReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		if let Some(failure) = GoogleReader.read(action, status, headers, body)
		{
			return Some(failure);
		}
		let RefusedOperation { error } = serde_json::from_slice(body).ok()?;
		let mut failure =
			ApiFailure::new(Self::kind(error.code), error.message);
		failure.code = format!("{}", error.code).into();
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_refusal_within_a_success() {
		let read = |body: &str| {
			GoogleGroupsReader.read(
				"add member",
				StatusCode::OK,
				&HeaderMap::new(),
				body.as_bytes(),
			)
		};
		read(r#"{"done":true,"response":{}}"#).xpect_none();
		read(r#"{"done":false}"#).xpect_none();
		for (code, kind) in [
			(3, ApiFailureKind::Invalid),
			(5, ApiFailureKind::NotFound),
			(6, ApiFailureKind::Conflict),
			(7, ApiFailureKind::Forbidden),
			(13, ApiFailureKind::Unknown),
		] {
			let failure = read(&format!(
				r#"{{"done":true,"error":{{"code":{code},"message":"No."}}}}"#
			))
			.unwrap();
			failure.kind.xpect_eq(kind);
			failure.message.as_str().xpect_eq("No.");
		}
	}
}
