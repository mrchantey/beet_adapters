//! [`AirtableField`], a column and what a cell of it holds as the contract's
//! values, by
//! [Airtable's types](https://airtable.com/developers/web/api/field-model).
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AirtableField {
	pub id: SmolStr,
	pub name: SmolStr,
	pub kind: FieldKind,
	/// Airtable's word for its type, ie `phoneNumber`.
	word: SmolStr,
	/// More of what a cell holds than its kind says.
	note: Option<SmolStr>,
	/// Whether a person may write in it, one worked out being nobody's to.
	pub writable: bool,
}

/// What a column holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FieldKind {
	Text,
	Number,
	Bool,
	Day,
	Instant,
	Choice(Vec<SmolStr>),
	Choices(Vec<SmolStr>),
	/// The ids of rows of another table.
	Links,
	/// A person, a file or anything else, in Airtable's own words.
	Other,
}

impl FieldKind {
	fn of(word: &str, options: &Json) -> Self {
		let choices = || {
			options["choices"]
				.as_array()
				.into_iter()
				.flatten()
				.filter_map(|choice| choice["name"].as_str())
				.map(SmolStr::new)
				.collect::<Vec<_>>()
		};
		match word {
			"singleLineText" | "multilineText" | "richText" | "email"
			| "url" | "phoneNumber" => Self::Text,
			"number" | "percent" | "currency" | "rating" | "duration"
			| "autoNumber" | "count" => Self::Number,
			"checkbox" => Self::Bool,
			"date" => Self::Day,
			"dateTime" => Self::Instant,
			// an instant, or a day where its result says so
			"createdTime" => match options["result"]["type"].as_str() {
				Some("date") => Self::Day,
				_ => Self::Instant,
			},
			"singleSelect" | "externalSyncSource" => Self::Choice(choices()),
			"multipleSelects" => Self::Choices(choices()),
			"multipleRecordLinks" => Self::Links,
			// what it comes to, one never saved coming to nothing
			"formula" | "rollup" | "lastModifiedTime" => {
				let result = &options["result"];
				match result["type"].as_str() {
					Some(word) => Self::of(word, &result["options"]),
					None => Self::Other,
				}
			}
			_ => Self::Other,
		}
	}
}

impl AirtableField {
	/// The types Airtable works out for itself.
	const COMPUTED: [&'static str; 14] = [
		"aiText",
		"autoNumber",
		"button",
		"count",
		"createdBy",
		"createdTime",
		"externalSyncSource",
		"formula",
		"lastModifiedBy",
		"lastModifiedTime",
		"lookup",
		"manualSort",
		"multipleLookupValues",
		"rollup",
	];
	/// The types an
	/// [upsert](https://airtable.com/developers/web/api/update-multiple-records)
	/// finds a row by.
	const MERGES: [&'static str; 6] = [
		"date",
		"multilineText",
		"multipleSelects",
		"number",
		"singleLineText",
		"singleSelect",
	];

	pub fn new(field: &WireField) -> Self {
		let options = &field.options;
		let note = match field.kind.as_str() {
			"percent" => Some("a whole being 1".into()),
			"currency" => options["symbol"]
				.as_str()
				.map(|symbol| format!("in {symbol}").into()),
			"duration" => Some("in seconds".into()),
			"rating" => options["max"]
				.as_u64()
				.map(|most| format!("of {most}").into()),
			"multipleRecordLinks" => options["linkedTableId"]
				.as_str()
				.map(|table| format!("the ids of rows of `{table}`").into()),
			_ => None,
		};
		Self {
			id: field.id.clone(),
			name: field.name.clone(),
			kind: FieldKind::of(&field.kind, options),
			word: field.kind.clone(),
			note,
			writable: !Self::COMPUTED.contains(&field.kind.as_str()),
		}
	}

	pub fn merges(&self) -> bool { Self::MERGES.contains(&self.word.as_str()) }

