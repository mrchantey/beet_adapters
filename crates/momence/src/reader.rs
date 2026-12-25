//! [`MomenceReader`], what a reply of Momence's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by its status, and by the `type` a `400` has where its page
/// [lists](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_addtowaitlist)
/// what each means.
#[derive(Debug, Default, Clone, Copy)]
pub struct MomenceReader;

#[derive(Deserialize)]
struct Refusal {
	#[serde(rename = "type", default)]
	code: SmolStr,
	/// Text wherever it is documented.
	#[serde(default)]
	message: Json,
}

impl ReplyReader for MomenceReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		let Ok(refusal) = serde_json::from_slice::<Refusal>(body) else {
			return failure.xsome();
		};
		failure.kind = match refusal.code.as_str() {
			"err-member-not-found"
			| "err-member-not-assigned-to-host"
			| "err-session-not-found"
			| "err-session-not-provided-by-host" => ApiFailureKind::NotFound,
			"err-waitlist-full" | "err-member-already-on-waitlist" => {
				ApiFailureKind::Conflict
			}
			"err-waitlist-not-allowed"
			| "err-customer-age-prevents-from-action" => ApiFailureKind::Forbidden,
			_ => failure.kind,
		};
		failure.code = refusal.code;
		if let Some(message) = refusal.message.as_str()
			&& !message.is_empty()
		{
			failure.message = message.into();
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		MomenceReader
			.read(
				"ask",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// By the codes the free booking and the waitlist list.
	#[beet::test]
	fn reads_each_code() {
		for (code, kind) in [
			("err-member-not-found", ApiFailureKind::NotFound),
			("err-member-not-assigned-to-host", ApiFailureKind::NotFound),
			("err-session-not-found", ApiFailureKind::NotFound),
			("err-session-not-provided-by-host", ApiFailureKind::NotFound),
			("err-waitlist-full", ApiFailureKind::Conflict),
			("err-member-already-on-waitlist", ApiFailureKind::Conflict),
			("err-waitlist-not-allowed", ApiFailureKind::Forbidden),
			(
				"err-customer-age-prevents-from-action",
				ApiFailureKind::Forbidden,
			),
			(
				"err-missing-customer-date-of-birth",
				ApiFailureKind::Invalid,
			),
		] {
			let failure = read(
				400,
				&format!(r#"{{"type":"{code}","message":"it says why"}}"#),
			);
			failure.kind.xpect_eq(kind);
			failure.code.as_str().xpect_eq(code);
			failure.message.as_str().xpect_eq("it says why");
		}
	}

	/// No page documents any other refusal, so its status alone is gone by.
	#[beet::test]
	fn reads_by_status() {
		for (status, kind) in [
			(400, ApiFailureKind::Invalid),
			(401, ApiFailureKind::Unauthorized),
			(403, ApiFailureKind::Forbidden),
			(404, ApiFailureKind::NotFound),
			(429, ApiFailureKind::Throttled),
			(500, ApiFailureKind::Unavailable),
		] {
			for body in ["", "<html>", r#"{"message":["not", "text"]}"#] {
				let failure = read(status, body);
				failure.kind.xpect_eq(kind);
				failure.message.is_empty().xpect_false();
			}
		}
	}
}
