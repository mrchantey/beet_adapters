//! [`TwitchReader`], what a reply of Twitch's means.
use beet::prelude::*;

/// Reads a refusal by its status, a throttle's end by the
/// [`Ratelimit-Reset`](https://dev.twitch.tv/docs/api/guide) beside it.
///
/// The [words](https://dev.twitch.tv/docs/api/guide) of a refusal are not to be
/// decided by, so a scope not granted is told as the `401` it is.
#[derive(Debug, Default, Clone, Copy)]
pub struct TwitchReader;

#[derive(Deserialize)]
struct Refusal {
	#[serde(default)]
	message: String,
}

impl TwitchReader {
	/// When a bucket is full again, in seconds since 1970.
	const RESET: &'static str = "ratelimit-reset";
}

impl ReplyReader for TwitchReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body)
			&& !refusal.message.is_empty()
		{
			failure.message = refusal.message;
		}
		match failure.kind {
			ApiFailureKind::Throttled => {
				failure.retry_at = headers
					.first_raw(Self::RESET)
					.and_then(|reset| reset.trim().parse::<i64>().ok())
					.map(Timestamp::from_secs)
					.or(failure.retry_at);
			}
			ApiFailureKind::Unauthorized => {
				failure.message = format!(
					"{} (Twitch says this of a scope not granted too)",
					failure.message
				);
			}
			_ => {}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each status the [reference](https://dev.twitch.tv/docs/api/reference)
	/// lists for a call the adapter makes.
	#[beet::test]
	fn reads_each_refusal() {
		let mut headers = HeaderMap::default();
		headers.set_raw("ratelimit-reset", "1790000000");
		for (status, kind) in [
			(400, ApiFailureKind::Invalid),
			(401, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::Forbidden),
			(404, ApiFailureKind::NotFound),
			(409, ApiFailureKind::Conflict),
			(422, ApiFailureKind::Invalid),
			(429, ApiFailureKind::Throttled),
			(500, ApiFailureKind::Unavailable),
			(503, ApiFailureKind::Unavailable),
		] {
			let body = format!(
				r#"{{"error":"Refused","status":{status},"message":"Said"}}"#
			);
			let failure = TwitchReader
				.read("say", StatusCode::new(status), &headers, body.as_bytes())
				.unwrap();
			failure.kind.xpect_eq(kind);
			failure.message.as_str().xpect_contains("Said");
			failure.retry_at.xpect_eq(
				(status == 429).then(|| Timestamp::from_secs(1_790_000_000)),
			);
		}
		TwitchReader
			.read("say", StatusCode::ACCEPTED, &headers, b"{}")
			.is_none()
			.xpect_true();
	}
}
