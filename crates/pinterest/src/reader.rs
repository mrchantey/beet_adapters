//! [`PinterestReader`], what a reply of Pinterest's means.
use beet::prelude::*;

/// Reads a refusal by its status, its `code` and its `message`
/// ([reference](https://developers.pinterest.com/docs/api/v5/)).
///
/// A `429` says how long to wait in
/// [`x-ratelimit-reset`](https://developers.pinterest.com/docs/reference/rate-limits/),
/// and is a quota spent where that is over an hour: trial access is counted by
/// the day and everything else by the second or the minute.
#[derive(Debug, Default, Clone, Copy)]
pub struct PinterestReader;

#[derive(Deserialize)]
struct Refusal {
	/// ie `2` for a token that is no longer good.
	code: Option<i64>,
	#[serde(default)]
	message: String,
}

impl PinterestReader {
	/// The longest a limit of standard access has anybody wait.
	const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
	/// What is said where an app
	/// [registered since 14 September 2026](https://developers.pinterest.com/docs/key-concepts/access-tiers/)
	/// asks for what a user without a business account made.
	const NOT_BUSINESS: &'static str = "PINNER_DATA_ACCESS_DENIED";

	/// How long until a `429` is over.
	fn reset(headers: &HeaderMap) -> Option<Duration> {
		headers
			.first_raw("x-ratelimit-reset")?
			.trim()
			.parse::<u64>()
			.ok()
			.map(Duration::from_secs)
	}
}

impl ReplyReader for PinterestReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body) {
			failure.code = refusal
				.code
				.map(|code| code.to_string().into())
				.unwrap_or_default();
			if !refusal.message.is_empty() {
				failure.message = refusal.message;
			}
		}
		if failure.kind == ApiFailureKind::Throttled
			&& let Some(wait) = Self::reset(headers)
		{
			failure.retry_at = Some(Timestamp::now() + wait);
			if wait > Self::LONGEST_WAIT {
				failure.kind = ApiFailureKind::QuotaSpent;
			}
		}
		// whether it is in the message or beside it is said nowhere
		if failure.kind == ApiFailureKind::Forbidden
			&& String::from_utf8_lossy(body).contains(Self::NOT_BUSINESS)
		{
			failure.message = format!(
				"{} ({}: Pinterest shows this app no board or pin of a user \
				 without a business account)",
				failure.message,
				Self::NOT_BUSINESS
			);
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, reset: Option<&str>, body: &str) -> ApiFailure {
		let mut headers = HeaderMap::default();
		if let Some(reset) = reset {
			headers.set_raw("x-ratelimit-reset", reset);
		}
		PinterestReader
			.read(
				"list pins",
				StatusCode::new(status),
				&headers,
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_refusal() {
		let failure = read(
			404,
			None,
			r#"{"code": 2, "message": "AdAccount not found."}"#,
		);
		(
			failure.kind,
			failure.code.as_str(),
			failure.message.as_str(),
		)
			.xpect_eq((
				ApiFailureKind::NotFound,
				"2",
				"AdAccount not found.",
			));
		// the storage a video goes to answers no json
		read(403, None, "<Error><Code>AccessDenied</Code></Error>")
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}

	/// A limit of a second or a minute is waited for, one of a day is not.
	#[beet::test]
	fn tells_a_quota_from_a_limit() {
		for (reset, kind) in [
			(Some("1"), ApiFailureKind::Throttled),
			(Some("60"), ApiFailureKind::Throttled),
			(Some("40000"), ApiFailureKind::QuotaSpent),
			(None, ApiFailureKind::Throttled),
		] {
			let failure = read(429, reset, r#"{"code": 2, "message": "No"}"#);
			failure.kind.xpect_eq(kind);
			failure.retry_at.is_some().xpect_eq(reset.is_some());
		}
	}

	#[beet::test]
	fn says_a_business_account_is_wanted() {
		let body = r#"{"code": 2, "message": "PINNER_DATA_ACCESS_DENIED"}"#;
		read(403, None, body)
			.message
			.xpect_contains("business account");
	}
}
