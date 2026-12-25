//! [`PeerTubeReader`], a platform's refusals.
use beet::prelude::*;

/// Reads the problem document of
/// [Errors](https://docs.joinpeertube.org/api-rest-reference/api.html#errors).
///
/// It goes by the `code`, which PeerTube gives "for a growing number of cases",
/// or else by the one its `type` links to, then by the status.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PeerTubeReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Problem {
	code: Option<SmolStr>,
	/// `about:blank`, or a link ending `#does-not-respect-follow-constraints`.
	r#type: Option<String>,
	detail: Option<String>,
	title: Option<String>,
}

impl Problem {
	/// Its `code`, else the one the fragment of its `type` spells with `-`.
	fn code(&self) -> SmolStr {
		self.code.clone().unwrap_or_else(|| {
			self.r#type
				.as_deref()
				.and_then(|link| link.split_once('#'))
				.map(|(_, fragment)| fragment.replace('-', "_").into())
				.unwrap_or_default()
		})
	}
}

impl PeerTubeReader {
	/// The action whose [`INCOMPLETE`](Self::INCOMPLETE) is no refusal.
	pub const UPLOAD: &'static str = "upload video";
	/// What is answered while more of a video is expected, `308 resume
	/// incomplete`.
	pub const INCOMPLETE: u16 = 308;

	fn kind(status: u16, code: &str) -> Option<ApiFailureKind> {
		match (code, status) {
			// a wrong password is a `400`
			(
				"invalid_grant"
				| "invalid_client"
				| "invalid_token"
				| "unauthorized_request"
				| "missing_two_factor"
				| "invalid_two_factor"
				| "too_long_password",
				_,
			) => ApiFailureKind::Unauthorized,
			// the account's own, or the video's, which no other sign in mends
			(
				"account_blocked"
				| "email_not_verified"
				| "account_waiting_for_approval"
				| "account_approval_rejected"
				| "does_not_respect_follow_constraints"
				| "video_requires_password"
				| "incorrect_video_password",
				_,
			) => ApiFailureKind::Forbidden,
			("quota_reached", _) => ApiFailureKind::QuotaSpent,
			("max_file_size_reached", _) | (_, 413 | 415) => {
				ApiFailureKind::Invalid
			}
			(_, 408) => ApiFailureKind::Unavailable,
			_ => return None,
		}
		.xsome()
	}
}

impl ReplyReader for PeerTubeReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		if action == Self::UPLOAD && status.as_u16() == Self::INCOMPLETE {
			return None;
		}
		let failure = StatusReader.read(action, status, headers, body)?;
		let problem =
			serde_json::from_slice::<Problem>(body).unwrap_or_default();
		let code = problem.code();
		ApiFailure {
			kind: Self::kind(status.as_u16(), &code).unwrap_or(failure.kind),
			code,
			message: problem
				.detail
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

	fn read(action: &str, status: u16, body: &str) -> Option<ApiFailure> {
		PeerTubeReader.read(
			action,
			StatusCode::new(status),
			&HeaderMap::new(),
			body.as_bytes(),
		)
	}

	#[beet::test]
	fn a_refusal_is_told_by_its_code_then_its_status() {
		let kind = |status: u16, code: Option<&str>| {
			let mut body = json!({
				"type": "about:blank", "title": "No", "detail": "not this one",
				"status": status,
			});
			if let Some(code) = code {
				body["code"] = code.into();
			}
			let failure = read("get video", status, &body.to_string()).unwrap();
			failure.message.as_str().xpect_eq("not this one");
			failure.code.as_str().xpect_eq(code.unwrap_or_default());
			failure.kind
		};
		for (status, code, expected) in [
			(400, Some("invalid_grant"), ApiFailureKind::Unauthorized),
			(400, Some("invalid_client"), ApiFailureKind::Unauthorized),
			(401, Some("invalid_token"), ApiFailureKind::Unauthorized),
			(
				401,
				Some("missing_two_factor"),
				ApiFailureKind::Unauthorized,
			),
			(400, Some("account_blocked"), ApiFailureKind::Forbidden),
			(400, Some("email_not_verified"), ApiFailureKind::Forbidden),
			(
				401,
				Some("video_requires_password"),
				ApiFailureKind::Forbidden,
			),
			(413, Some("quota_reached"), ApiFailureKind::QuotaSpent),
			(413, Some("max_file_size_reached"), ApiFailureKind::Invalid),
			(400, None, ApiFailureKind::Invalid),
			(401, None, ApiFailureKind::Unauthorized),
			(403, None, ApiFailureKind::Forbidden),
			(404, None, ApiFailureKind::NotFound),
			(408, None, ApiFailureKind::Unavailable),
			(409, None, ApiFailureKind::Conflict),
			(413, None, ApiFailureKind::Invalid),
			(415, None, ApiFailureKind::Invalid),
			(422, None, ApiFailureKind::Invalid),
			(429, None, ApiFailureKind::Throttled),
			(503, None, ApiFailureKind::Unavailable),
			// one nobody documented goes by its status
			(404, Some("moved_house"), ApiFailureKind::NotFound),
		] {
			kind(status, code).xpect_eq(expected);
		}
	}

	/// A problem may name its case by its `type` alone, as the reference's own
	/// `403` does.
	#[beet::test]
	fn reads_a_code_from_the_type() {
		for (status, anchor, expected) in [
			(413, "quota-reached", ApiFailureKind::QuotaSpent),
			(400, "invalid-grant", ApiFailureKind::Unauthorized),
			(
				403,
				"does-not-respect-follow-constraints",
				ApiFailureKind::Forbidden,
			),
		] {
			let body = json!({
				"type": format!(
					"https://docs.joinpeertube.org/api-rest-reference/api.html#{anchor}"
				),
				"status": status,
			});
			let failure = read("get video", status, &body.to_string()).unwrap();
			failure.kind.xpect_eq(expected);
			failure.code.as_str().xpect_eq(anchor.replace('-', "_"));
		}
	}

	/// A `308` is progress for an upload alone, and a proxy's page is read by
	/// its status.
	#[beet::test]
	fn reads_what_is_no_problem_document() {
		read(PeerTubeReader::UPLOAD, 308, "").xpect_none();
		read("get video", 308, "").xpect_some();
		read("get video", 200, "{}").xpect_none();
		let failure = read("get video", 502, "<html>").unwrap();
		failure.kind.xpect_eq(ApiFailureKind::Unavailable);
	}
}
