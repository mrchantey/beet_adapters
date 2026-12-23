//! [`XeroReader`], what a reply of Xero's means.
use beet::prelude::*;

/// Reads a refusal as Xero words one, by its body and headers before its
/// status.
#[derive(Debug, Default, Clone, Copy)]
pub struct XeroReader;

/// A refusal's body, whichever of its two shapes: a validation exception of
/// the accounting API, or the problem its gateway answers.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Refusal {
	error_number: Option<i64>,
	message: Option<String>,
	title: Option<String>,
	detail: Option<String>,
	elements: Vec<RefusedElement>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct RefusedElement {
	validation_errors: Vec<ValidationError>,
}

/// Why a document was refused, in prose alone.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub(crate) struct ValidationError {
	/// `Description` in the one example of the
	/// [requests page](https://developer.xero.com/documentation/api/accounting/requests-and-responses).
	#[serde(alias = "Description")]
	pub message: String,
}

impl ValidationError {
	/// Every message, on one line.
	pub fn join(errors: &[Self]) -> String {
		errors
			.iter()
			.map(|error| error.message.as_str())
			.collect::<Vec<_>>()
			.join(", ")
	}
}

impl Refusal {
	fn message(&self) -> String {
		let errors = self
			.elements
			.iter()
			.flat_map(|element| element.validation_errors.clone())
			.collect::<Vec<_>>();
		match errors.is_empty() {
			false => ValidationError::join(&errors),
			true => [&self.detail, &self.message, &self.title]
				.into_iter()
				.flatten()
				.find(|text| !text.is_empty())
				.cloned()
				.unwrap_or_default(),
		}
	}
}

impl XeroReader {
	/// What a `401` lacks: a scope says so in a header, spelled either way.
	fn unauthorized(headers: &HeaderMap) -> ApiFailureKind {
		let is_scope =
			headers.first_raw("www-authenticate").is_some_and(|value| {
				value.contains("insufficent_scope")
					|| value.contains("insufficient_scope")
			});
		match is_scope {
			true => ApiFailureKind::MissingScope,
			false => ApiFailureKind::Unauthorized,
		}
	}

	/// Which limit a `429` met: a minute's passes, and a day's does not. The
	/// day's [invoice emails](https://developer.xero.com/documentation/api/accounting/invoices#emailing-an-invoice)
	/// are named `invoice-email`.
	fn throttled(headers: &HeaderMap) -> ApiFailureKind {
		let is_day = headers
			.first_raw("x-rate-limit-problem")
			.map(str::to_lowercase)
			.is_some_and(|limit| {
				limit.contains("day") || limit == "invoice-email"
			}) || headers.first_raw("x-daylimit-remaining")
			== Some("0");
		match is_day {
			true => ApiFailureKind::QuotaSpent,
			false => ApiFailureKind::Throttled,
		}
	}
}

impl ReplyReader for XeroReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let mut failure = StatusReader.read(action, status, headers, body)?;
		failure.kind = match status.as_u16() {
			401 => Self::unauthorized(headers),
			429 => Self::throttled(headers),
			_ => failure.kind,
		};
		let refusal = serde_json::from_slice::<Refusal>(body);
		// a `503` says which in plain text, by the
		// [response codes](https://developer.xero.com/documentation/api/accounting/responsecodes)
		let is_text = refusal.is_err() && status.as_u16() == 503;
		let refusal = refusal.unwrap_or_default();
		failure.message = match is_text {
			true => String::from_utf8_lossy(body).trim().to_string(),
			false => refusal.message(),
		};
		failure.code = match refusal.error_number {
			Some(number) => number.to_string().into(),
			None => headers
				.first_raw("x-rate-limit-problem")
				.unwrap_or_default()
				.into(),
		};
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(
		status: u16,
		header: Option<(&str, &str)>,
		body: &str,
	) -> ApiFailure {
		let mut headers = HeaderMap::default();
		if let Some((name, value)) = header {
			headers.set_raw(name, value);
		}
		XeroReader
			.read(
				"get invoice",
				StatusCode::new(status),
				&headers,
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_scope_by_its_header() {
		read(401, None, "")
			.kind
			.xpect_eq(ApiFailureKind::Unauthorized);
		// as Xero spells it, and as it would be corrected
		for spelling in ["insufficent_scope", "insufficient_scope"] {
			read(401, Some(("www-authenticate", spelling)), "")
				.kind
				.xpect_eq(ApiFailureKind::MissingScope);
		}
	}

	#[beet::test]
	fn tells_a_day_from_a_minute() {
		read(429, Some(("x-rate-limit-problem", "minute")), "")
			.kind
			.xpect_eq(ApiFailureKind::Throttled);
		read(429, Some(("x-rate-limit-problem", "day")), "")
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
		read(429, Some(("x-daylimit-remaining", "0")), "")
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
		read(429, Some(("x-rate-limit-problem", "invoice-email")), "")
			.kind
			.xpect_eq(ApiFailureKind::QuotaSpent);
	}

	#[beet::test]
	fn quotes_a_plain_503() {
		read(503, None, "The Organisation is offline")
			.message
			.xpect_eq("The Organisation is offline");
	}

	#[beet::test]
	fn quotes_every_validation_error() {
		let failure = read(
			400,
			None,
			r#"{"ErrorNumber": 10, "Type": "ValidationException",
			"Message": "A validation exception occurred", "Elements": [
			{"ValidationErrors": [{"Message": "one"}, {"Description": "two"}]}]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("10");
		failure.message.xpect_eq("one, two");
	}
}