	pub fn column(&self) -> SharedColumn {
		let text = || ValueSchema::String(default());
		let choice = |choices: &[SmolStr]| {
			ValueSchema::Enum(EnumSchema {
				variants: choices
					.iter()
					.map(|name| VariantSchema {
						name: name.clone(),
						payload: None,
					})
					.collect(),
				..default()
			})
		};
		let list = |item| {
			ValueSchema::List(ListSchema {
				item: Box::new(item),
				min_items: None,
				max_items: None,
				unique: true,
			})
		};
		let described = || match &self.note {
			Some(note) => format!("{}, {note}", self.word).into(),
			None => self.word.clone(),
		};
		let (schema, description) = match &self.kind {
			FieldKind::Text => (text(), Some(described())),
			FieldKind::Number => {
				(ValueSchema::F64(default()), Some(described()))
			}
			FieldKind::Bool => (ValueSchema::Bool(default()), None),
			FieldKind::Day => (text(), Some("a day, ie `2027-03-01`".into())),
			FieldKind::Instant => (
				text(),
				Some("an instant, ie `2027-03-01T09:30:00.000Z`".into()),
			),
			FieldKind::Choice(choices) => (choice(choices), None),
			FieldKind::Choices(choices) => (list(choice(choices)), None),
			FieldKind::Links => (list(text()), Some(described())),
			FieldKind::Other => (ValueSchema::Any, Some(described())),
		};
		let mut schema =
			NamedFieldSchema::new(self.name.clone(), schema).optional();
		schema.description = description;
		SharedColumn {
			schema,
			writable: self.writable,
		}
	}

	/// What a cell comes to, which Airtable leaves out where there is nothing
	/// in it. An unticked box is left out too, and is false. A formula that
	/// fails comes to an object saying so, which no column but
	/// [`FieldKind::Other`] holds.
	pub fn read(&self, cell: Option<&Value>) -> Value {
		match (cell, &self.kind) {
			(None | Some(Value::Null), FieldKind::Bool) => Value::Bool(false),
			(None, _) => Value::Null,
			(Some(cell), FieldKind::Other) => cell.clone(),
			(Some(cell), _) if Self::is_failure(cell) => Value::Null,
			(Some(cell), _) => cell.clone(),
		}
	}

	/// Whether a cell is `{"error": "#ERROR!"}` or `{"specialValue": "NaN"}`,
	/// as [Airtable's client](https://pypi.org/project/pyairtable/3.5.1/)
	/// tells them.
	fn is_failure(cell: &Value) -> bool {
		cell.as_map().is_ok_and(|map| {
			map.len() == 1
				&& (map.contains("error") || map.contains("specialValue"))
		})
	}

	/// What a cell is to be given, `Null` clearing it. What its column does not
	/// hold is refused here, before the rows beside it are written.
	pub fn write(&self, value: &Value) -> Result<Value> {
		if !self.writable {
			return Err(SharedTablesError::NotWritable {
				column: self.name.clone(),
			}
			.into());
		}
		if value.is_null() || value.as_str().is_ok_and(str::is_empty) {
			return Value::Null.xok();
		}
		let refuse = |wanted: &str| {
			bevyhow!("the column `{}` holds {wanted}, not `{value}`", self.name)
		};
		let one_of = |choices: &[SmolStr], value: &Value| {
			value.as_str().is_ok_and(|value| {
				choices.iter().any(|choice| choice.as_str() == value)
			})
		};
		let is_list = |is: &dyn Fn(&Value) -> bool| {
			value.as_list().is_ok_and(|items| items.iter().all(is))
		};
		let (holds, wanted) = match &self.kind {
			FieldKind::Text => (value.as_str().is_ok(), "text".to_string()),
			FieldKind::Number => (
				matches!(value, Value::Int(_) | Value::Uint(_))
					|| matches!(value, Value::Float(number)
						if number.is_finite()),
				"numbers".into(),
			),
			FieldKind::Bool => {
				(value.as_bool().is_ok(), "true and false".into())
			}
			FieldKind::Day => (
				value.as_str().is_ok_and(|day| Date::parse(day).is_ok()),
				"days, ie `2027-03-01`".into(),
			),
			FieldKind::Instant => (
				value
					.as_str()
					.is_ok_and(|time| Timestamp::parse_rfc3339(time).is_some()),
				"instants, ie `2027-03-01T09:30:00Z`".into(),
			),
			FieldKind::Choice(choices) => (
				one_of(choices, value),
				format!("one of `{}`", choices.join("`, `")),
			),
			FieldKind::Choices(choices) => (
				is_list(&|item| one_of(choices, item)),
				format!("a list of any of `{}`", choices.join("`, `")),
			),
			FieldKind::Links => (
				is_list(&|item| {
					item.as_str()
						.is_ok_and(|id| WireId::is_of(WireId::RECORD, id))
				}),
				"a list of the ids of rows".into(),
			),
			FieldKind::Other => (true, String::new()),
		};
		match holds {
			true => value.clone().xok(),
			false => Err(refuse(&wanted)),
		}
	}

