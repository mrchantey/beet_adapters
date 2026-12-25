//! [`GoogleTranslateReader`], what a refusal of Cloud Translation means.
use super::client::*;
use crate::prelude::*;
use beet::prelude::*;

/// As [`GoogleReader`], but for what this api says in its message alone.
///
/// | Answer | Kind |
/// |---|---|
/// | `403`, `User Rate Limit Exceeded` | [`Throttled`](ApiFailureKind::Throttled) |
/// | `403`, `Daily Limit Exceeded` | [`QuotaSpent`](ApiFailureKind::QuotaSpent) |
/// | `500` to a text | [`Unknown`](ApiFailureKind::Unknown), one whose language Google cannot tell failing so however often it is asked |
///
/// By [Quotas and limits](https://docs.cloud.google.com/translate/quotas) and
/// [Troubleshooting](https://docs.cloud.google.com/translate/troubleshooting).
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct GoogleTranslateReader;

impl ReplyReader for GoogleTranslateReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = GoogleReader.read(action, status, headers, body)?;
		let says =
			|text: &str| failure.message.to_ascii_lowercase().contains(text);
		if status == StatusCode::FORBIDDEN && says("user rate limit exceeded") {
			failure.kind = ApiFailureKind::Throttled;
		} else if status == StatusCode::FORBIDDEN
			&& says("daily limit exceeded")
		{
			failure.kind = ApiFailureKind::QuotaSpent;
		} else if status == StatusCode::INTERNAL_SERVER_ERROR
			&& action == GoogleTranslateClient::TRANSLATE
		{
			failure.kind = ApiFailureKind::Unknown;
			failure.message = format!(
				"{}: Google fails so at a text too short to tell the language \
				 of, so say which it is in where you did not",
				failure.message
			);
		}
		Some(failure)
	}
}
