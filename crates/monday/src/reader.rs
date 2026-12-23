//! [`MondayReader`], what a reply of monday's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by its
/// [code](https://developer.monday.com/api-reference/docs/error-handling),
/// since most come as a `200`, and by its status where the code is none known.
#[derive(Debug, Default, Clone, Copy)]
pub struct MondayReader;

#[derive(Deserialize)]
struct Refusal {
	#[serde(default)]
	data: Json,
	#[serde(default)]
	errors: Vec<Json>,
}

impl Refusal {
	/// Whether nothing was answered beside the errors, a refusal of the whole
	/// having an empty list for its data.
	fn is_whole(&self) -> bool {
		match &self.data {
			Json::Null => true,
			Json::Array(items) => items.is_empty(),
			_ => false,
		}
	}
}

impl MondayReader {
	/// What `code` means, `None` for one not known.
	fn kind(code: &str) -> Option<ApiFailureKind> {
		match code {
			"Unauthorized" => ApiFailureKind::Unauthorized,
			"UserUnauthorizedException" | "USER_ACCESS_DENIED" => {
				ApiFailureKind::Forbidden
			}
			"missingRequiredPermissions" => ApiFailureKind::MissingScope,
			"ResourceNotFoundException" | "InvalidBoardIdException" => {
				ApiFailureKind::NotFound
			}
			"InvalidArgumentException"
			| "InvalidColumnIdException"
			| "InvalidUserIdException"
			| "ColumnValueException"
			| "CorrectedValueException"
			| "ItemNameTooLongException"
			| "ItemsLimitationException"
			| "RecordInvalidException"
			| "DATA_VALIDATIONS_ERROR" => ApiFailureKind::Invalid,
			// the calls of a day, where the others are of a minute
			"DAILY_LIMIT_EXCEEDED" => ApiFailureKind::QuotaSpent,
			"COMPLEXITY_BUDGET_EXHAUSTED"
			| "maxConcurrencyExceeded"
			| "Rate Limit Exceeded"
			| "IP_RATE_LIMIT_EXCEEDED" => ApiFailureKind::Throttled,
			// the last request under the same key is not done yet
			"API_TEMPORARILY_BLOCKED" | "IDEMPOTENCY_CONFLICT" => {
				ApiFailureKind::Unavailable
			}
			_ => return None,
		}
		.xsome()
	}

	/// When to ask again: as the header or the error says, and for the calls of
	/// a day at the midnight they are counted from.
	fn retry_at(
		kind: ApiFailureKind,
		headers: &HeaderMap,
		error: &Json,
	) -> Option<Timestamp> {
		if !matches!(
			kind,
			ApiFailureKind::Throttled
				| ApiFailureKind::QuotaSpent
				| ApiFailureKind::Unavailable
		) {
			return None;
		}
		ApiFailure::retry_after(headers)
			.or_else(|| {
				let wait = error["extensions"]["retry_in_seconds"].as_u64()?;
				(Timestamp::now() + Duration::from_secs(wait)).xsome()
			})
			.or_else(|| {
				(kind == ApiFailureKind::QuotaSpent)
					.then(|| Date::today().add_days(1).timestamp())
			})
	}

	/// What it says went wrong, and with which columns.
	fn message(error: &Json) -> Option<String> {
		// one refused before it was read is told as a string
		let message = error["message"].as_str().or(error.as_str())?;
		let within = error["extensions"]["error_data"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(|data| data["message"].as_str())
			.collect::<Vec<_>>();
		match within.is_empty() {
			true => message.to_string(),
			false => format!("{message}: {}", within.join(", ")),
		}
		.xsome()
	}
}

impl ReplyReader for MondayReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let by_status = StatusReader.read(action, status, headers, body);
		// 1. what is said, where anything is
		let error = serde_json::from_slice::<Refusal>(body)
			.ok()
			.filter(|refusal| by_status.is_some() || refusal.is_whole())
			.and_then(|refusal| refusal.errors.into_iter().next());
		let Some(error) = error else {
			return by_status;
		};
		// 2. by its code, then by the status beside that, then by the reply's
		let extensions = &error["extensions"];
		let code = extensions["code"].as_str().unwrap_or_default();
		let kind = Self::kind(code)
			.or_else(|| {
				let status = extensions["status_code"].as_u64()?;
				let status = StatusCode::new(u16::try_from(status).ok()?);
				StatusReader
					.read(action, status, headers, body)?
					.kind
					.xsome()
			})
			.or(by_status.map(|failure| failure.kind))
			.unwrap_or(ApiFailureKind::Unknown);
		// a locked resource is free again in a moment
		let kind = match status.as_u16() {
			423 => ApiFailureKind::Unavailable,
			_ => kind,
		};
		ApiFailure {
			status: status.as_u16(),
			code: code.into(),
			retry_at: Self::retry_at(kind, headers, &error),
			..ApiFailure::new(kind, Self::message(&error).unwrap_or_default())
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		MondayReader.read(
			"ReadTask",
			StatusCode::new(status),
			&default(),
			body.as_bytes(),
		)
	}

