//! [`GoogleReader`], what a refusal of Google's means.
use beet::prelude::*;

/// Reads a refusal of any Google api by the reason in its body, else by its
/// status, a throttle being a `403` as often as a `429`.
///
/// | Reason | Kind |
/// |---|---|
/// | `rateLimitExceeded`, `userRateLimitExceeded`, `sharingRateLimitExceeded`, `RATE_LIMIT_EXCEEDED` | [`Throttled`](ApiFailureKind::Throttled) |
/// | `dailyLimitExceeded`, `quotaExceeded`, a [full drive or folder](Self::FULL) | [`QuotaSpent`](ApiFailureKind::QuotaSpent) |
/// | `fullSyncRequired`, `updatedMinTooLongAgo` | [`CursorExpired`](ApiFailureKind::CursorExpired) |
/// | `ACCESS_TOKEN_SCOPE_INSUFFICIENT` | [`MissingScope`](ApiFailureKind::MissingScope) |
///
/// The camel case ones are of the body's `errors`
/// (Handle errors, of
/// [Calendar](https://developers.google.com/workspace/calendar/api/guides/errors)
/// and of
/// [Drive](https://developers.google.com/workspace/drive/api/guides/handle-errors)),
/// the others of an `ErrorInfo` among its `details`
/// ([error_reason.proto](https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto)).
#[derive(Debug, Default, Clone, Copy)]
pub struct GoogleReader;

impl GoogleReader {
	/// Where Drive has no room for another file, whoever asks
	/// ([Handle errors](https://developers.google.com/workspace/drive/api/guides/handle-errors)).
	const FULL: [&str; 4] = [
		"storageQuotaExceeded",
		"numChildrenInNonRootLimitExceeded",
		"teamDriveFileLimitExceeded",
		"activeItemCreationLimitExceeded",
	];

	/// How to send a write that lands on the same result however often it is
	/// sent, ie another title for one event.
	///
	/// [`Resend::Safe`] would have one that was made, and whose answer does not
	/// read, said to have failed.
	pub fn repeatable() -> Resend {
		Resend::Keyed {
			until: Timestamp::now() + Duration::from_secs(60 * 60),
		}
	}
}

/// What a refusal's body holds.
#[derive(Deserialize)]
struct GoogleRefusal {
	error: GoogleError,
}

#[derive(Deserialize)]
struct GoogleError {
	#[serde(default)]
	message: String,
	#[serde(default)]
	errors: Vec<GoogleErrorItem>,
	#[serde(default)]
	details: Vec<GoogleErrorItem>,
}

/// One of the `errors`, or one of the `details`, of which only an `ErrorInfo`
/// has a reason.
#[derive(Deserialize)]
struct GoogleErrorItem {
	reason: Option<SmolStr>,
	location: Option<SmolStr>,
}

impl ReplyReader for GoogleReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let Ok(GoogleRefusal { error }) = serde_json::from_slice(body) else {
			return Some(failure);
		};
		// the details' reason is the more exact
		let reason = error
			.details
			.iter()
			.chain(&error.errors)
			.find_map(|item| item.reason.clone());
		failure.kind = match reason.as_deref() {
			Some(
				"rateLimitExceeded"
				| "userRateLimitExceeded"
				| "sharingRateLimitExceeded"
				| "RATE_LIMIT_EXCEEDED",
			) => ApiFailureKind::Throttled,
			Some("dailyLimitExceeded" | "quotaExceeded") => {
				ApiFailureKind::QuotaSpent
			}
			Some(reason) if Self::FULL.contains(&reason) => {
				ApiFailureKind::QuotaSpent
			}
			Some("fullSyncRequired" | "updatedMinTooLongAgo") => {
				ApiFailureKind::CursorExpired
			}
			Some("ACCESS_TOKEN_SCOPE_INSUFFICIENT") => {
				ApiFailureKind::MissingScope
			}
			_ => failure.kind,
		};
		if failure.kind == ApiFailureKind::Throttled {
			failure.retry_at = ApiFailure::retry_after(headers);
		}
		failure.code = reason.unwrap_or_default();
		failure.field = error.errors.into_iter().find_map(|item| item.location);
		if !error.message.is_empty() {
			failure.message = error.message;
		}
		Some(failure)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		GoogleReader
			.read(
				"list",
				StatusCode::new(status),
				&HeaderMap::new(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// A `403` is four things, which its reason tells apart.
	#[beet::test]
	fn reads_a_403_by_its_reason() {
		for (reason, kind) in [
			("userRateLimitExceeded", ApiFailureKind::Throttled),
			("rateLimitExceeded", ApiFailureKind::Throttled),
			("sharingRateLimitExceeded", ApiFailureKind::Throttled),
			("dailyLimitExceeded", ApiFailureKind::QuotaSpent),
			("quotaExceeded", ApiFailureKind::QuotaSpent),
			("storageQuotaExceeded", ApiFailureKind::QuotaSpent),
			("teamDriveFileLimitExceeded", ApiFailureKind::QuotaSpent),
			("domainPolicy", ApiFailureKind::Forbidden),
		] {
			let failure = read(
				403,
				&format!(
					r#"{{"error":{{"code":403,"message":"No.","errors":[{{"reason":"{reason}"}}]}}}}"#
				),
			);
			failure.kind.xpect_eq(kind);
			failure.code.as_str().xpect_eq(reason);
			failure.message.as_str().xpect_eq("No.");
		}
		let details = r#"[{"@type":"type.googleapis.com/google.rpc.Help"},
			{"reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}]"#;
		read(403, &format!(r#"{{"error":{{"details":{details}}}}}"#))
			.kind
			.xpect_eq(ApiFailureKind::MissingScope);
	}

	/// A `410` is a cursor that lapsed, or an item already deleted.
	#[beet::test]
	fn reads_a_410_by_its_reason() {
		for (reason, kind) in [
			("fullSyncRequired", ApiFailureKind::CursorExpired),
			("deleted", ApiFailureKind::NotFound),
		] {
			read(
				410,
				&format!(
					r#"{{"error":{{"errors":[{{"reason":"{reason}"}}]}}}}"#
				),
			)
			.kind
			.xpect_eq(kind);
		}
	}

	#[beet::test]
	fn falls_back_to_the_status() {
		read(404, "<html>").kind.xpect_eq(ApiFailureKind::NotFound);
		read(429, "").kind.xpect_eq(ApiFailureKind::Throttled);
		GoogleReader
			.read("list", StatusCode::OK, &HeaderMap::new(), b"{}")
			.xpect_none();
	}
}
