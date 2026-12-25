//! [`GithubReader`], what a reply of GitHub's means.
use beet::prelude::*;

/// Reads a refusal as GitHub words one.
///
/// A `403` is a throttle, a permission lacking or a plain refusal, which its
/// headers and message tell apart.
#[derive(Debug, Default, Clone, Copy)]
pub struct GithubReader;

/// A refusal's body, by
/// [troubleshooting](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api#validation-failed).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	message: String,
	errors: Vec<RefusedField>,
}

/// One thing wrong with a request, some answering prose alone.
#[derive(Deserialize)]
#[serde(untagged)]
enum RefusedField {
	Told {
		code: SmolStr,
		#[serde(default)]
		field: Option<SmolStr>,
		#[serde(default)]
		message: Option<String>,
	},
	Prose(String),
	Other(serde::de::IgnoredAny),
}

impl RefusedField {
	fn message(&self) -> Option<String> {
		match self {
			Self::Told {
				message: Some(message),
				..
			} => message.clone().xsome(),
			Self::Told { code, field, .. } => match field {
				Some(field) => format!("`{field}` is `{code}`").xsome(),
				None => format!("`{code}`").xsome(),
			},
			Self::Prose(message) => message.clone().xsome(),
			Self::Other(_) => None,
		}
	}
}

impl GithubReader {
	/// The code of a refusal that says a repository or an issue has moved.
	pub(crate) const MOVED: &'static str = "moved";
	/// How long to wait where a throttle does not say, by
	/// [the rate limits](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api#exceeding-the-rate-limit).
	const WAIT: Duration = Duration::from_secs(60);

	/// When to ask again, `None` for a refusal that is no throttle.
	///
	/// Either limit answers a `403` or a `429`: the hour's with nothing
	/// remaining, the other with a `Retry-After` or by its message alone.
	fn throttled(
		status: StatusCode,
		headers: &HeaderMap,
		message: &str,
	) -> Option<Timestamp> {
		if !matches!(status.as_u16(), 403 | 429) {
			return None;
		}
		let is_spent = headers.first_raw("x-ratelimit-remaining") == Some("0");
		let is_throttle = status.as_u16() == 429
			|| is_spent
			|| headers.first_raw("retry-after").is_some()
			|| message.to_lowercase().contains("rate limit");
		if !is_throttle {
			return None;
		}
		let reset = || {
			headers
				.first_raw("x-ratelimit-reset")
				.filter(|_| is_spent)
				.and_then(|secs| secs.trim().parse::<i64>().ok())
				.map(Timestamp::from_secs)
		};
		ApiFailure::retry_after(headers)
			.or_else(reset)
			.unwrap_or_else(|| Timestamp::now() + Self::WAIT)
			.xsome()
	}
}

