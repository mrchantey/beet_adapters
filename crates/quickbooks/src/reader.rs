//! [`QuickBooksReader`], what a reply of QuickBooks' means.
use beet::prelude::*;

/// Reads the
/// [`Fault`](https://developer.intuit.com/app/developer/qbo/docs/develop/troubleshooting/error-codes)
/// of a refusal, which may sit in a `200`.
#[derive(Debug, Default, Clone, Copy)]
pub struct QuickBooksReader;

#[derive(Deserialize)]
struct FaultReply {
	#[serde(alias = "fault")]
	#[serde(rename = "Fault")]
	fault: Option<Fault>,
	/// Where a query says its own.
	#[serde(rename = "QueryResponse")]
	query: Option<QueryFault>,
}

#[derive(Deserialize)]
struct QueryFault {
	#[serde(rename = "Fault")]
	fault: Option<Fault>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fault {
	#[serde(rename = "Error", alias = "error")]
	errors: Vec<FaultError>,
	#[serde(rename = "type")]
	kind: SmolStr,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct FaultError {
	#[serde(rename = "Message", alias = "message")]
	message: String,
	#[serde(rename = "Detail", alias = "detail")]
	detail: Option<String>,
	code: SmolStr,
	element: Option<SmolStr>,
}

impl Fault {
	/// The fault `body` holds, wherever it says it.
	fn read(body: &[u8]) -> Option<Self> {
		const NAME: &[u8] = b"ault\"";
		// spared the parse in nearly every reply
		if !body.windows(NAME.len()).any(|window| window == NAME) {
			return None;
		}
		let reply = serde_json::from_slice::<FaultReply>(body).ok()?;
		reply.fault.or_else(|| reply.query?.fault)
	}
}

impl QuickBooksReader {
	/// How long a throttled app is told to wait.
	const THROTTLED: Duration = Duration::from_secs(60);

	/// What a code means, `None` where its status says it already.
	fn kind(code: &str) -> Option<ApiFailureKind> {
		match code {
			"100" | "110" | "3200" | "3202" => ApiFailureKind::Unauthorized,
			"3100" => ApiFailureKind::MissingScope,
			// no admin of the company, or its subscription ended
			"120" | "5020" | "5030" | "6190" => ApiFailureKind::Forbidden,
			"130" | "140" | "150" => ApiFailureKind::Unavailable,
			// an id is a number, so any other text names nothing
			"610" | "2030" => ApiFailureKind::NotFound,
			// a repeat, a name or a number taken, or a version passed by
			"600" | "630" | "5010" | "6140" | "6240" => {
				ApiFailureKind::Conflict
			}
			_ => return None,
		}
		.xsome()
	}

	/// The kind of a fault no code of it tells.
	fn kind_of_fault(kind: &str) -> ApiFailureKind {
		match kind {
			"AuthenticationFault" | "AUTHENTICATION" => {
				ApiFailureKind::Unauthorized
			}
			"AuthorizationFault" => ApiFailureKind::Forbidden,
			"SystemFault" => ApiFailureKind::Unavailable,
			_ => ApiFailureKind::Invalid,
		}
	}
}

impl ReplyReader for QuickBooksReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let held = StatusReader.read(action, status, headers, body);
		let fault = Fault::read(body);
		let mut failure = match (held, &fault) {
			(Some(failure), _) => failure,
			(None, Some(fault)) => {
				let mut failure = ApiFailure::new(
					Self::kind_of_fault(&fault.kind),
					String::new(),
				);
				failure.status = status.as_u16();
				failure
			}
			(None, None) => return None,
		};
		if failure.kind == ApiFailureKind::Throttled
			&& failure.retry_at.is_none()
		{
			failure.retry_at = Some(Timestamp::now() + Self::THROTTLED);
		}
		// a query says `100` of its own, in a fault of validation
		let is_validation = fault
			.as_ref()
			.is_some_and(|fault| fault.kind.starts_with("Validation"));
		let Some(error) =
			fault.and_then(|fault| fault.errors.into_iter().next())
		else {
			return failure.xsome();
		};
		failure.kind = Self::kind(&error.code)
			.filter(|_| !(is_validation && error.code == "100"))
			.unwrap_or(failure.kind);
		failure.message = error
			.detail
			.filter(|detail| !detail.is_empty())
			.unwrap_or(error.message);
		failure.code = error.code;
		failure.field = error.element.filter(|element| !element.is_empty());
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		QuickBooksReader.read(
			"test",
			StatusCode::new(status),
			&default(),
			body.as_bytes(),
		)
	}

	/// The troubleshooting page's own stale object.
	#[beet::test]
	fn reads_a_fault() {
		let body = r#"{
			"Fault": {
				"Error": [{
					"Message": "Stale Object Error",
					"Detail": "Stale Object Error : You and another were working on this",
					"code": "5010",
					"element": ""
				}],
				"type": "ValidationFault"
			},
			"time": "2017-09-29T09:17:31.892-07:00"
		}"#;
		// "the response body may contain a <Fault>" beneath a 200
		for status in [200, 400] {
			let failure = read(status, body).unwrap();
			failure.kind.xpect_eq(ApiFailureKind::Conflict);
			failure.code.as_str().xpect_eq("5010");
			failure.message.xpect_contains("working on this");
			failure.field.xpect_none();
		}
	}

	/// The
	/// [queries page](https://developer.intuit.com/app/developer/qbo/docs/learn/explore-the-quickbooks-online-api/data-queries)'s
	/// own, whose `100` is no matter of signing in as an authentication
	/// fault's is.
	#[beet::test]
	fn reads_a_querys_fault() {
		let failure = read(
			200,
			r#"{ "QueryResponse": { "Fault": {
				"type": "Validation",
				"Error": [{
					"code": "100",
					"element": "query",
					"Message": "OBJECT name not available"
				}]
			} } }"#,
		)
		.unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("query".into()));
		read(
			400,
			r#"{ "Fault": {
				"type": "AuthenticationFault",
				"Error": [{ "code": "100", "Message": "General Authentication Error" }]
			} }"#,
		)
		.unwrap()
		.kind
		.xpect_eq(ApiFailureKind::Unauthorized);
	}

	#[beet::test]
	fn passes_over_a_good_reply() {
		read(200, r#"{ "QueryResponse": {} }"#).xpect_none();
		// a note that only says the word
		read(200, r#"{ "Invoice": { "PrivateNote": "our \"fault\"" } }"#)
			.xpect_none();
	}

	/// Told to wait a minute, by the page on limits.
	#[beet::test]
	fn waits_where_nothing_says_how_long() {
		let failure = read(429, "").unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Throttled);
		(failure.retry_at.unwrap() > Timestamp::now()).xpect_true();
	}
}
