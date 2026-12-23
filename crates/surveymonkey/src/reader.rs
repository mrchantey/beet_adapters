//! [`SurveyMonkeyReader`], what a reply of SurveyMonkey's means.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;

/// Reads a refusal by its
/// [error code](https://api.surveymonkey.com/v3/docs#error-codes), and how long
/// to wait by the limit that was met.
#[derive(Debug, Default, Clone, Copy)]
pub struct SurveyMonkeyReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	error: RefusedError,
	/// What a call by an app since unlinked from the account is told, in a
	/// shape of its own.
	errmsg: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedError {
	#[serde(deserialize_with = "text")]
	id: SmolStr,
	message: String,
}

impl SurveyMonkeyReader {
	/// What is left of the `limit`, `Day` or `Minute`, and when it starts
	/// again.
	fn limit(headers: &HeaderMap, limit: &str) -> Option<(u64, Timestamp)> {
		let read = |field: &str| {
			headers
				.first_raw(&format!("x-ratelimit-app-global-{limit}-{field}"))
				.and_then(|value| value.trim().parse::<u64>().ok())
		};
		let reset = Duration::from_secs(read("reset")?);
		(read("remaining")?, Timestamp::now() + reset).xsome()
	}
}

impl ReplyReader for SurveyMonkeyReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		// 1. an app since unlinked, which no status is documented for
		let refusal =
			|| serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let failure = StatusReader.read(action, status, headers, body);
		let is_small = body.len() < 1_000;
		if failure.is_none() && !is_small {
			return None;
		}
		let refusal = refusal();
		if !refusal.errmsg.is_empty() {
			return ApiFailure {
				status: status.as_u16(),
				..ApiFailure::new(ApiFailureKind::Unauthorized, refusal.errmsg)
			}
			.xsome();
		}
		// 2. what the code says beyond the status
		let failure = failure?;
		let RefusedError { id: code, message } = refusal.error;
		let kind = match code.as_str() {
			"1014" => ApiFailureKind::MissingScope,
			// what the plan leaves out, a user since removed, and an action
			// that no other token would be allowed
			"1005" | "1052" | "1053" | "1063" => ApiFailureKind::Forbidden,
			"1018" => {
				return ApiFailure {
					code,
					..ApiFailure {
						kind: ApiFailureKind::Invalid,
						message: format!(
							"{message}: the account is kept in another region, \
							 so name it as the account's `host`, one of {}",
							SurveyMonkeyAccount::HOSTS.join(", ")
						),
						..failure
					}
				}
				.xsome();
			}
			_ => failure.kind,
		};
		// 3. the day's calls spent, or the minute's
		let (kind, retry_at) = match kind {
			ApiFailureKind::Throttled => match Self::limit(headers, "day") {
				Some((0, reset)) => (ApiFailureKind::QuotaSpent, Some(reset)),
				_ => (
					kind,
					Self::limit(headers, "minute")
						.map(|(_, reset)| reset)
						.or(failure.retry_at),
				),
			},
			kind => (kind, failure.retry_at),
		};
		ApiFailure {
			kind,
			code,
			retry_at,
			message: match message.is_empty() {
				true => failure.message,
				false => message,
			},
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(
		status: u16,
		headers: &[(&str, &str)],
		body: &str,
	) -> Option<ApiFailure> {
		let mut map = HeaderMap::default();
		for (name, value) in headers {
			map.set_raw(*name, *value);
		}
		let status = StatusCode::new(status);
		SurveyMonkeyReader.read("get survey", status, &map, body.as_bytes())
	}

	#[beet::test]
	fn reads_a_refusal() {
		for (status, id, kind) in [
			(400, "1003", ApiFailureKind::Invalid),
			(401, "1011", ApiFailureKind::Unauthorized),
			(401, "1063", ApiFailureKind::Forbidden),
			(402, "1005", ApiFailureKind::Forbidden),
			(403, "1014", ApiFailureKind::MissingScope),
			(403, "1016", ApiFailureKind::Forbidden),
			(404, "1020", ApiFailureKind::NotFound),
			(404, "1052", ApiFailureKind::Forbidden),
			(503, "1051", ApiFailureKind::Unavailable),
		] {
			let failure = read(
				status,
				&[],
				&format!(r#"{{"error":{{"id":"{id}","message":"No."}}}}"#),
			)
			.unwrap();
			(failure.kind, failure.message.as_str()).xpect_eq((kind, "No."));
		}
		read(200, &[], r#"{"id":"1"}"#).xpect_none();
		// unlinked, whatever the status
		read(
			200,
			&[],
			r#"{"status":1,"errmsg":"Client revoked access grant"}"#,
		)
		.unwrap()
		.kind
		.xpect_eq(ApiFailureKind::Unauthorized);
	}

	#[beet::test]
	fn names_the_host_of_another_region() {
		let failure = read(
			403,
			&[],
			r#"{"error":{"id":1018,"message":"Wrong region"}}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.message.xpect_contains("api.eu.surveymonkey.com");
	}

	/// By the limit met, a day's being no use to wait out.
	#[beet::test]
	fn waits_for_the_limit_met() {
		let limits = |day_left: &'static str| {
			[
				("X-Ratelimit-App-Global-Day-Remaining", day_left),
				("X-Ratelimit-App-Global-Day-Reset", "3600"),
				("X-Ratelimit-App-Global-Minute-Remaining", "0"),
				("X-Ratelimit-App-Global-Minute-Reset", "30"),
			]
		};
		let body = r#"{"error":{"id":"1040","message":"Rate limit reached"}}"#;
		for (day_left, kind, secs) in [
			("0", ApiFailureKind::QuotaSpent, 3_600),
			("120", ApiFailureKind::Throttled, 30),
		] {
			let failure = read(429, &limits(day_left), body).unwrap();
			failure.kind.xpect_eq(kind);
			let wait =
				failure.retry_at.unwrap().secs() - Timestamp::now().secs();
			(secs - 2..=secs).contains(&wait).xpect_true();
		}
	}
}
