//! [`SheetKind`], what a cell holds as the contract's values.
use super::types::*;
use beet::prelude::*;

/// What a column holds.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SheetKind {
	/// Whatever each cell does, as of any column no type is given.
	Any {
		/// The type, where it is one unknown here, ie `PEOPLE_CHIP`.
		named: Option<SmolStr>,
	},
	Text,
	/// A number, however it is shown, its type saying how.
	Number {
		named: SmolStr,
	},
	Bool,
	Date,
	DateTime,
	Time,
	Choice(Vec<SmolStr>),
	/// Any of some, as one text.
	Choices(Vec<SmolStr>),
}

impl SheetKind {
	/// The day a serial number counts from
	/// ([Date and number formats](https://developers.google.com/workspace/sheets/api/guides/formats)).
	const FIRST_DAY: (i64, u32, u32) = (1899, 12, 30);
	const DAY: f64 = 86_400_000.0;
	/// The whole numbers a cell holds exactly.
	const EXACT: i64 = 1 << 53;

	/// By the `columnType` of a table's column.
	pub fn of(column: &TableColumn) -> Self {
		let choices = || {
			column
				.data_validation_rule
				.iter()
				.flat_map(|rule| &rule.condition.values)
				.map(|choice| choice.user_entered_value.clone())
				.collect::<Vec<_>>()
		};
		let is_many = column
			.data_validation_rule
			.as_ref()
			.is_some_and(|rule| rule.condition.allow_multiple_selections);
		match column.column_type.as_deref() {
			Some("TEXT") => Self::Text,
			Some(
				named @ ("DOUBLE" | "CURRENCY" | "PERCENT" | "RATINGS_CHIP"),
			) => Self::Number {
				named: named.into(),
			},
			Some("BOOLEAN") => Self::Bool,
			Some("DATE") => Self::Date,
			Some("DATE_TIME") => Self::DateTime,
			Some("TIME") => Self::Time,
			Some("DROPDOWN") if is_many => Self::Choices(choices()),
			Some("DROPDOWN") => Self::Choice(choices()),
			named => Self::Any {
				named: named
					.filter(|named| *named != "COLUMN_TYPE_UNSPECIFIED")
					.map(SmolStr::new),
			},
		}
	}

	pub fn schema(&self, name: &SmolStr) -> NamedFieldSchema {
		let text = || ValueSchema::String(default());
		let (schema, description) = match self {
			Self::Any { named } => (ValueSchema::Any, named.clone()),
			Self::Text => (text(), None),
			Self::Number { named } => {
				(ValueSchema::F64(default()), match named.as_str() {
					"DOUBLE" => None,
					"PERCENT" => Some("PERCENT, a whole being 1".into()),
					named => Some(named.into()),
				})
			}
			Self::Bool => (ValueSchema::Bool(default()), None),
			Self::Date => (text(), Some("a day, ie `2027-03-01`".into())),
			Self::DateTime => (
				text(),
				Some(
					"a time in the spreadsheet's zone, ie \
					 `2027-03-01T09:30:00`"
						.into(),
				),
			),
			Self::Time => (
				text(),
				Some("hours, minutes and seconds, ie `09:30:00`".into()),
			),
			Self::Choice(choices) => (
				ValueSchema::Enum(EnumSchema {
					variants: choices
						.iter()
						.map(|name| VariantSchema {
							name: name.clone(),
							payload: None,
						})
						.collect(),
					..default()
				}),
				None,
			),
			Self::Choices(choices) => (
				text(),
				Some(
					format!(
						"any of `{}`, with `, ` between them",
						choices.join("`, `")
					)
					.into(),
				),
			),
		};
		let mut field = NamedFieldSchema::new(name.clone(), schema).optional();
		field.description = description;
		field
	}

	/// What a cell comes to, `Null` where nothing is seen in it.
	pub fn read(&self, cell: &CellData) -> Value {
		match &cell.effective_value {
			None => Value::Null,
			Some(ExtendedValue::NumberValue(number)) => match self {
				Self::Date => Self::day(*number).to_string().into(),
				Self::DateTime => {
					let millis = (number * Self::DAY).round() as i64;
					let since = Self::first_day().timestamp().millis();
					Timestamp::from_millis(since + millis)
						.format_iso8601_secs()
						.trim_end_matches('Z')
						.into()
				}
				Self::Time => {
					let secs = (number * Self::DAY / 1_000.0).round() as i64;
					format!(
						"{:02}:{:02}:{:02}",
						secs / 3_600,
						secs / 60 % 60,
						secs % 60
					)
					.into()
				}
				_ => Self::number(*number),
			},
			Some(ExtendedValue::BoolValue(is_true)) => Value::Bool(*is_true),
			Some(ExtendedValue::StringValue(text)) if text.is_empty() => {
				Value::Null
			}
			Some(
				ExtendedValue::StringValue(text)
				| ExtendedValue::FormulaValue(text),
			) => Value::Str(text.clone()),
			// as a person sees it, ie `#REF!`
			Some(ExtendedValue::ErrorValue(_)) => {
				Value::Str(cell.formatted_value.clone())
			}
		}
	}

