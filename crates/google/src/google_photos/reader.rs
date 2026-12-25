//! [`GooglePhotosReader`], what a refusal of either Photos api means.
use super::client::*;
use crate::prelude::*;
use beet::prelude::*;

/// As [`GoogleReader`], but for how long a throttle lasts, and for what is not
/// yet there.
///
/// | Answer | Kind |
/// |---|---|
/// | a throttle naming no time | [`Throttled`](ApiFailureKind::Throttled), for thirty seconds |
/// | `FAILED_PRECONDITION` to what was picked | [`Invalid`](ApiFailureKind::Invalid), nothing being picked yet |
/// | `FAILED_PRECONDITION` to a new session | [`Forbidden`](ApiFailureKind::Forbidden), the account having no Google Photos |
///
/// By [Best practices](https://developers.google.com/photos/overview/best-practices),
/// [mediaItems.list](https://developers.google.com/photos/picker/reference/rest/v1/mediaItems/list)
/// and [sessions.create](https://developers.google.com/photos/picker/reference/rest/v1/sessions/create).
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct GooglePhotosReader;

#[derive(Deserialize)]
struct StatusRefusal {
	error: NamedStatus,
}

#[derive(Deserialize)]
struct NamedStatus {
	status: SmolStr,
}

impl GooglePhotosReader {
	/// The least a throttled client waits.
	const THROTTLE: Duration = Duration::from_secs(30);
}

impl ReplyReader for GooglePhotosReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = GoogleReader.read(action, status, headers, body)?;
		if failure.kind == ApiFailureKind::Throttled {
			failure.retry_at = failure
				.retry_at
				.or_else(|| Some(Timestamp::now() + Self::THROTTLE));
		}
		let is_early = serde_json::from_slice::<StatusRefusal>(body)
			.is_ok_and(|body| body.error.status == "FAILED_PRECONDITION");
		match action {
			GooglePhotosClient::LIST_PICKED if is_early => {
				failure.kind = ApiFailureKind::Invalid;
				failure.message = "they have not finished picking: ask \
				                   `google_photos/session` until it \
				                   `is_picked`"
					.into();
			}
			GooglePhotosClient::PICK if is_early => {
				failure.kind = ApiFailureKind::Forbidden;
				failure.message = "the account has no Google Photos: open \
				                   photos.google.com with it once"
					.into();
			}
			_ => {}
		}
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(action: &str, code: u16, status: &str) -> ApiFailure {
		GooglePhotosReader
			.read(
				action,
				StatusCode::new(code),
				&HeaderMap::new(),
				format!(r#"{{"error":{{"status":"{status}"}}}}"#).as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn waits_out_a_throttle() {
		let asked = Timestamp::now();
		let throttled = read("list uploads", 429, "RESOURCE_EXHAUSTED");
		throttled.kind.xpect_eq(ApiFailureKind::Throttled);
		let waits = throttled.retry_at.unwrap().millis() - asked.millis();
		(30_000..40_000).contains(&waits).xpect_true();
		read("list uploads", 503, "UNAVAILABLE")
			.retry_at
			.xpect_none();
	}

	#[beet::test]
	fn reads_what_is_too_early() {
		let early = "FAILED_PRECONDITION";
		let picked = read(GooglePhotosClient::LIST_PICKED, 400, early);
		picked.kind.xpect_eq(ApiFailureKind::Invalid);
		picked.message.xpect_contains("not finished picking");
		let pick = read(GooglePhotosClient::PICK, 400, early);
		pick.kind.xpect_eq(ApiFailureKind::Forbidden);
		pick.message.xpect_contains("no Google Photos");
		read(GooglePhotosClient::LIST_PICKED, 400, "INVALID_ARGUMENT")
			.message
			.xnot()
			.xpect_contains("picking");
	}
}
