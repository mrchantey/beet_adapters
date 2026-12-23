//! [`DiscordReader`], Discord's refusals.
use beet::prelude::*;

/// Reads the `{code, message, errors}` of
/// <https://docs.discord.com/developers/reference#error-messages> and the
/// `{message, retry_after, global}` of
/// <https://docs.discord.com/developers/topics/rate-limits#exceeding-a-rate-limit>.
pub(crate) struct DiscordReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: u64,
	message: String,
	errors: serde_json::Value,
	/// Seconds, with a fraction.
	retry_after: Option<f64>,
}

impl ReplyReader for DiscordReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		// a proxy before Discord answers with a page, which says nothing
		let failure = StatusReader.read(action, status, headers, body)?;
		let Ok(refusal) = serde_json::from_slice::<Refusal>(body) else {
			return failure.xsome();
		};
		let retry_at = refusal
			.retry_after
			.filter(|secs| secs.is_finite() && *secs >= 0.)
			.map(|secs| {
				Timestamp::now()
					+ Duration::from_millis((secs * 1000.).ceil() as u64)
			});
		ApiFailure {
			kind: Self::kind(refusal.code).unwrap_or(failure.kind),
			code: match refusal.code {
				0 => SmolStr::default(),
				code => code.to_string().into(),
			},
			message: match refusal.message.is_empty() {
				true => failure.message,
				false => refusal.message,
			},
			field: Self::field(&refusal.errors),
			retry_at: retry_at.or(failure.retry_at),
			status: failure.status,
		}
		.xsome()
	}
}

impl DiscordReader {
	/// The codes saying more than their status does, from
	/// <https://docs.discord.com/developers/topics/opcodes-and-status-codes#json>.
	fn kind(code: u64) -> Option<ApiFailureKind> {
		match code {
			// an unknown channel, message, user and so on
			10_001..=10_999 => ApiFailureKind::NotFound,
			// the account must be verified, or lacks access or a permission
			40_002 | 50_001 | 50_013 => ApiFailureKind::Forbidden,
			// a slowmode, a write limit, edits of old messages, direct messages
			// opened too fast and a resource limited
			20_016 | 20_022 | 20_028 | 30_046 | 40_003 | 40_062 => {
				ApiFailureKind::Throttled
			}
			130_000 => ApiFailureKind::Unavailable,
			_ => return None,
		}
		.xsome()
	}

	/// The path of the first field blamed, ie `embeds.0.title`.
	fn field(errors: &serde_json::Value) -> Option<SmolStr> {
		let mut path = Vec::new();
		let mut errors = errors;
		while let Some(fields) = errors.as_object()
			&& !fields.contains_key("_errors")
			&& let Some((name, inner)) = fields.iter().next()
		{
			path.push(name.as_str());
			errors = inner;
		}
		Some(path.join("."))
			.filter(|path| !path.is_empty())
			.map(SmolStr::from)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		DiscordReader
			.read(
				"act",
				StatusCode::from(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// The documentation's own examples.
	#[beet::test]
	fn reads_a_refusal() {
		let failure = read(
			400,
			r#"{"code": 50035, "errors": {"activities": {"0": {"platform": {"_errors": [{"code": "BASE_TYPE_CHOICES", "message": "Value must be one of ('desktop', 'android', 'ios')."}]}}}}, "message": "Invalid Form Body"}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.as_str().xpect_eq("50035");
		failure
			.field
			.unwrap()
			.as_str()
			.xpect_eq("activities.0.platform");

		let failure = read(
			429,
			r#"{"message": "You are being rate limited.", "retry_after": 64.57, "global": false}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		let wait =
			failure.retry_at.unwrap().millis() - Timestamp::now().millis();
		(wait > 60_000 && wait <= 64_570).xpect_true();
	}

	#[beet::test]
	fn a_code_says_more_than_its_status() {
		read(400, r#"{"code": 10003, "message": "Unknown Channel"}"#)
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		read(403, r#"{"code": 50001, "message": "Missing Access"}"#)
			.kind
			.xpect_eq(ApiFailureKind::Forbidden);
	}

	#[beet::test]
	fn a_limit_of_any_status_is_a_throttle() {
		for body in [
			r#"{"code": 40003, "message": "You are opening direct messages too fast"}"#,
			r#"{"code": 30046, "message": "Maximum number of edits to messages older than 1 hour reached. Try again later"}"#,
		] {
			read(403, body)
				.kind
				.xpect_eq(ApiFailureKind::Throttled);
		}
	}

	/// A page of a proxy before Discord is read by its status.
	#[beet::test]
	fn reads_a_page_by_its_status() {
		read(502, "<html>Bad gateway</html>")
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}
}