	/// A [formula](https://support.airtable.com/docs/formula-field-reference)
	/// true of every row holding `value` here, and perhaps of others. `None`
	/// where no formula is known to be.
	pub fn formula(&self, value: &Value) -> Option<String> {
		// nothing says how a brace in a name is written
		if self.name.contains(['{', '}']) || self.word == "richText" {
			return None;
		}
		let value = match (&self.kind, value) {
			(FieldKind::Text | FieldKind::Choice(_), Value::Str(text)) => {
				// nor how a new line in text is
				if text.is_empty() || text.contains(char::is_control) {
					return None;
				}
				let text = text.replace('\\', r"\\").replace('"', r#"\""#);
				format!("\"{text}\"")
			}
			(FieldKind::Number, value) => value.as_f64().ok()?.to_string(),
			_ => return None,
		};
		format!("{{{}}}={value}", self.name).xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn field(word: &str, options: Json) -> AirtableField {
		AirtableField::new(&WireField {
			id: "fld1".into(),
			name: "State".into(),
			kind: word.into(),
			options,
		})
	}

	#[beet::test]
	fn a_type_is_a_schema() {
		let choices = json!({ "choices": [{ "id": "sel1", "name": "Open" }] });
		let schema = |word: &str, options: &Json| {
			field(word, options.clone()).column().schema.schema
		};
		matches!(schema("singleSelect", &choices), ValueSchema::Enum(_))
			.xpect_true();
		matches!(schema("multipleSelects", &choices), ValueSchema::List(_))
			.xpect_true();
		schema("multipleAttachments", &Json::Null).xpect_eq(ValueSchema::Any);
		// one Airtable adds tomorrow is written as it is asked to be
		field("hologram", Json::Null).writable.xpect_true();
		// a formula holds what it comes to
		let formula = field(
			"formula",
			json!({ "result": { "type": "number", "options": {} } }),
		);
		formula.kind.xpect_eq(FieldKind::Number);
		formula.writable.xpect_false();
	}

	#[beet::test]
	fn a_time_of_creation_may_be_a_day() {
		let kind = |result: &str| {
			field("createdTime", json!({ "result": { "type": result } })).kind
		};
		kind("date").xpect_eq(FieldKind::Day);
		kind("dateTime").xpect_eq(FieldKind::Instant);
	}

	#[beet::test]
	fn a_failed_formula_is_nothing() {
		let number = field(
			"formula",
			json!({ "result": { "type": "number", "options": {} } }),
		);
		for (key, word) in [("error", "#ERROR!"), ("specialValue", "NaN")] {
			let cell = Value::Map(Map::new([(key, word)]));
			number.read(Some(&cell)).xpect_eq(Value::Null);
		}
		number.read(Some(&Value::Int(7))).xpect_eq(Value::Int(7));
	}

	#[beet::test]
	fn refuses_what_a_column_does_not_hold() {
		let choices = json!({ "choices": [{ "id": "sel1", "name": "Open" }] });
		for (word, good, bad) in [
			("singleLineText", Value::from("7"), Value::Int(7)),
			("number", Value::Float(7.5), "7.5".into()),
			("checkbox", Value::Bool(true), "true".into()),
			("date", "2027-03-01".into(), "tomorrow".into()),
			("dateTime", "2027-03-01T09:30:00Z".into(), "09:30".into()),
			("singleSelect", "Open".into(), "open".into()),
			(
				"multipleSelects",
				Value::List(vec!["Open".into()]),
				"Open".into(),
			),
			(
				"multipleRecordLinks",
				Value::List(vec!["recA1".into()]),
				Value::List(vec!["Ann".into()]),
			),
		] {
			let field = field(word, choices.clone());
			field.write(&good).unwrap().xpect_eq(good);
			field.write(&bad).xpect_err();
			field.write(&Value::Null).unwrap().xpect_eq(Value::Null);
		}
	}

	#[beet::test]
	fn looks_for_a_value_by_formula() {
		let text = field("singleLineText", Json::Null);
		let formula = |value: &str| text.formula(&value.into());
		formula(r#"a "b" \c"#)
			.xpect_eq(Some(r#"{State}="a \"b\" \\c""#.into()));
		formula("two\nlines").xpect_none();
		field("number", Json::Null)
			.formula(&Value::Float(2.5))
			.xpect_eq(Some("{State}=2.5".into()));
		field("date", Json::Null)
			.formula(&"2027-03-01".into())
			.xpect_none();
	}
}
