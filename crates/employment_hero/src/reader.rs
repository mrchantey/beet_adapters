//! [`EmploymentHeroReader`], what a reply of Employment Hero's means.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads a refusal by its status, whose body says why in no documented words.
#[derive(Debug, Default, Clone, Copy)]
pub struct EmploymentHeroReader;

/// A refusal's body, by
/// [the errors page](https://developer.employmenthero.com/api-references/introduction#errors),
/// which says no more of either than that they are objects.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	code: Json,
	error: Json,
	errors: Json,
}

impl Refusal {
	/// How much of a refusal is quoted, in characters.
	const MOST: usize = 300;

	/// Every text in `held`, in order, each once.
	fn texts(held: &Json, texts: &mut Vec<String>) {
		match held {
			Json::String(text) if !text.is_empty() && !texts.contains(text) => {
				texts.push(text.clone())
			}
			Json::Array(items) => {
				for item in items {
					Self::texts(item, texts);
				}
			}
			Json::Object(fields) => {
				for field in fields.values() {
					Self::texts(field, texts);
				}
			}
			_ => {}
		}
	}

	fn message(&self) -> String {
		let mut texts = Vec::new();
		Self::texts(&self.errors, &mut texts);
		Self::texts(&self.error, &mut texts);
		texts.join(", ").chars().take(Self::MOST).collect()
	}
}

impl ReplyReader for EmploymentHeroReader {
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
		failure.message = refusal.message();
		failure.code = match refusal.code {
			Json::String(code) => code.into(),
			Json::Number(code) => code.to_string().into(),
			_ => default(),
		};
		failure.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> ApiFailure {
		EmploymentHeroReader
			.read(
				"update shift",
				StatusCode::new(status),
				&default(),
				body.as_bytes(),
			)
			.unwrap()
	}

	/// Whatever shape the reasons take, each is quoted once.
	#[beet::test]
	fn quotes_every_reason() {
		let failure = read(
			422,
			r#"{"code": 422, "error": {"message": "Validation failed"},
			"errors": [{"field": "end_date_time", "messages": ["is too late"]},
			"Validation failed"]}"#,
		);
		failure.kind.xpect_eq(ApiFailureKind::Invalid);
		failure.code.xpect_eq("422");
		failure
			.message
			.xpect_eq("end_date_time, is too late, Validation failed");
		// no body, and one that is no JSON
		for body in ["", "<html>"] {
			read(403, body).kind.xpect_eq(ApiFailureKind::Forbidden);
			read(409, body).kind.xpect_eq(ApiFailureKind::Conflict);
		}
	}
}
