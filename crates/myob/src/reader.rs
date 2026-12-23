//! [`MyobReader`], what a reply of MYOB's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal as MYOB words one, by
/// [its list of errors](https://developer.myob.com/apis/business/api-overview/error-messages/).
#[derive(Debug, Default, Clone, Copy)]
pub struct MyobReader;

/// What was wrong, alone as the documentation has it or in a list as
/// [MYOB's own SDK](https://github.com/MYOB-Technology/AccountRight_Live_API_.Net_SDK)
/// reads it.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Refusal {
	errors: Option<Vec<RefusedError>>,
	#[serde(flatten)]
	one: RefusedError,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct RefusedError {
	name: Option<SmolStr>,
	message: Option<String>,
	/// Where it is wrong, ie `Lines[0].Account`.
	additional_details: Option<SmolStr>,
	/// A number, a word, or the text `null`.
	error_code: Json,
}

impl RefusedError {
	/// By its number, else its name.
	fn code(&self) -> SmolStr {
		match &self.error_code {
			Json::String(code) if code != "null" => code.as_str().into(),
			Json::Number(code) => code.to_string().into(),
			_ => self.name.clone().unwrap_or_default(),
		}
	}
}

impl MyobReader {
	/// The refusal to delete an invoice something was paid of.
	pub(crate) const INVOICE_PAID: &'static str = "10001";
	/// The refusals of a day the books are closed on, in a period locked by its
	/// owner and in a year that is over.
	pub(crate) const CLOSED: [&'static str; 2] = ["25009", "25008"];

	/// Which of the three things a `403` is: a second's or a day's limit, or
	/// what the user or the key may not do.
	fn forbidden(refused: &RefusedError) -> ApiFailureKind {
		if refused.name.as_deref() != Some("RateLimitError") {
			return ApiFailureKind::Forbidden;
		}
		let is_day = refused
			.message
			.as_ref()
			.is_some_and(|message| message.contains("daily"));
		match is_day {
			true => ApiFailureKind::QuotaSpent,
			false => ApiFailureKind::Throttled,
		}
	}
}

impl ReplyReader for MyobReader {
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
		let refused = match refusal.errors {
			Some(errors) if !errors.is_empty() => errors,
			_ => vec![refusal.one],
		};
		failure.message = refused
			.iter()
			.filter_map(|refused| refused.message.as_deref())
			.collect::<Vec<_>>()
			.join(", ");
		if let Some(first) = refused.first() {
			failure.code = first.code();
			failure.field = first
				.additional_details
				.clone()
				.filter(|field| !field.is_empty());
			if status.as_u16() == 403 {
				failure.kind = Self::forbidden(first);
			}
		}
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		MyobReader
			.read(
				"get invoice",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// All three are a `403`, told apart by the documentation's own bodies.
	#[beet::test]
	fn tells_a_limit_from_a_refusal() {
		let limit = |which: &str| {
			format!(
				r#"{{"Name": "RateLimitError",
				"Message": "API key has exceeded the {which} rate limit",
				"AdditionalDetails": "Header: x-myobapi-key",
				"ErrorCode": "null", "Severity": "Error"}}"#
			)
		};
		read(403, &limit("per-second"))
			.kind
			.xpect_eq(ApiFailureKind::Throttled);
		let daily = read(403, &limit("daily"));
		daily.kind.xpect_eq(ApiFailureKind::QuotaSpent);
		daily.code.xpect_eq("RateLimitError");
		let denied = read(
			403,
			r#"{"Message": "You are not authorised to access this resource",
			"ErrorCode": "AccessDenied"}"#,
		);
		denied.kind.xpect_eq(ApiFailureKind::Forbidden);
		denied.code.xpect_eq("AccessDenied");
	}

	#[beet::test]
	fn reads_one_error_or_several() {
		let one = r#"{"Name": "Required", "Message": "Date is required",
			"AdditionalDetails": "Date", "ErrorCode": "100",
			"Severity": "Error"}"#;
		for body in [one.to_string(), format!(r#"{{"Errors": [{one}]}}"#)] {
			let failure = read(400, &body);
			failure.kind.xpect_eq(ApiFailureKind::Invalid);
			failure.code.xpect_eq("100");
			failure.message.xpect_eq("Date is required");
			failure.field.xpect_eq(Some("Date".into()));
		}
	}
}
