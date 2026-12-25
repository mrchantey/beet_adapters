//! [`SmartThingsReader`], what a reply of SmartThings' means.
use beet::prelude::*;

/// Reads a refusal by its status and its `error`, by
/// [Rate Limits](https://developer.smartthings.com/docs/getting-started/rate-limits),
/// [API Overview](https://developer.smartthings.com/docs/service-integrations/api-overview)
/// and [Troubleshoot](https://developer.smartthings.com/docs/service-integrations/troubleshoot).
#[derive(Debug, Default, Clone, Copy)]
pub struct SmartThingsReader;

#[derive(Deserialize)]
struct WireRefusal {
	error: WireError,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireError {
	code: SmolStr,
	message: String,
	details: Vec<WireErrorDetail>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireErrorDetail {
	target: Option<String>,
	message: String,
}

impl WireError {
	/// Its message, with whatever each detail says more.
	fn said(&self) -> String {
		self.details
			.iter()
			.filter(|detail| !detail.message.is_empty())
			.fold(self.message.clone(), |said, detail| {
				let target = detail
					.target
					.as_ref()
					.map(|target| format!("`{target}`: "))
					.unwrap_or_default();
				match said.is_empty() {
					true => format!("{target}{}", detail.message),
					false => format!("{said} ({target}{})", detail.message),
				}
			})
	}
}

impl SmartThingsReader {
	/// How long until a limit lets go.
	///
	/// API Overview has it in milliseconds, Rate Limits and Troubleshoot in
	/// seconds. No window but that of rooms is longer than 900 seconds, so a
	/// greater number is taken for milliseconds, and a lesser for seconds,
	/// which never asks again too soon.
	fn reset(headers: &HeaderMap) -> Option<Duration> {
		const LONGEST: u64 = 900;
		let left = headers
			.first_raw("x-ratelimit-reset")?
			.trim()
			.parse::<u64>()
			.ok()?;
		match left > LONGEST {
			true => Duration::from_millis(left),
			false => Duration::from_secs(left),
		}
		.xsome()
	}
}

impl ReplyReader for SmartThingsReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let error = serde_json::from_slice::<WireRefusal>(body)
			.map(|refusal| refusal.error)
			.unwrap_or_default();
		let said = error.said();
		if !said.is_empty() {
			failure.message = said;
		}
		failure.code = error.code;
		match status.as_u16() {
			// a plan that lapsed or whose month is spent, never asked again
			402 => {
				failure.kind = ApiFailureKind::QuotaSpent;
				failure.message = format!(
					"its plan has lapsed, or its calls for the month are \
					 spent: see the developer console. {}",
					failure.message
				);
			}
			// flagged, by the pages on events
			418 => failure.kind = ApiFailureKind::Forbidden,
			429 => {
				if let Some(wait) = Self::reset(headers) {
					failure.retry_at = Some(Timestamp::now() + wait);
				}
			}
			_ => {}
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
		SmartThingsReader
			.read("act", StatusCode::new(status), &headers, body.as_bytes())
			.unwrap()
	}

	/// As Rate Limits shows one.
	#[beet::test]
	fn tells_what_was_wrong() {
		let failure = read(
			422,
			None,
			r#"{"requestId":"1","error":{"code":"ConstraintViolationError",
				"message":"The request is malformed.","details":[
				{"code":"NotValidValue","target":"commands[0].arguments",
				"message":"must be at most 100"}]}}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.as_str().xpect_eq("ConstraintViolationError");
		failure.message.as_str().xpect_eq(
			"The request is malformed. (`commands[0].arguments`: must be at \
			 most 100)",
		);
	}

	/// Asking again spends what a lapsed plan has none of.
	#[beet::test]
	fn asks_no_more_of_a_spent_plan() {
		let failure = read(402, None, "");
		failure.kind.xpect_eq(ApiFailureKind::QuotaSpent);
		failure.message.xpect_contains("developer console");
		read(418, None, "").kind.xpect_eq(ApiFailureKind::Forbidden);
	}

	/// Whichever unit it is told in, it is not asked again too soon.
	#[beet::test]
	fn waits_for_its_limit() {
		for (reset, wait) in [("30", 30_000), ("45000", 45_000)] {
			let failure = read(429, Some(reset), "");
			failure.kind.xpect_eq(ApiFailureKind::Throttled);
			let told =
				failure.retry_at.unwrap().millis() - Timestamp::now().millis();
			(wait - 2_000..=wait).contains(&told).xpect_true();
		}
		read(429, None, "").retry_at.xpect_none();
	}
}
