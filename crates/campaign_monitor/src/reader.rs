//! [`CampaignMonitorReader`], what a reply of Campaign Monitor's means.
use beet::prelude::*;

/// Reads a refusal by its status and the `Code` beside it, by
/// [the guide](https://www.campaignmonitor.com/api/v3-3/getting-started/).
#[derive(Debug, Default, Clone, Copy)]
pub struct CampaignMonitorReader;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Refusal {
	code: i64,
	#[serde(default)]
	message: String,
}

impl CampaignMonitorReader {
	/// The codes of a key or token refused. Any other `401` is an id the
	/// account has not got, ie of a client, a list or a campaign.
	const SIGN_IN: [i64; 4] = [100, 120, 121, 122];

	/// When a `429` is over, by the seconds its own header says.
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		headers
			.first_raw("x-ratelimit-reset")?
			.trim()
			.parse::<u64>()
			.ok()
			.map(|secs| Timestamp::now() + Duration::from_secs(secs))
	}
}

impl ReplyReader for CampaignMonitorReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Ok(refusal) = serde_json::from_slice::<Refusal>(body) {
			if failure.kind == ApiFailureKind::Unauthorized
				&& !Self::SIGN_IN.contains(&refusal.code)
			{
				failure.kind = ApiFailureKind::NotFound;
			}
			failure.code = refusal.code.to_string().into();
			failure.message = refusal.message;
		}
		if failure.kind == ApiFailureKind::Throttled {
			failure.retry_at =
				failure.retry_at.or_else(|| Self::retry_at(headers));
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, headers: HeaderMap, body: &str) -> ApiFailure {
		CampaignMonitorReader
			.read(
				"read subscription",
				StatusCode::new(status),
				&headers,
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Each as the guide words it.
	#[beet::test]
	fn reads_its_codes() {
		let failure = read(
			400,
			default(),
			r#"{"Code": 203, "Message": "Subscriber Not In List"}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("203");
		failure.message.xpect_eq("Subscriber Not In List");
		read(
			401,
			default(),
			r#"{"Code": 100, "Message": "Invalid API Key"}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::Unauthorized);
		read(
			401,
			default(),
			r#"{"Code": 102, "Message": "Invalid ClientID"}"#,
		)
		.kind
		.xpect_eq(ApiFailureKind::NotFound);
	}

	/// Only a key or token refused is a sign in refused.
	#[beet::test]
	fn reads_an_unknown_id_as_missing() {
		let kind = |code: i64| {
			read(401, default(), &format!(r#"{{"Code": {code}}}"#)).kind
		};
		for code in [100, 120, 121, 122] {
			kind(code).xpect_eq(ApiFailureKind::Unauthorized);
		}
		kind(101).xpect_eq(ApiFailureKind::NotFound);
	}

	#[beet::test]
	fn waits_as_long_as_it_is_told() {
		let mut headers = HeaderMap::default();
		headers.set_raw("X-RateLimit-Reset", "348");
		let failure = read(
			429,
			headers,
			r#"{"Code": 429, "Message": "Rate limit exceeded"}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		let wait = failure.retry_at.unwrap().secs() - Timestamp::now().secs();
		(340..=348).contains(&wait).xpect_true();
	}
}
