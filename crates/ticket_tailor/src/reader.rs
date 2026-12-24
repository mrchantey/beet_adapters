//! [`TicketTailorReader`], what a reply of Ticket Tailor's means.
use beet::prelude::*;

/// Reads a refusal by its status and the
/// [code](https://developers.tickettailor.com/docs/intro#errors) in its body.
#[derive(Debug, Default, Clone, Copy)]
pub struct TicketTailorReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	error_code: SmolStr,
	message: String,
	/// What is wrong with each field of a write.
	errors: Vec<RefusedField>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedField {
	field: Option<SmolStr>,
	messages: Vec<String>,
}

impl TicketTailorReader {
	/// How long a throttle lasts at the most, the
	/// [window](https://developers.tickettailor.com/docs/intro#rate-limiting)
	/// its requests are counted in.
	const WINDOW: Duration = Duration::from_secs(30 * 60);

	/// When a throttle ends, by the headers that say.
	fn again(headers: &HeaderMap) -> Timestamp {
		let reset = || {
			let secs = headers.first_raw("x-rate-limit-reset")?.trim();
			(Timestamp::now() + Duration::from_secs(secs.parse().ok()?)).xsome()
		};
		ApiFailure::retry_after(headers)
			.or_else(reset)
			.unwrap_or_else(|| Timestamp::now() + Self::WINDOW)
	}
}

impl ReplyReader for TicketTailorReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let failure = StatusReader.read(action, status, headers, body)?;
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let kind = match (refusal.error_code.as_str(), failure.kind) {
			("VALIDATION_ERROR", _) => ApiFailureKind::Invalid,
			// a key does what its roles allow
			(_, ApiFailureKind::Forbidden) => ApiFailureKind::MissingScope,
			(_, kind) => kind,
		};
		// 1. in its own words, those of each field after them
		let mut message = match refusal.message.is_empty() {
			true => failure.message,
			false => refusal.message,
		};
		if kind == ApiFailureKind::MissingScope {
			message.push_str(" The key's roles may not cover it.");
		}
		for text in refusal.errors.iter().flat_map(|field| &field.messages) {
			message.push(' ');
			message.push_str(text);
		}
		// 2. and when to ask again
		ApiFailure {
			retry_at: match kind {
				ApiFailureKind::Throttled => Some(Self::again(headers)),
				_ => failure.retry_at,
			},
			kind,
			message,
			code: refusal.error_code,
			field: refusal.errors.into_iter().find_map(|field| field.field),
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
		headers: &[(&'static str, &str)],
		body: &str,
	) -> Option<ApiFailure> {
		let mut map = HeaderMap::default();
		for (name, value) in headers {
			map.set_raw(*name, *value);
		}
		TicketTailorReader.read(
			"get event",
			StatusCode::new(status),
			&map,
			body.as_bytes(),
		)
	}

	/// Every row of the vendor's table, and the conflict its MCP server
	/// documents.
	#[beet::test]
	fn reads_each_refusal() {
		for (status, kind) in [
			(400, ApiFailureKind::Invalid),
			(401, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::MissingScope),
			(404, ApiFailureKind::NotFound),
			(409, ApiFailureKind::Conflict),
			(422, ApiFailureKind::Invalid),
			(429, ApiFailureKind::Throttled),
			(500, ApiFailureKind::Unavailable),
			(503, ApiFailureKind::Unavailable),
		] {
			for body in ["", r#"{"status":0,"error_code":"X","message":"no"}"#]
			{
				read(status, &[], body).unwrap().kind.xpect_eq(kind);
			}
		}
		read(200, &[], "{}").xpect_none();
		read(201, &[], "{}").xpect_none();
	}

	/// By the guide's example of a refused write.
	#[beet::test]
	fn says_which_field_is_wrong() {
		let failure = read(
			400,
			&[],
			r#"{
				"status": 400,
				"error_code": "VALIDATION_ERROR",
				"message": "Validation error.",
				"errors": [{
					"field": "email",
					"value": "nobody",
					"messages": ["is not an email."],
					"expected": []
				}]
			}"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.as_str().xpect_eq("VALIDATION_ERROR");
		failure.field.xpect_eq(Some("email".into()));
		failure
			.message
			.as_str()
			.xpect_eq("Validation error. is not an email.");
	}

	/// A throttle ends when a header says, or else with its window.
	#[beet::test]
	fn says_when_to_ask_again() {
		let waits = |headers: &[(&'static str, &str)]| {
			let again = read(429, headers, "").unwrap().retry_at.unwrap();
			(again.millis() - Timestamp::now().millis() + 500) / 1_000
		};
		waits(&[("retry-after", "90"), ("x-rate-limit-reset", "7")])
			.xpect_eq(90);
		waits(&[("x-rate-limit-reset", "7")]).xpect_eq(7);
		waits(&[]).xpect_eq(30 * 60);
	}
}