	/// The bodies are those of
	/// [error handling](https://developer.monday.com/api-reference/docs/error-handling)
	/// and
	/// [validation rules](https://developer.monday.com/api-reference/docs/validation-rules-guide).
	#[beet::test]
	fn reads_by_code() {
		let forbidden = read(
			200,
			r#"{"data": [], "errors": [{"message": "User unauthorized to perform action", "path": ["me"], "extensions": {"code": "UserUnauthorizedException", "error_data": {}, "status_code": 403}}], "account_id": 123456}"#,
		)
		.unwrap();
		forbidden.kind.xpect_eq(ApiFailureKind::Forbidden);
		forbidden
			.code
			.as_str()
			.xpect_eq("UserUnauthorizedException");
		forbidden
			.message
			.xpect_eq("User unauthorized to perform action");

		let invalid = read(
			422,
			r#"{"errors": [{"message": "data_validation_error", "extensions": {"code": "DATA_VALIDATIONS_ERROR", "status_code": 422, "error_data": [{"itemId": null, "columnIds": ["numeric_mm1pddwd"], "message": "'Amount' must be at least [5]"}]}}]}"#,
		)
		.unwrap();
		invalid.kind.xpect_eq(ApiFailureKind::Invalid);
		invalid
			.message
			.xpect_eq("data_validation_error: 'Amount' must be at least [5]");
	}

	/// What was answered beside an error is for the caller to weigh, each error
	/// being read alone, by its status where its code is not known.
	#[beet::test]
	fn leaves_what_was_answered() {
		read(
			200,
			r#"{"data": {"me": {"id": "4012689", "photo_thumb": null}}, "errors": [{"message": "Photo unavailable.", "extensions": {"code": "ASSET_UNAVAILABLE"}}]}"#,
		)
		.xpect_none();
		let read = |error: &str| {
			read(200, &format!(r#"{{"errors": [{error}]}}"#))
				.unwrap()
				.kind
		};
		read(r#"{"message": "Photo unavailable.", "extensions": {"code": "ASSET_UNAVAILABLE"}}"#)
			.xpect_eq(ApiFailureKind::Unknown);
		read(r#"{"message": "Gone", "extensions": {"code": "Other", "status_code": 404}}"#)
			.xpect_eq(ApiFailureKind::NotFound);
	}

	/// A limit says when to ask again, that of a day ending at midnight.
	#[beet::test]
	fn waits_for_a_limit() {
		let error = |code: &str| {
			format!(
				r#"{{"errors": [{{"message": "Too many", "extensions": {{"code": "{code}", "retry_in_seconds": 26}}}}]}}"#
			)
		};
		let throttled =
			read(429, &error("COMPLEXITY_BUDGET_EXHAUSTED")).unwrap();
		throttled.kind.xpect_eq(ApiFailureKind::Throttled);
		throttled.retry_at.xpect_some();
		let spent = read(
			429,
			r#"{"errors": [{"message": "Daily limit exceeded", "extensions": {"code": "DAILY_LIMIT_EXCEEDED"}}]}"#,
		)
		.unwrap();
		spent.kind.xpect_eq(ApiFailureKind::QuotaSpent);
		spent
			.retry_at
			.xpect_eq(Some(Date::today().add_days(1).timestamp()));
		// what must not be sent again at once
		read(409, &error("IDEMPOTENCY_CONFLICT"))
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
		read(423, &error("ResourceLocked"))
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}

	/// One that is no JSON is read by its status alone.
	#[beet::test]
	fn reads_by_status() {
		read(401, r#"{"errors": ["Not Authenticated"]}"#)
			.unwrap()
			.xtap(|failure| {
				failure.message.clone().xpect_eq("Not Authenticated");
			})
			.kind
			.xpect_eq(ApiFailureKind::Unauthorized);
		read(502, "<html>")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}
}
