//! [`DeputyReader`], what a reply of Deputy's means.
use beet::prelude::*;

/// Reads a refusal as Deputy words one: by its status, and by a `success` of
/// `false`, which it may answer with a `200`.
#[derive(Debug, Default, Clone, Copy)]
pub struct DeputyReader;

/// A refusal's body, by
/// [its format](https://developer.deputy.com/docs/common-errors-supporting-your-customers)
/// and its [schema](https://developer.deputy.com/openapi/deputy-v2-api.json).
/// That of the first version of the API is not documented.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
	success: Option<bool>,
	error: Option<RefusedError>,
	data: Option<RefusedData>,
}

/// What it would not publish, by
/// [the reference](https://developer.deputy.com/reference/scheduleshiftv2controller_publish).
#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedData {
	validation: Option<RefusedShifts>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedShifts {
	errors: Vec<RefusedShift>,
	/// Whether they keep the shifts from being published.
	#[serde(rename = "isHardBlock")]
	is_hard_block: bool,
}

/// Its reason is not read, being about somebody: it may say what keeps them
/// away.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RefusedShift {
	employee_id: i64,
}

impl Refusal {
	/// Whether a publishing is blocked, which `success` is not documented to
	/// say.
	fn is_blocked(&self) -> bool {
		self.data
			.as_ref()
			.and_then(|data| data.validation.as_ref())
			.is_some_and(|validation| validation.is_hard_block)
	}

	/// Whose shifts were refused, `None` where none were.
	fn shifts(&self) -> Option<String> {
		let errors = &self.data.as_ref()?.validation.as_ref()?.errors;
		let people = errors
			.iter()
			.map(|error| error.employee_id.to_string())
			.collect::<Vec<_>>();
		(!people.is_empty()).then(|| {
			format!(
				"it refuses the shifts of employee {}, and its own schedule \
				 says why",
				people.join(", ")
			)
		})
	}
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedError {
	/// A status, as the format has it.
	code: u16,
	message: String,
	details: Vec<RefusedDetail>,
}

/// Its guide and its schema each spell these their own way.
#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedDetail {
	#[serde(alias = "badRequest")]
	bad_request: Option<RefusedFields>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedFields {
	#[serde(alias = "fieldViolations")]
	field_violations: Vec<RefusedField>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RefusedField {
	field: SmolStr,
	description: String,
}

impl ReplyReader for DeputyReader {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		let refusal =
			serde_json::from_slice::<Refusal>(body).unwrap_or_default();
		let failure = StatusReader.read(action, status, headers, body);
		if failure.is_none()
			&& refusal.success != Some(false)
			&& !refusal.is_blocked()
		{
			return None;
		}
		let shifts = refusal.shifts();
		let error = refusal.error.unwrap_or_default();
		// a refusal within a `200` holds the status it would have had
		let failure = failure
			.or_else(|| match error.code {
				0 => None,
				code => StatusReader.read(
					action,
					StatusCode::new(code),
					headers,
					body,
				),
			})
			.unwrap_or_else(|| ApiFailure::new(ApiFailureKind::Invalid, ""));
		let fields = error
			.details
			.into_iter()
			.filter_map(|detail| detail.bad_request)
			.flat_map(|detail| detail.field_violations)
			.collect::<Vec<_>>();
		let message = core::iter::once(error.message)
			.chain(fields.iter().map(|violation| {
				format!("{}: {}", violation.field, violation.description)
			}))
			.chain(shifts)
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(", ");
		ApiFailure {
			status: status.as_u16(),
			message: match message.is_empty() {
				true => failure.message,
				false => message,
			},
			field: fields
				.first()
				.map(|violation| violation.field.clone())
				.or(failure.field),
			..failure
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn read(status: u16, body: &str) -> Option<ApiFailure> {
		DeputyReader.read(
			"create shift",
			StatusCode::new(status),
			&HeaderMap::default(),
			body.as_bytes(),
		)
	}

	/// As its guide has it, and as its schema spells the same.
	#[beet::test]
	fn reads_a_refusal() {
		for (detail, fields) in [
			("bad_request", "field_violations"),
			("badRequest", "fieldViolations"),
		] {
			let body = format!(
				r#"{{"success": false, "error": {{"code": 400, "message": "Invalid request payload", "details": [{{"type": "BAD_REQUEST", "{detail}": {{"{fields}": [{{"field": "userData.firstName", "description": "A first name is required."}}]}}}}]}}}}"#
			);
			for status in [200, 400] {
				let failure = read(status, &body).unwrap();
				failure.kind.xpect_eq(ApiFailureKind::Invalid);
				failure.field.xpect_eq(Some("userData.firstName".into()));
				failure.message.xpect_eq(
					"Invalid request payload, userData.firstName: A first \
					 name is required.",
				);
			}
		}
	}

	/// Who is named, and what is said of them is not.
	#[beet::test]
	fn reads_shifts_refused() {
		for success in [false, true] {
			let body = format!(
				r#"{{"success": {success}, "data": {{"validation": {{"errors": [{{"reason": "On carer's leave", "employeeId": 12, "employeeName": "Bo"}}], "isHardBlock": true}}}}}}"#
			);
			let failure = read(200, &body).unwrap();
			failure.kind.xpect_eq(ApiFailureKind::Invalid);
			failure
				.message
				.xpect_contains("the shifts of employee 12")
				.xnot()
				.xpect_contains("leave");
		}
	}

	#[beet::test]
	fn reads_one_that_says_little() {
		read(200, r#"{"success": true, "data": []}"#).xpect_none();
		read(200, "[]").xpect_none();
		read(200, r#"{"success": false}"#)
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Invalid);
		read(200, r#"{"success": false, "error": {"code": 404}}"#)
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::NotFound);
		read(409, "")
			.unwrap()
			.kind
			.xpect_eq(ApiFailureKind::Conflict);
	}
}
