//! [`NotionReader`], what a reply of Notion's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by its
/// [code](https://developers.notion.com/reference/status-codes), and by its
/// status where the code is none known.
#[derive(Debug, Default, Clone, Copy)]
pub struct NotionReader;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: SmolStr,
	message: String,
	additional_data: Json,
}

impl NotionReader {
	/// What `code` means, `None` for one that says no more than its status.
	fn kind(code: &str, data: &Json) -> Option<ApiFailureKind> {
		match code {
			// no wait ends this one, by its request limits
			"rate_limited"
				if data["rate_limit_reason"]
					== "public_api_request_blocked" =>
			{
				ApiFailureKind::Forbidden
			}
			// nothing was done for one too many, whatever its status
			"rate_limited" | "service_overload" => ApiFailureKind::Throttled,
			"workspace_credits_exhausted" => ApiFailureKind::QuotaSpent,
			_ => return None,
		}
		.xsome()
	}
}

impl NotionReader {
	/// Whether `failure` is of a connection
	/// [blocked](https://developers.notion.com/reference/request-limits), and
	/// not of one that asked too often, whose code is the same.
	pub(crate) fn is_blocked(failure: &ApiFailure) -> bool {
		failure.code == "rate_limited"
			&& failure.kind == ApiFailureKind::Forbidden
	}
}

impl ReplyReader for NotionReader {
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
		let data = &refusal.additional_data;
		let kind = Self::kind(&refusal.code, data).unwrap_or(failure.kind);
		// a write may be saved and its answer not, which names what it made
		let message = match data["committed_resource_id"].as_str() {
			Some(made) => {
				format!("{} It was saved as `{made}`", refusal.message)
			}
			None => refusal.message,
		};
		ApiFailure {
			kind,
			code: refusal.code,
			message: match message.is_empty() {
				true => failure.message,
				false => message,
			},
			retry_at: matches!(
				kind,
				ApiFailureKind::Throttled | ApiFailureKind::Unavailable
			)
			.then(|| ApiFailure::retry_after(headers))
			.flatten(),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn read(status: u16, code: &str, data: Json) -> ApiFailure {
		let body = json!({
			"object": "error",
			"status": status,
			"code": code,
			"message": "As it says.",
			"additional_data": data,
		})
		.to_string();
		let mut headers = HeaderMap::new();
		headers.set_raw("retry-after", "3");
		NotionReader
			.read("act", StatusCode::new(status), &headers, body.as_bytes())
			.unwrap()
	}

	#[beet::test]
	fn reads_by_code() {
		for (status, code, data, kind) in [
			(400, "validation_error", json!({}), ApiFailureKind::Invalid),
			(404, "object_not_found", json!({}), ApiFailureKind::NotFound),
			(429, "rate_limited", json!({}), ApiFailureKind::Throttled),
			(
				529,
				"service_overload",
				json!({}),
				ApiFailureKind::Throttled,
			),
			(
				503,
				"service_unavailable",
				json!({}),
				ApiFailureKind::Unavailable,
			),
			(
				429,
				"rate_limited",
				json!({ "rate_limit_reason": "public_api_request_blocked" }),
				ApiFailureKind::Forbidden,
			),
		] {
			let failure = read(status, code, data);
			let waits = matches!(
				kind,
				ApiFailureKind::Throttled | ApiFailureKind::Unavailable
			);
			(failure.kind, failure.retry_at.is_some()).xpect_eq((kind, waits));
		}
	}

	/// A write that was saved says as what.
	#[beet::test]
	fn names_what_was_saved() {
		let made = "59833787-2cf9-4fdf-8782-e53db20768a5";
		read(
			503,
			"service_unavailable",
			json!({
				"committed_resource_id": made,
			}),
		)
		.message
		.xpect_eq(format!("As it says. It was saved as `{made}`"));
	}
}