	/// What a cell is to be given, `None` where it is to be cleared. Text is
	/// given as text whatever it begins with, never as what a person types.
	pub fn write(
		&self,
		column: &str,
		value: &Value,
	) -> Result<Option<ExtendedValue>> {
		if matches!(value, Value::Null)
			|| value.as_str().is_ok_and(str::is_empty)
		{
			return None.xok();
		}
		let refuse = |wanted: &str| {
			bevyhow!("the column `{column}` holds {wanted}, not `{value}`")
		};
		let text = |wanted: &str| value.as_str().map_err(|_| refuse(wanted));
		match self {
			Self::Any { .. } => match value {
				Value::Str(text) => ExtendedValue::StringValue(text.clone()),
				Value::Bool(is_true) => ExtendedValue::BoolValue(*is_true),
				value => {
					ExtendedValue::NumberValue(Self::exact(value).ok_or_else(
						|| refuse("text, numbers it can count to and truths"),
					)?)
				}
			},
			Self::Text | Self::Choices(_) => {
				ExtendedValue::StringValue(text("text")?.into())
			}
			Self::Number { .. } => ExtendedValue::NumberValue(
				Self::exact(value).ok_or_else(|| refuse("numbers"))?,
			),
			Self::Bool => ExtendedValue::BoolValue(
				value.as_bool().map_err(|_| refuse("true and false"))?,
			),
			Self::Date => {
				let wanted = "days, ie `2027-03-01`";
				let day =
					Date::parse(text(wanted)?).map_err(|_| refuse(wanted))?;
				let serial = Self::first_day().days_until(day);
				ExtendedValue::NumberValue(serial as f64)
			}
			Self::DateTime => {
				let wanted =
					"times in the spreadsheet's zone, ie `2027-03-01T09:30:00`";
				let time = text(wanted)?;
				let time = Timestamp::parse_iso8601(&format!("{time}Z"))
					.ok_or_else(|| refuse(wanted))?;
				let since = Self::first_day().timestamp();
				ExtendedValue::NumberValue(
					(time.millis() - since.millis()) as f64 / Self::DAY,
				)
			}
			Self::Time => {
				let wanted = "hours, minutes and seconds, ie `09:30:00`";
				let parts = text(wanted)?
					.split(':')
					.map(|part| part.parse::<u32>().ok())
					.collect::<Option<Vec<_>>>();
				let Some(&[hours, minutes, secs]) = parts.as_deref() else {
					return Err(refuse(wanted));
				};
				if minutes > 59 || secs > 59 {
					return Err(refuse(wanted));
				}
				let secs =
					f64::from(hours) * 3_600.0 + f64::from(minutes * 60 + secs);
				ExtendedValue::NumberValue(secs * 1_000.0 / Self::DAY)
			}
			Self::Choice(choices) => {
				let wanted = format!("one of `{}`", choices.join("`, `"));
				let choice = text(&wanted)?;
				if !choices.iter().any(|known| known == choice) {
					return Err(refuse(&wanted));
				}
				ExtendedValue::StringValue(choice.into())
			}
		}
		.xsome()
		.xok()
	}

	/// A whole number as one.
	fn number(number: f64) -> Value {
		match number.fract() == 0.0 && number.abs() < Self::EXACT as f64 {
			true => Value::Int(number as i64),
			false => Value::Float(number),
		}
	}

	/// A number a cell holds as it is.
	fn exact(value: &Value) -> Option<f64> {
		let is_exact = match value {
			Value::Int(number) => number.unsigned_abs() <= Self::EXACT as u64,
			Value::Uint(number) => *number <= Self::EXACT as u64,
			Value::Float(number) => number.is_finite(),
			_ => false,
		};
		is_exact.then(|| value.as_f64().ok()).flatten()
	}

	fn day(serial: f64) -> Date {
		Self::first_day().add_days(serial.floor() as i64)
	}

	fn first_day() -> Date {
		let (year, month, day) = Self::FIRST_DAY;
		Date::from_civil(year, month, day).unwrap_or_default()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn cell(value: ExtendedValue) -> CellData {
		CellData {
			effective_value: Some(value),
			..default()
		}
	}

	/// The serials are those of the guide on date and number formats.
	#[beet::test]
	fn a_day_and_a_time_are_serials() {
		for (kind, text, serial) in [
			(SheetKind::Date, "1900-01-01", 2.0),
			(SheetKind::Date, "1900-02-01", 33.0),
			(SheetKind::DateTime, "1900-01-01T12:00:00", 2.5),
			(SheetKind::DateTime, "1900-02-01T15:00:00", 33.625),
			(SheetKind::Time, "09:30:00", 9.5 / 24.0),
			(SheetKind::Time, "30:00:10", 108_010.0 / 86_400.0),
		] {
			let value = Value::Str(text.into());
			kind.write("when", &value)
				.unwrap()
				.xpect_eq(Some(ExtendedValue::NumberValue(serial)));
			kind.read(&cell(ExtendedValue::NumberValue(serial)))
				.xpect_eq(value);
		}
		SheetKind::Date
			.write("when", &"tomorrow".into())
			.unwrap_err()
			.to_string()
			.xpect_contains("`when`");
		SheetKind::Time
			.write("when", &"09:75:00".into())
			.xpect_err();
	}

	#[beet::test]
	fn a_number_is_held_as_it_is_or_refused() {
		let any = SheetKind::Any { named: None };
		for value in [Value::Int(3), Value::Int(-7), Value::Float(2.5)] {
			let written = any.write("cups", &value).unwrap().unwrap();
			any.read(&cell(written)).xpect_eq(value);
		}
		any.write("cups", &Value::Int(i64::MAX)).xpect_err();
		any.write("cups", &Value::Float(f64::NAN)).xpect_err();
	}

	#[beet::test]
	fn a_choice_is_one_there_is() {
		let choice = SheetKind::Choice(vec!["Open".into(), "Done".into()]);
		choice.write("state", &"Done".into()).xpect_ok();
		choice
			.write("state", &"Gone".into())
			.unwrap_err()
			.to_string()
			.xpect_contains("`Open`, `Done`");
	}
}
