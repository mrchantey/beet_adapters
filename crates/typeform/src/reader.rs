//! [`TypeformReader`], what a reply of Typeform's means.
use beet::prelude::*;

/// Reads a refusal as Typeform words one, by
/// [its errors](https://www.typeform.com/developers/troubleshooting/).
#[derive(Debug, Default, Clone, Copy)]
pub struct TypeformReader;

/// A refusal's body.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: SmolStr,
	description: String,
	details: Vec<RefusedDetail>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedDetail {
	description: String,
	field: Option<SmolStr>,
}

impl ReplyReader for TypeformReader {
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
		let kind = match refusal.code.as_str() {
			// "the access token is incorrect", as a `403`
			"AUTHENTICATION_ERROR" | "INVALID_AUTHORIZATION" => {
				ApiFailureKind::Unauthorized
			}
			// a feature the plan leaves out, as a `402`
			"PAYMENT_REQUIRED" => ApiFailureKind::Forbidden,
			_ => failure.kind,
		};
		let message = core::iter::once(refusal.description)
			.chain(refusal.details.iter().map(|detail| match &detail.field {
				Some(field) => format!("{field}: {}", detail.description),
				None => detail.description.clone(),
			}))
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(", ");
		ApiFailure {
			kind,
			message,
			code: refusal.code,
			field: refusal
				.details
				.into_iter()
				.find_map(|detail| detail.field)
				.or(failure.field),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		TypeformReader
			.read(
				"get form",
				StatusCode::new(status),
				&HeaderMap::default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	#[beet::test]
	fn reads_a_refusal() {
		read(403, r#"{"code":"AUTHENTICATION_ERROR","description":"Authentication credentials not found on the Request Headers"}"#)
			.kind
			.xpect_eq(ApiFailureKind::Unauthorized);
		let failure = read(
			400,
			r#"{"code":"VALIDATION_ERROR","description":"Payload body provided contained errors","details":[{"code":"WRONG_TYPE","description":"should be integer","field":"page_size","in":"query"}]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.field.xpect_eq(Some("page_size".into()));
		failure
			.message
			.xpect_ends_with("page_size: should be integer");
		// a gateway's own page
		read(503, "<html>")
			.kind
			.xpect_eq(ApiFailureKind::Unavailable);
	}
}
