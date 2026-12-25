//! [`StackExchangeReader`], what a reply of Stack Exchange's means.
use beet::prelude::*;

/// Reads a refusal by the `error_id` in its body, its status being `400`
/// whatever the refusal is
/// ([error handling](https://api.stackexchange.com/docs/error-handling)).
#[derive(Debug, Default, Clone, Copy)]
pub struct StackExchangeReader;

/// The fields of the
/// [wrapper](https://api.stackexchange.com/docs/wrapper) a refusal has.
#[derive(Deserialize)]
struct Refusal {
	error_id: u16,
	#[serde(default)]
	error_name: SmolStr,
	#[serde(default)]
	error_message: String,
	backoff: Option<u64>,
	quota_remaining: Option<i64>,
}

impl StackExchangeReader {
	/// The code of a request that was seen before.
	pub(crate) const DUPLICATE: &'static str = "duplicate_request";
	/// How long one cut off waits, "30 seconds to a few minutes typically"
	/// ([throttles](https://api.stackexchange.com/docs/throttle)).
	const CUT_OFF: Duration = Duration::from_secs(5 * 60);
}

impl Refusal {
	fn kind(&self) -> ApiFailureKind {
		match self.error_id {
			// an id that is no number among them, one nobody has being no
			// error
			400 | 404 | 405 => ApiFailureKind::Invalid,
			401 | 402 | 406 => ApiFailureKind::Unauthorized,
			403 => ApiFailureKind::MissingScope,
			// for quality, for reputation or for pace, as its message alone
			// says
			407 => ApiFailureKind::Forbidden,
			409 => ApiFailureKind::Conflict,
			500 | 503 => ApiFailureKind::Unavailable,
			502 if self.quota_remaining == Some(0) => {
				ApiFailureKind::QuotaSpent
			}
			502 => ApiFailureKind::Throttled,
			_ => ApiFailureKind::Unknown,
		}
	}
}

impl ReplyReader for StackExchangeReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let Ok(refusal) = serde_json::from_slice::<Refusal>(body) else {
			return StatusReader.read(action, status, headers, body);
		};
		let kind = refusal.kind();
		let wait = refusal
			.backoff
			.map(Duration::from_secs)
			.or((kind == ApiFailureKind::Throttled).then_some(Self::CUT_OFF));
		ApiFailure {
			status: status.as_u16(),
			code: refusal.error_name,
			retry_at: wait.map(|wait| Timestamp::now() + wait),
			..ApiFailure::new(kind, refusal.error_message)
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each error of
	/// [error handling](https://api.stackexchange.com/docs/error-handling),
	/// all of one status.
	#[beet::test]
	fn reads_each_refusal() {
		let read = |id: u16, more: &str| {
			let body = format!(
				r#"{{"error_id":{id},"error_message":"Said","error_name":"named"{more}}}"#
			);
			StackExchangeReader
				.read(
					"read questions",
					StatusCode::BAD_REQUEST,
					&HeaderMap::default(),
					body.as_bytes(),
				)
				.unwrap()
		};
		for (id, kind) in [
			(400, ApiFailureKind::Invalid),
			(401, ApiFailureKind::Unauthorized),
			(402, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::MissingScope),
			(404, ApiFailureKind::Invalid),
			(405, ApiFailureKind::Invalid),
			(406, ApiFailureKind::Unauthorized),
			(407, ApiFailureKind::Forbidden),
			(409, ApiFailureKind::Conflict),
			(500, ApiFailureKind::Unavailable),
			(502, ApiFailureKind::Throttled),
			(503, ApiFailureKind::Unavailable),
			(599, ApiFailureKind::Unknown),
		] {
			let failure = read(id, "");
			failure.kind.xpect_eq(kind);
			failure.message.as_str().xpect_eq("Said");
			failure.code.as_str().xpect_eq("named");
			failure
				.retry_at
				.is_some()
				.xpect_eq(kind == ApiFailureKind::Throttled);
		}
		// the day's allowance is no throttle, and a wait is as it says
		read(502, r#","quota_remaining":0"#)
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
		let wait = |failure: ApiFailure| {
			failure.retry_at.unwrap().secs() - Timestamp::now().secs()
		};
		(9..=10)
			.contains(&wait(read(502, r#","backoff":10"#)))
			.xpect_true();
		(wait(read(502, "")) > 60).xpect_true();
	}

	/// An answer is none, and neither is one that something else gave.
	#[beet::test]
	fn reads_what_is_no_refusal() {
		let read = |status: StatusCode, body: &str| {
			StackExchangeReader
				.read("x", status, &HeaderMap::default(), body.as_bytes())
				.map(|failure| failure.kind)
		};
		read(StatusCode::OK, r#"{"items":[],"has_more":false}"#).xpect_none();
		read(StatusCode::BAD_GATEWAY, "<html>")
			.xpect_eq(Some(ApiFailureKind::Unavailable));
	}
}
