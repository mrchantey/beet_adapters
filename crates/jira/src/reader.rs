//! [`JiraReader`], what a reply of Jira's means.
use beet::prelude::*;

/// Reads a refusal by its status, with what Jira says of it.
///
/// Jira answers one it does not know as if they were anybody, ie with no
/// projects at all, so what it says of the
/// [login](https://developer.atlassian.com/cloud/jira/platform/basic-auth-for-rest-apis/#captcha)
/// comes before the status.
#[derive(Debug, Default, Clone, Copy)]
pub struct JiraReader;

/// An `ErrorCollection` of the
/// [schema](https://developer.atlassian.com/cloud/jira/platform/swagger-v3.v3.json),
/// or the one `message` of what stands before Jira.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Refusal {
	error_messages: Vec<String>,
	/// By the field each is about.
	errors: BTreeMap<String, String>,
	message: String,
}

impl Refusal {
	fn message(self) -> Option<String> {
		self.error_messages
			.into_iter()
			.chain(
				self.errors
					.into_iter()
					.map(|(field, said)| format!("{field}: {said}")),
			)
			.chain([self.message])
			.filter(|said| !said.is_empty())
			.collect::<Vec<_>>()
			.join(", ")
			.xsome()
			.filter(|said| !said.is_empty())
	}
}

impl JiraReader {
	/// What a refused login is told by, on a reply of any status.
	const LOGIN: &'static str = "x-seraph-loginreason";
}

impl ReplyReader for JiraReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		// 1. who asked, before what they were answered
		let login = headers.first_raw(Self::LOGIN).unwrap_or_default();
		let refused = |message: &str| {
			ApiFailure {
				status: status.as_u16(),
				code: login.into(),
				..ApiFailure::new(ApiFailureKind::Unauthorized, message)
			}
			.xsome()
		};
		if login.contains("AUTHENTICATION_DENIED") {
			return refused(
				"too many logins failed, so Jira asks its user for a CAPTCHA: \
				 sign in to the site in a browser",
			);
		}
		if login.contains("AUTHENTICATED_FAILED") {
			return refused("Jira knows no such address and token");
		}
		// 2. what they were answered
		let mut failure = StatusReader.read(action, status, headers, body)?;
		if let Some(limit) = headers.first_raw("ratelimit-reason") {
			failure.code = limit.into();
		}
		if let Some(message) = serde_json::from_slice::<Refusal>(body)
			.ok()
			.and_then(Refusal::message)
		{
			if message.contains("scope does not match") {
				failure.kind = ApiFailureKind::MissingScope;
			}
			failure.message = message;
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(
		status: u16,
		header: (&str, &str),
		body: &str,
	) -> Option<ApiFailure> {
		let mut headers = HeaderMap::default();
		headers.set_raw(header.0, header.1);
		JiraReader.read(
			"list projects",
			StatusCode::new(status),
			&headers,
			body.as_bytes(),
		)
	}

	/// The first body is the schema's own.
	#[beet::test]
	fn keeps_what_jira_says() {
		let invalid = read(
			400,
			("retry-after", "1"),
			r#"{"errorMessages":["Field 'priority' is required"],"errors":{}}"#,
		)
		.unwrap();
		invalid.kind.xpect_eq(ApiFailureKind::Invalid);
		invalid.message.xpect_eq("Field 'priority' is required");
		read(
			400,
			("retry-after", "1"),
			r#"{"errorMessages":[],"errors":{"duedate":"Not a date"}}"#,
		)
		.unwrap()
		.message
		.xpect_eq("duedate: Not a date");
		read(502, ("retry-after", "1"), "<html>")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}

	/// By [rate limiting](https://developer.atlassian.com/cloud/jira/platform/rate-limiting/).
	#[beet::test]
	fn says_which_limit() {
		let throttled =
			read(429, ("ratelimit-reason", "jira-burst-based"), "").unwrap();
		throttled.kind.xpect_eq(ApiFailureKind::Throttled);
		throttled.code.as_str().xpect_eq("jira-burst-based");
	}

	/// One not signed in is no one with nothing to see.
	#[beet::test]
	fn reads_the_login_first() {
		for (status, reason) in [
			(200, "AUTHENTICATED_FAILED"),
			(404, "AUTHENTICATED_FAILED"),
			(403, "AUTHENTICATION_DENIED"),
		] {
			read(status, ("X-Seraph-LoginReason", reason), "{}")
				.unwrap()
				.kind
				.xpect_eq(ApiFailureKind::Unauthorized);
		}
		read(200, ("X-Seraph-LoginReason", "OK"), "{}").xpect_none();
	}

	#[beet::test]
	fn tells_a_scope_from_a_token() {
		let kind = |body| read(401, ("retry-after", "1"), body).unwrap().kind;
		kind(r#"{"code":401,"message":"Unauthorized; scope does not match"}"#)
			.xpect_eq(ApiFailureKind::MissingScope);
		kind(r#"{"code":401,"message":"Unauthorized"}"#)
			.xpect_eq(ApiFailureKind::Unauthorized);
	}
}
