//! What a form asks and how each answer reads, by the
//! [fields](https://dev.wix.com/docs/api-reference/crm/forms/form-schemas/get-form)
//! of its schema.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireForm {
	pub id: SmolStr,
	pub name: Option<SmolStr>,
	/// In no order, `steps` saying where each is.
	#[serde(default)]
	form_fields: Vec<WireField>,
	#[serde(default)]
	steps: Vec<WireStep>,
	#[serde(default)]
	form_rules: Vec<WireRule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireField {
	id: SmolStr,
	#[serde(default)]
	hidden: bool,
	/// What a form's maker picked, ie `TEXT_AREA`.
	#[serde(default)]
	identifier: SmolStr,
	/// `None` for a heading, a picture or a button.
	input_options: Option<WireInput>,
}

/// A question. How it is shown is under a name of its type and one of its
/// component, ie `stringOptions.dropdownOptions`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireInput {
	target: SmolStr,
	#[serde(default)]
	required: bool,
	#[serde(default)]
	input_type: SmolStr,
	#[serde(flatten)]
	options: serde_json::Map<String, Json>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireStep {
	#[serde(default)]
	hidden: bool,
	layout: Option<WireLayout>,
}

/// The same fields as each width of screen has them.
#[derive(Debug, Clone, Deserialize)]
struct WireLayout {
	large: Option<WireBreakpoint>,
	medium: Option<WireBreakpoint>,
	small: Option<WireBreakpoint>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireBreakpoint {
	#[serde(default)]
	items: Vec<WirePlace>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePlace {
	field_id: Option<SmolStr>,
	#[serde(default)]
	row: i64,
	#[serde(default)]
	column: i64,
}

/// What changes a field by what was answered before it.
#[derive(Debug, Clone, Deserialize)]
struct WireRule {
	#[serde(default)]
	overrides: Vec<WireOverride>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOverride {
	/// Beside its kind, or within what it changes.
	field_id: Option<SmolStr>,
	field_options: Option<Box<WireOverride>>,
}

/// One question of a form.
pub(crate) struct FormQuestion {
	pub field: NamedFieldSchema,
	/// The label of each choice by the value a response holds for it.
	choices: Vec<(SmolStr, SmolStr)>,
}

impl WireOverride {
	fn is_of(&self, field: &str) -> bool {
		self.field_id.as_deref() == Some(field)
			|| self
				.field_options
				.as_ref()
				.is_some_and(|options| options.is_of(field))
	}
}

impl WireLayout {
	/// The fields of a step from the top, each row from its start.
	fn fields(&self) -> Vec<&SmolStr> {
		let mut places = [&self.large, &self.medium, &self.small]
			.into_iter()
			.flatten()
			.map(|breakpoint| breakpoint.items.iter().collect::<Vec<_>>())
			.find(|places| !places.is_empty())
			.unwrap_or_default();
		places.sort_by_key(|place| (place.row, place.column));
		places
			.into_iter()
			.filter_map(|place| place.field_id.as_ref())
			.collect()
	}
}

impl WireForm {
	/// Each question in the order asked, then any its layout does not place.
	pub fn questions(&self) -> Vec<FormQuestion> {
		let placed = self
			.steps
			.iter()
			.flat_map(|step| {
				step.layout
					.iter()
					.flat_map(WireLayout::fields)
					.map(|field| (field, step.hidden))
			})
			.collect::<Vec<_>>();
		let mut asked = self
			.form_fields
			.iter()
			.filter_map(|field| {
				let place = placed.iter().position(|(id, _)| **id == field.id);
				let is_hidden = field.hidden
					|| place.is_none_or(|place| placed[place].1)
					|| self.form_rules.iter().any(|rule| {
						rule.overrides
							.iter()
							.any(|change| change.is_of(&field.id))
					});
				let question = field
					.input_options
					.as_ref()?
					.question(&field.identifier, !is_hidden);
				Some((place.unwrap_or(usize::MAX), question))
			})
			.collect::<Vec<_>>();
		asked.sort_by_key(|(place, _)| *place);
		asked.into_iter().map(|(_, question)| question).collect()
	}

	pub fn definition(&self) -> Result<FormDefinition> {
		FormDefinition {
			id: FormId::parse(&self.id)?,
			schema: StructSchema {
				name: WireText::read(self.name.clone()),
				description: None,
				allow_additional: false,
				fields: self
					.questions()
					.into_iter()
					.map(|question| question.field)
					.collect(),
			},
		}
		.xok()
	}
}

impl WireInput {
	/// The one of `held` that says how, ie `dropdownOptions`.
	fn options_of(held: &serde_json::Map<String, Json>) -> Option<&Json> {
		held.iter()
			.find(|(name, value)| {
				name.ends_with("Options") && value.is_object()
			})
			.map(|(_, value)| value)
	}

	fn question(&self, identifier: &str, is_always: bool) -> FormQuestion {
		let kind = Self::options_of(&self.options).unwrap_or(&Json::Null);
		let shown = kind
			.as_object()
			.and_then(Self::options_of)
			.unwrap_or(&Json::Null);
		let choices = shown["options"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(|option| {
				let value = SmolStr::from(option["value"].as_str()?);
				let label =
					WireText::plain(&option["label"]).unwrap_or(value.clone());
				Some((value, label))
			})
			.collect::<Vec<_>>();
		let (schema, hint) = self.schema(identifier, kind, shown, &choices);
		let mut field = NamedFieldSchema::new(self.target.clone(), schema);
		field.required = self.required && is_always;
		field.label = WireText::plain(&shown["label"])
			.unwrap_or_else(|| self.target.clone())
			.xsome();
		field.description = [WireText::plain(&shown["description"]), hint]
			.into_iter()
			.flatten()
			.map(|text| text.to_string())
			.reduce(|text, hint| format!("{text} {hint}"))
			.map(SmolStr::from);
		FormQuestion { field, choices }
	}

	/// The schema of an answer, and what it does not say of one.
	fn schema(
		&self,
		identifier: &str,
		kind: &Json,
		shown: &Json,
		choices: &[(SmolStr, SmolStr)],
	) -> (ValueSchema, Option<SmolStr>) {
		let component = kind["componentType"].as_str().unwrap_or_default();
		let validation = &kind["validation"];
		// one of the labels, or any text where another may be typed
		let choice = || match shown["customOption"].is_object() {
			true => ValueSchema::String(default()),
			false => ValueSchema::Enum(EnumSchema {
				variants: choices
					.iter()
					.map(|(_, label)| VariantSchema {
						name: label.clone(),
						payload: None,
					})
					.collect(),
				..default()
			}),
		};
		let text = || ValueSchema::String(default());
		let other = || {
			let name = match component.is_empty() {
				true => self.input_type.as_str(),
				false => component,
			};
			(ValueSchema::Any, Some(format!("Wix's `{name}`.").into()))
		};
		match self.input_type.as_str() {
			"STRING" if !choices.is_empty() => (choice(), None),
			"STRING" => match (validation["format"].as_str(), component) {
				(Some("EMAIL"), _) => (
					ValueSchema::String(StringSchema {
						constraints: vec![StringConstraint::Email],
						..default()
					}),
					None,
				),
				(Some("DATE_TIME" | "DATE_OPTIONAL_TIME"), _)
				| (_, "DATE_TIME") => (
					text(),
					Some("A day and a time, ie `2027-03-01T14:30`.".into()),
				),
				(Some("DATE"), _) | (_, "DATE_INPUT" | "DATE_PICKER") => {
					(text(), Some("A day, ie `2027-03-01`.".into()))
				}
				(Some("TIME"), _) | (_, "TIME_INPUT") => {
					(text(), Some("A time, ie `14:30`.".into()))
				}
				_ => (
					ValueSchema::String(StringSchema {
						multiline: identifier == "TEXT_AREA",
						..default()
					}),
					None,
				),
			},
			"NUMBER" => {
				let min = validation["minimum"].as_f64().map(|value| {
					F64Constraint::Min(F64Min {
						value,
						behavior: default(),
					})
				});
				let max = validation["maximum"].as_f64().map(|value| {
					F64Constraint::Max(F64Max {
						value,
						behavior: default(),
					})
				});
				let constraints = min.into_iter().chain(max).collect();
				(ValueSchema::F64(F64Schema { constraints }), None)
			}
			"BOOLEAN" => (ValueSchema::Bool(default()), None),
			"ARRAY" if !choices.is_empty() => (
				ValueSchema::List(ListSchema {
					item: Box::new(choice()),
					unique: true,
					..default()
				}),
				None,
			),
			"WIX_FILE" => (FormFile::list_schema(), None),
			_ => other(),
		}
	}
}

impl FormQuestion {
	/// What was answered, `None` where nothing was. One that is not what the
	/// question asks for stays as it came.
	pub fn answer(&self, held: Json) -> Result<Option<Value>> {
		if Self::is_blank(&held) {
			return None.xok();
		}
		let text = |held: &Json| held.as_str().map(|text| self.label(text));
		match (&self.field.schema, &held) {
			(
				ValueSchema::String(_) | ValueSchema::Enum(_),
				Json::String(_),
			) => text(&held).map(Value::from),
			(ValueSchema::F64(_), Json::String(number)) => {
				number.trim().parse::<f64>().ok().map(Value::from)
			}
			(schema, held) if *schema == FormFile::list_schema() => {
				Self::files(held)
					.map(|files| FormFile::answer(&files))
					.transpose()?
			}
			(ValueSchema::List(_), Json::Array(items)) => items
				.iter()
				.map(text)
				.collect::<Option<Vec<_>>>()
				.map(|labels| Value::from_serde(&labels))
				.transpose()?,
			_ => None,
		}
		.map_or_else(|| Value::from_serde(&held), Ok)
		.map(Some)
	}

	/// An answer to no question the form still asks.
	pub fn unasked(held: Json) -> Result<Option<Value>> {
		match Self::is_blank(&held) {
			true => None.xok(),
			false => Value::from_serde(&held).map(Some),
		}
	}

	fn is_blank(held: &Json) -> bool {
		match held {
			Json::Null => true,
			Json::String(text) => text.is_empty(),
			Json::Array(items) => items.is_empty(),
			_ => false,
		}
	}

	/// What a choice was called where `value` is one.
	fn label(&self, value: &str) -> SmolStr {
		self.choices
			.iter()
			.find(|(choice, _)| choice == value)
			.map_or_else(|| value.into(), |(_, label)| label.clone())
	}

	/// The files of an answer, whose shape Wix does not document: each an
	/// address, or an object holding one. `None` where one is neither.
	fn files(held: &Json) -> Option<Vec<FormFile>> {
		let held = match held {
			Json::Array(files) => files.iter().collect::<Vec<_>>(),
			held => vec![held],
		};
		held.into_iter()
			.map(|file| {
				let name = ["displayName", "fileName", "name"]
					.iter()
					.find_map(|name| file[*name].as_str())
					.map(SmolStr::from);
				let url = file.as_str().or_else(|| file["url"].as_str())?;
				let url = Url::parse(url).ok().filter(Url::is_external)?;
				FormFile {
					source: FormFileSource::Url(url),
					name,
					media_type: None,
				}
				.xsome()
			})
			.collect()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// Its fields are kept in no order, and one is asked by a rule alone.
	#[beet::test]
	fn asks_in_order() {
		let field = |id: &str, required: bool| {
			json!({ "id": id, "inputOptions": {
				"target": id, "inputType": "STRING", "required": required,
				"stringOptions": {
					"componentType": "TEXT_INPUT",
					"validation": {},
					"textInputOptions": { "label": id },
				},
			} })
		};
		let place = |id: &str, row: i64, column: i64| json!({ "fieldId": id, "row": row, "column": column });
		let form = serde_json::from_value::<WireForm>(json!({
			"id": "form",
			"formFields": [
				field("unplaced", true), field("third", true),
				field("second", true), field("first", true),
				{ "id": "button", "displayOptions": {} },
			],
			"steps": [
				{ "layout": { "small": { "items": [
					place("second", 0, 6), place("button", 9, 0),
					place("first", 0, 0),
				] } } },
				{ "layout": { "large": { "items": [place("third", 0, 0)] } } },
			],
			"formRules": [{ "overrides": [{
				"entityType": "FIELD",
				"fieldOptions": { "fieldId": "second" },
			}] }],
		}))
		.unwrap();
		form.questions()
			.into_iter()
			.map(|question| {
				(question.field.key.to_string(), question.field.required)
			})
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("first".to_string(), true),
				("second".to_string(), false),
				("third".to_string(), true),
				("unplaced".to_string(), false),
			]);
	}

	/// A file is read however it is written, and what is none stays as it came.
	#[beet::test]
	fn reads_files() {
		let question = FormQuestion {
			field: NamedFieldSchema::new("plan", FormFile::list_schema()),
			choices: Vec::new(),
		};
		let url = "https://example.com/plan.pdf";
		for held in [
			json!(url),
			json!([url]),
			json!([{ "url": url, "fileId": "plan" }]),
		] {
			question.answer(held).unwrap().unwrap().as_list().xpect_ok();
		}
		question
			.answer(json!([{ "fileId": "plan" }]))
			.unwrap()
			.xpect_some();
		question.answer(json!([])).unwrap().xpect_none();
	}
}
