//! [`GoogleContactsReader`], what a refusal of the People api means.
use super::api::*;
use crate::prelude::*;
use beet::prelude::*;

/// As [`GoogleReader`], but for what this api says in its own words.
///
/// | Answer | Kind |
/// |---|---|
/// | `EXPIRED_SYNC_TOKEN`, or a `410` to a sync | [`CursorExpired`](ApiFailureKind::CursorExpired) |
/// | `failedPrecondition` to an update | [`Conflict`](ApiFailureKind::Conflict) |
///
/// By [people.connections.list](https://developers.google.com/people/api/rest/v1/people.connections/list),
/// [Read and manage contacts](https://developers.google.com/people/v1/contacts)
/// and [people.updateContact](https://developers.google.com/people/api/rest/v1/people/updateContact).
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct GoogleContactsReader;

#[derive(Deserialize)]
struct StatusRefusal {
	error: NamedStatus,
}

#[derive(Deserialize)]
struct NamedStatus {
	status: SmolStr,
}

impl GoogleContactsReader {
	/// Whether the contact moved on, which the page spells as a reason and
	/// other Google apis as a status.
	fn is_stale(failure: &ApiFailure, body: &[u8]) -> bool {
		match failure.code.as_str() {
			"failedPrecondition" => true,
			"" => serde_json::from_slice::<StatusRefusal>(body)
				.is_ok_and(|body| body.error.status == "FAILED_PRECONDITION"),
			_ => false,
		}
	}
}

impl ReplyReader for GoogleContactsReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = GoogleReader.read(action, status, headers, body)?;
		let is_sync = action == GoogleContactsApi::SYNC;
		if failure.code == "EXPIRED_SYNC_TOKEN"
			|| (is_sync && status.as_u16() == 410)
		{
			failure.kind = ApiFailureKind::CursorExpired;
		} else if action == GoogleContactsApi::UPDATE
			&& failure.kind == ApiFailureKind::Invalid
			&& Self::is_stale(&failure, body)
		{
			failure.kind = ApiFailureKind::Conflict;
		}
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(action: &str, status: u16, error: &str) -> ApiFailureKind {
		GoogleContactsReader
			.read(
				action,
				StatusCode::new(status),
				&HeaderMap::new(),
				format!(r#"{{"error":{error}}}"#).as_bytes(),
			)
			.unwrap()
			.kind
	}

	/// The guide has it by its status and the reference by its reason.
	#[beet::test]
	fn reads_a_lapsed_token_either_way() {
		let sync = GoogleContactsApi::SYNC;
		read(sync, 410, "{}").xpect_eq(ApiFailureKind::CursorExpired);
		read(
			sync,
			400,
			r#"{"status":"FAILED_PRECONDITION","details":[{"reason":"EXPIRED_SYNC_TOKEN"}]}"#,
		)
		.xpect_eq(ApiFailureKind::CursorExpired);
		read("get contact", 410, "{}").xpect_eq(ApiFailureKind::NotFound);
	}

	/// A contact that moved on is told from a field that is wrong.
	#[beet::test]
	fn reads_a_stale_contact_either_way() {
		let update = GoogleContactsApi::UPDATE;
		for error in [
			r#"{"errors":[{"reason":"failedPrecondition"}]}"#,
			r#"{"status":"FAILED_PRECONDITION"}"#,
		] {
			read(update, 400, error).xpect_eq(ApiFailureKind::Conflict);
		}
		read(update, 400, r#"{"status":"INVALID_ARGUMENT"}"#)
			.xpect_eq(ApiFailureKind::Invalid);
	}
}
