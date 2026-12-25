//! [`XReader`], X's refusals.
use beet::prelude::*;
use serde::de::IgnoredAny;

/// Reads a problem, by
/// [Response codes and errors](https://docs.x.com/x-api/fundamentals/response-codes-and-errors):
/// what it is is the end of its `type`, else its status. An answer of `200`
/// that holds `errors` and no `data` is one too.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct XReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
	data: Option<IgnoredAny>,
	errors: Vec<Problem>,
	#[serde(flatten)]
	problem: Problem,
}

/// By either of the two shapes `openapi.json` has for one.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Problem {
	/// An address, or `about:blank`.
	r#type: Option<SmolStr>,
	title: Option<String>,
	detail: Option<String>,
	message: Option<String>,
	code: Option<serde_json::Value>,
	/// Of a limit met, `1s`, `15m` or `24h`.
	limit_window: Option<SmolStr>,
}

impl Problem {
	/// The end of its `type`, else its number, empty where it has neither.
	fn code(&self) -> SmolStr {
		let name = self
			.r#type
			.as_deref()
			.and_then(|address| address.rsplit_once("/problems/"))
			.map(|(_, name)| SmolStr::new(name));
		name.or_else(|| self.code.as_ref().map(|code| code.to_string().into()))
			.unwrap_or_default()
	}

	/// What a problem of this `code` and `status` is.
	fn kind(
		&self,
		code: &str,
		status: u16,
		otherwise: ApiFailureKind,
	) -> ApiFailureKind {
		match (code, status) {
			("credits-depleted" | "spend-cap-reached" | "usage-capped", _)
			| (_, 402) => ApiFailureKind::QuotaSpent,
			(_, 429) if self.limit_window.as_deref() == Some("24h") => {
				ApiFailureKind::QuotaSpent
			}
			("missing-scopes", _) => ApiFailureKind::MissingScope,
			("resource-not-found", _) => ApiFailureKind::NotFound,
			(
				"not-authorized-for-resource"
				| "user-suspended"
				| "user-deactivated",
				_,
			) => ApiFailureKind::Forbidden,
			// one under its key is not over
			("idempotency-conflict", _) => ApiFailureKind::Unavailable,
			// or was, and what came of it is not kept
			("idempotency-response-unavailable", _) => {
				ApiFailureKind::OutcomeUnknown
			}
			_ => otherwise,
		}
	}
}

impl XReader {
	/// When a limit is over where `retry-after` does not say.
	fn retry_at(headers: &HeaderMap) -> Option<Timestamp> {
		headers
			.first_raw("x-rate-limit-reset")?
			.trim()
			.parse::<i64>()
			.ok()
			.map(Timestamp::from_secs)
	}
}

