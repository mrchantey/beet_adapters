//! [`SpotifyReader`], what a reply of Spotify's means.
use beet::prelude::*;

/// Reads a refusal by its status, a quota that is spent by the
/// [`reason`](https://developer.spotify.com/personal/documentation/web-api/concepts/rate-limits-personal)
/// that tells it from a rate limit.
///
/// A `403` is a scope lacking, a user the app does not list, a Premium that
/// lapsed or an action not allowed, which nothing but its message tells apart,
/// and that is
/// [not to be decided by](https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls).
#[derive(Debug, Default, Clone, Copy)]
pub struct SpotifyReader;

#[derive(Deserialize)]
struct Refusal {
	error: RefusalError,
}

#[derive(Deserialize)]
struct RefusalError {
	#[serde(default)]
	message: String,
	reason: Option<SmolStr>,
}

impl ReplyReader for SpotifyReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		match serde_json::from_slice(body) {
			Ok(Refusal { error }) => {
				failure.message = error.message;
				failure.code = error.reason.unwrap_or_default();
			}
			// a user the app does not list is
			// [told in plain words](https://developer.spotify.com/personal/documentation/web-api/concepts/user-management)
			Err(_) if failure.kind == ApiFailureKind::Forbidden => {
				let said = core::str::from_utf8(body).unwrap_or_default();
				if !said.trim().is_empty() {
					failure.message = said.trim().into();
				}
			}
			Err(_) => {}
		}
		if failure.kind == ApiFailureKind::Throttled
			&& failure.code == "QUOTA_EXCEEDED"
		{
			failure.kind = ApiFailureKind::QuotaSpent;
		}
		if failure.kind == ApiFailureKind::Forbidden {
			failure.message = format!(
				"{} (Spotify says this of a scope not granted, of a user the \
				 app does not list, of an owner without Premium and of what \
				 may not be done)",
				failure.message
			);
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each status of [API calls](https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls),
	/// and the two kinds of a `429`.
	#[beet::test]
	fn reads_each_refusal() {
		let read = |status: u16, reason: &str| {
			let mut headers = HeaderMap::default();
			headers.set_raw("retry-after", "30");
			let body = format!(
				r#"{{"error": {{"status": {status}, "message": "Said"{reason}}}}}"#
			);
			SpotifyReader
				.read(
					"search",
					StatusCode::new(status),
					&headers,
					body.as_bytes(),
				)
				.unwrap()
		};
		for (status, kind) in [
			(400, ApiFailureKind::Invalid),
			(401, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::Forbidden),
			(404, ApiFailureKind::NotFound),
			(429, ApiFailureKind::Throttled),
			(500, ApiFailureKind::Unavailable),
			(502, ApiFailureKind::Unavailable),
			(503, ApiFailureKind::Unavailable),
		] {
			let failure = read(status, "");
			failure.kind.xpect_eq(kind);
			failure.message.as_str().xpect_contains("Said");
		}
		let spent = read(429, r#", "reason": "QUOTA_EXCEEDED""#);
		spent.kind.xpect_eq(ApiFailureKind::QuotaSpent);
		spent.retry_at.xpect_some();
	}
}
