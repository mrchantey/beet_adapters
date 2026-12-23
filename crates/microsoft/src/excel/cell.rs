//! [`BookCell`], what a cell holds as the contract's values.
use beet::prelude::*;
use serde_json::Value as Json;

/// Reads and writes a cell.
pub(super) struct BookCell;

impl BookCell {
	/// The first whole number a cell does not hold exactly, fifteen digits
	/// being its precision
	/// ([Floating-point arithmetic in Excel](https://learn.microsoft.com/en-us/office/troubleshoot/excel/floating-point-arithmetic-inaccurate-result)).
	const EXACT: f64 = 1e15;

	/// What a cell comes to, `Null` where nothing is seen in it. An error is as
	/// a person sees it, ie `#REF!`.
	pub fn read(cell: &Json) -> Value {
		match cell {
			Json::String(text) if !text.is_empty() => {
				Value::Str(text.as_str().into())
			}
			Json::Bool(is_true) => Value::Bool(*is_true),
			Json::Number(number) => {
				let number = number.as_f64().unwrap_or_default();
				match number.fract() == 0.0 && number.abs() < Self::EXACT {
					true => Value::Int(number as i64),
					false => Value::Float(number),
				}
			}
			_ => Value::Null,
		}
	}

	/// What to give a cell for it to hold `value`, an empty text clearing it.
	///
	/// ## Errors
	/// Errors where no cell holds such a value as it is.
	pub fn write(column: &str, value: &Value) -> Result<Json> {
		let refuse = || {
			bevyhow!(
				"the column `{column}` holds text, true and false and numbers \
				 of fifteen digits, not `{value}`"
			)
		};
		match value {
			Value::Null => Json::from(""),
			Value::Str(text) => Self::text(text).into(),
			Value::Bool(is_true) => (*is_true).into(),
			Value::Int(_) | Value::Uint(_) | Value::Float(_) => {
				let number = value.as_f64().map_err(|_| refuse())?;
				let is_whole = !matches!(value, Value::Float(_));
				if !number.is_finite()
					|| is_whole && number.abs() >= Self::EXACT
				{
					return Err(refuse());
				}
				match value {
					Value::Int(number) => (*number).into(),
					Value::Uint(number) => (*number).into(),
					_ => number.into(),
				}
			}
			_ => return Err(refuse()),
		}
		.xok()
	}

	/// Whether two numbers are one to the fifteen digits a cell is sure to keep.
	pub fn is_near(held: &Value, given: &Value) -> bool {
		let (Value::Float(held), Value::Float(given)) = (held, given) else {
			return false;
		};
		(held - given).abs() <= given.abs() * 1e-14
	}

	/// `text` so that it stays text, whatever Excel would else read in it: a
	/// formula, a number, a day.
	///
	/// An apostrophe before it says so, as where a person types one, and is no
	/// part of what the cell holds
	/// ([PrefixCharacter](https://learn.microsoft.com/en-us/office/vba/api/excel.range.prefixcharacter)).
	/// Plain words go without, since whoever edits the cell sees it.
	fn text(text: &str) -> String {
		let is_plain = text.starts_with(char::is_alphabetic)
			&& !text.contains(char::is_numeric)
			&& !["true", "false"]
				.iter()
				.any(|word| text.trim().eq_ignore_ascii_case(word));
		match is_plain || text.is_empty() {
			true => text.into(),
			false => format!("'{text}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn only_plain_words_go_as_they_are() {
		for text in ["Ann", "two\nlines", "Où est-ce ?", "a=b"] {
			BookCell::write("name", &text.into())
				.unwrap()
				.xpect_eq(json!(text));
		}
		for text in [
			"=1+1", "-2", "@here", "'quoted", "0012", "1e5", "TRUE", "true ",
			"Jan-15", " padded", "#N/A", "$",
		] {
			BookCell::write("name", &text.into())
				.unwrap()
				.xpect_eq(json!(format!("'{text}")));
		}
	}

	#[beet::test]
	fn a_number_is_held_as_it_is_or_refused() {
		for value in [
			Value::Int(3),
			Value::Int(-7),
			Value::Float(2.5),
			Value::Int(999_999_999_999_999),
		] {
			let cell = BookCell::write("cups", &value).unwrap();
			BookCell::read(&cell).xpect_eq(value);
		}
		for value in [Value::Int(1_000_000_000_000_000), Value::Float(f64::NAN)]
		{
			BookCell::write("cups", &value)
				.unwrap_err()
				.to_string()
				.xpect_contains("`cups`");
		}
	}
}
