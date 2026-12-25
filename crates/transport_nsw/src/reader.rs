//! [`TransportNswReader`], what a reply of Transport for NSW's means.
use beet::prelude::*;

/// Reads a refusal of the [gateway](https://opendata.transport.nsw.gov.au/developers/api-basics),
/// which tells a limit by a `403`.
///
/// | Answer | Kind |
/// |---|---|
/// | `X-Error-Detail: Account Over Rate Limit` | [`Throttled`](ApiFailureKind::Throttled) |
/// | `X-Error-Detail: Account Over Quota Limit` | [`QuotaSpent`](ApiFailureKind::QuotaSpent) |
/// | the first's words in the body alone | [`Throttled`](ApiFailureKind::Throttled), the body being the same for both |
/// | any other | as its status |
///
/// "You can also receive HTTP 401 status codes if you go over your limits", so
/// a `401` is read the same.
#[derive(Debug, Default, Clone, Copy)]
pub struct TransportNswReader;

/// Either shape the gateway refuses in.
#[derive(Default, Deserialize)]
struct Refusal {
	#[serde(default)]
	message: Option<String>,
	#[serde(default, rename = "ErrorDetails")]
	details: Option<RefusalDetails>,
}

#[derive(Deserialize)]
struct RefusalDetails {
	#[serde(default, rename = "Message")]
	message: Option<String>,
}

impl ReplyReader for TransportNswReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		// 1. its words, wherever it put them
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let detail = headers.first_raw("x-error-detail").unwrap_or_default();
		let said = refusal
			.details
			.and_then(|details| details.message)
			.or(refusal.message)
			.filter(|message| !message.trim().is_empty());
		// 2. a limit, whichever words name it
		let is_refused = matches!(
			failure.kind,
			ApiFailureKind::Forbidden | ApiFailureKind::Unauthorized
		);
		let names = |limit: &str| {
			detail.to_ascii_lowercase().contains(limit)
				|| said.as_ref().is_some_and(|said| {
					said.to_ascii_lowercase().contains(limit)
				})
		};
		if is_refused && names("over quota limit") {
			failure.kind = ApiFailureKind::QuotaSpent;
		} else if is_refused && names("over rate limit") {
			failure.kind = ApiFailureKind::Throttled;
		}
		if let Some(said) = said {
			failure.message = said;
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each refusal of [API basics](https://opendata.transport.nsw.gov.au/developers/api-basics).
	#[beet::test]
	fn reads_each_refusal() {
		const OVER: &str =
			r#"{"code": 403, "message": "Account over rate limit"}"#;
		const KEY: &str = r#"{"ErrorDetails": {"Message": "The calling application is unauthenticated."}}"#;
		for (status, detail, body, kind) in [
			(
				403,
				"Account Over Rate Limit",
				OVER,
				ApiFailureKind::Throttled,
			),
			(
				403,
				"Account Over Quota Limit",
				OVER,
				ApiFailureKind::QuotaSpent,
			),
			(403, "", OVER, ApiFailureKind::Throttled),
			(
				401,
				"Account Over Quota Limit",
				"",
				ApiFailureKind::QuotaSpent,
			),
			(401, "", KEY, ApiFailureKind::Unauthorized),
			(403, "", "no", ApiFailureKind::Forbidden),
			(500, "", "", ApiFailureKind::Unavailable),
		] {
			let mut headers = HeaderMap::default();
			if !detail.is_empty() {
				headers.set_raw("x-error-detail", detail);
			}
			let failure = TransportNswReader
				.read(
					"trips",
					StatusCode::new(status),
					&headers,
					body.as_bytes(),
				)
				.unwrap();
			failure.kind.xpect_eq(kind);
			if body == KEY {
				failure.message.as_str().xpect_contains("unauthenticated");
			}
		}
	}
}