impl ReplyReader for GithubReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let details = refusal
			.errors
			.iter()
			.filter_map(RefusedField::message)
			.collect::<Vec<_>>();
		failure.message = match details.is_empty() {
			true => refusal.message.clone(),
			false => format!("{}: {}", refusal.message, details.join(", ")),
		};
		if let Some(RefusedField::Told { code, field, .. }) =
			refusal.errors.first()
		{
			failure.code = code.clone();
			failure.field = field.clone();
		}

		if let Some(retry_at) =
			Self::throttled(status, headers, &refusal.message)
		{
			failure.kind = ApiFailureKind::Throttled;
			failure.retry_at = Some(retry_at);
		} else if matches!(status.as_u16(), 301 | 302 | 307 | 308) {
			// never followed, since where it leads is another repository's, and
			// the credential may be left behind on the way
			failure.kind = ApiFailureKind::NotFound;
			failure.code = Self::MOVED.into();
			failure.message =
				"it is somewhere else now: a repository that was \
				renamed or moved is asked for by its present name"
					.into();
		} else if status.as_u16() == 403
			&& refusal.message.contains("Resource not accessible")
		{
			failure.kind = ApiFailureKind::MissingScope;
			if let Some(needs) =
				headers.first_raw("x-accepted-github-permissions")
			{
				failure.message =
					format!("{}, it takes `{needs}`", failure.message);
			}
		} else if status.as_u16() == 403
			&& headers.first_raw("x-github-sso").is_some()
		{
			failure.message = format!(
				"{}: authorize the token for the organization's single sign-on",
				failure.message
			);
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, headers: &[(&str, &str)], body: &str) -> ApiFailure {
		let mut map = HeaderMap::default();
		for (name, value) in headers {
			map.set_raw(*name, *value);
		}
		GithubReader
			.read("get issue", StatusCode::new(status), &map, body.as_bytes())
			.unwrap()
	}

	#[beet::test]
	fn reads_each_kind() {
		let denied = r#"{"message": "Resource not accessible by personal access token"}"#;
		for (status, body, kind) in [
			(
				401,
				r#"{"message": "Bad credentials"}"#,
				ApiFailureKind::Unauthorized,
			),
			(
				403,
				r#"{"message": "Repository was archived"}"#,
				ApiFailureKind::Forbidden,
			),
			(403, denied, ApiFailureKind::MissingScope),
			(404, r#"{"message": "Not Found"}"#, ApiFailureKind::NotFound),
			(
				410,
				r#"{"message": "This issue was deleted"}"#,
				ApiFailureKind::NotFound,
			),
			(
				422,
				r#"{"message": "Validation Failed"}"#,
				ApiFailureKind::Invalid,
			),
			(503, "", ApiFailureKind::Unavailable),
		] {
			read(status, &[], body).kind.xpect_eq(kind);
		}
		read(
			403,
			&[("x-accepted-github-permissions", "issues=write")],
			denied,
		)
		.message
		.xpect_contains("it takes `issues=write`");
	}

	/// Where the hour's allowance is spent and where too much was asked at
	/// once, by either status.
	#[beet::test]
	fn waits_as_long_as_it_is_told() {
		let now = Timestamp::now().millis() / 1_000;
		let reset = (now + 1_200).to_string();
		let wait = |headers: &[(&str, &str)], body: &str| {
			let failure = read(403, headers, body);
			failure.kind.xpect_eq(ApiFailureKind::Throttled);
			failure.retry_at.unwrap().millis() / 1_000 - now
		};
		let near = |wait: i64, secs: i64| (wait - secs).abs() <= 2;
		let spent = [
			("x-ratelimit-remaining", "0"),
			("x-ratelimit-reset", reset.as_str()),
		];
		near(wait(&spent, ""), 1_200).xpect_true();
		near(wait(&[("retry-after", "30")], ""), 30).xpect_true();
		// one that says neither, the hour's being far from spent
		let secondary =
			r#"{"message": "You have exceeded a secondary rate limit."}"#;
		let plenty = [
			("x-ratelimit-remaining", "4000"),
			("x-ratelimit-reset", reset.as_str()),
		];
		near(wait(&plenty, secondary), 60).xpect_true();
		read(429, &[], "").kind.xpect_eq(ApiFailureKind::Throttled);
	}

	/// By the codes of
	/// [validation failed](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api#validation-failed).
	#[beet::test]
	fn quotes_what_is_wrong() {
		let failure = read(
			422,
			&[],
			r#"{"message": "Validation Failed", "errors": [
				{"resource": "Issue", "code": "missing_field", "field": "title"},
				{"resource": "Issue", "code": "custom", "message": "too many"},
				"and in words", 7]}"#,
		);
		failure.code.xpect_eq("missing_field");
		failure.field.unwrap().xpect_eq("title");
		failure.message.xpect_eq(
			"Validation Failed: `title` is `missing_field`, too many, and in \
			 words",
		);
	}

	#[beet::test]
	fn says_what_has_moved() {
		let failure = read(301, &[], r#"{"message": "Moved Permanently"}"#);
		failure.kind.xpect_eq(ApiFailureKind::NotFound);
		failure.message.xpect_contains("its present name");
	}
}