impl ReplyReader for XReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let answer = serde_json::from_slice::<Answer>(body).unwrap_or_default();
		let first = answer.errors.into_iter().next();
		let failure = match StatusReader.read(action, status, headers, body) {
			Some(failure) => failure,
			// a part missing from what is there is no refusal
			None if answer.data.is_some() || first.is_none() => return None,
			None => ApiFailure {
				status: status.as_u16(),
				..default()
			},
		};
		let problem = match first {
			Some(problem) if answer.problem.r#type.is_none() => problem,
			_ => answer.problem,
		};
		let code = problem.code();
		ApiFailure {
			kind: problem.kind(&code, failure.status, failure.kind),
			retry_at: match failure.status {
				429 => failure.retry_at.or_else(|| Self::retry_at(headers)),
				_ => failure.retry_at,
			},
			code,
			message: problem
				.detail
				.or(problem.message)
				.or(problem.title)
				.unwrap_or(failure.message),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(status: u16, body: &serde_json::Value) -> Option<ApiFailure> {
		XReader.read(
			"get post",
			StatusCode::new(status),
			&HeaderMap::new(),
			body.to_string().as_bytes(),
		)
	}

	fn problem(name: &str, detail: &str) -> serde_json::Value {
		json!({
			"type": format!("https://api.x.com/2/problems/{name}"),
			"title": "A problem",
			"detail": detail,
		})
	}

	#[beet::test]
	fn a_problem_is_told_by_its_type() {
		use ApiFailureKind::*;
		for (status, name, expected) in [
			(400, "invalid-request", Invalid),
			(401, "unsupported-authentication", Unauthorized),
			(402, "credits-depleted", QuotaSpent),
			(403, "spend-cap-reached", QuotaSpent),
			(429, "usage-capped", QuotaSpent),
			(403, "missing-scopes", MissingScope),
			(403, "client-forbidden", Forbidden),
			(200, "resource-not-found", NotFound),
			(200, "not-authorized-for-resource", Forbidden),
			(200, "resource-unavailable", Unknown),
			(409, "idempotency-conflict", Unavailable),
			(409, "idempotency-response-unavailable", OutcomeUnknown),
			(429, "too-many-requests", Throttled),
			(500, "internal-error", Unavailable),
		] {
			let body = problem(name, "In words");
			// alone, or as the first of an answer's
			for body in [body.clone(), json!({ "errors": [body] })] {
				if status == 200 && body["errors"].is_null() {
					continue;
				}
				let failure = read(status, &body).unwrap();
				(name, failure.kind).xpect_eq((name, expected));
				failure.status.xpect_eq(status);
				failure.code.as_str().xpect_eq(name);
				failure.message.as_str().xpect_eq("In words");
			}
		}
	}

	#[beet::test]
	fn reads_what_names_no_problem() {
		let failure = read(
			403,
			&json!({"type": "about:blank", "title": "Forbidden", "status": 403}),
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Forbidden);
		failure.code.as_str().xpect_eq("");
		failure.message.as_str().xpect_eq("Forbidden");

		let unpaid = json!({"type": "about:blank", "title": "Payment"});
		let failure = read(402, &unpaid).unwrap();
		failure.kind.xpect_eq(ApiFailureKind::QuotaSpent);

		let failure =
			read(400, &json!({"code": 25, "message": "No text"})).unwrap();
		failure.code.as_str().xpect_eq("25");
		failure.message.as_str().xpect_eq("No text");

		let page = XReader.read(
			"get post",
			StatusCode::new(502),
			&HeaderMap::new(),
			b"<html>",
		);
		page.unwrap().kind.xpect_eq(ApiFailureKind::Unavailable);
	}

	/// What is missing beside what was found is no refusal.
	#[beet::test]
	fn leaves_an_answer_in_part() {
		let errors = [problem("resource-not-found", "No such user")];
		read(200, &json!({"data": {"id": "1"}, "errors": errors})).xpect_none();
		read(200, &json!({"meta": {"result_count": 0}})).xpect_none();
	}

	/// A day's limit is spent, and any other is waited for.
	#[beet::test]
	fn waits_until_a_limit_resets() {
		let read = |headers: &[(&str, &str)], window: &str| {
			let mut map = HeaderMap::new();
			for (name, value) in headers {
				map.set_raw(name, *value);
			}
			let body = json!({
				"type": "about:blank", "title": "Too Many Requests",
				"detail": "Rate limit exceeded", "status": 429,
				"limit_window": window,
			});
			XReader
				.read(
					"get post",
					StatusCode::new(429),
					&map,
					body.to_string().as_bytes(),
				)
				.unwrap()
		};
		let reset = Timestamp::from_secs(1_796_174_100);
		let failure = read(&[("x-rate-limit-reset", "1796174100")], "15m");
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		failure.retry_at.xpect_eq(Some(reset));
		let both = [("x-rate-limit-reset", "1796174100"), ("retry-after", "1")];
		read(&both, "1s")
			.retry_at
			.is_some_and(|at| at != reset)
			.xpect_true();
		read(&[], "15m").retry_at.xpect_none();
		read(&both, "24h").kind.xpect_eq(ApiFailureKind::QuotaSpent);
	}
}
