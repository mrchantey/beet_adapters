//! What a form asks, in the contract's words, by
//! [the properties](https://www.jotform.com/developers/api/properties/) of each
//! kind of question.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A form as its settings and its questions say.
pub(crate) struct AskedForm {
	pub properties: WireProperties,
	pub questions: WireKeyed<WireQuestion>,
}

/// One part of a question, or all of one that has none.
struct AskedPart {
	id: SmolStr,
	label: SmolStr,
	/// Whether a question that has to be answered has to have this.
	is_needed: bool,
	schema: ValueSchema,
}

impl AskedForm {
	/// Each question in the order asked, one of several parts being one for
	/// each.
	pub fn definition(self, id: FormId) -> FormDefinition {
		// one that a condition may hide or skip is not always asked, and which
		// those are is said only of the whole form
		let is_always = !self.properties.may_pass_over();
		let mut questions = self.questions.0.into_iter().collect::<Vec<_>>();
		questions.sort_by_key(|(_, question)| question.order());
		let fields = questions
			.iter()
			.filter(|(_, question)| question.is_asked())
			.flat_map(|(id, question)| {
				let is_required = is_always && question.is("required");
				question.parts(id).into_iter().map(move |part| {
					let mut field = NamedFieldSchema::new(part.id, part.schema);
					field.required = is_required && part.is_needed;
					field.label =
						Some(part.label).filter(|label| !label.is_empty());
					field.description = question.description();
					field
				})
			})
			.collect();
		FormDefinition {
			id,
			schema: StructSchema {
				name: Some(self.properties.title)
					.filter(|title| !title.is_empty()),
				description: None,
				allow_additional: false,
				fields,
			},
		}
	}
}

impl WireQuestion {
	fn kind(&self) -> SmolStr {
		let kind = self.get("type");
		kind.strip_prefix("control_").unwrap_or(&kind).into()
	}

	/// Whether it takes an answer, a heading, a picture and a button being
	/// questions too.
	fn is_asked(&self) -> bool {
		!matches!(
			self.kind().as_str(),
			"head"
				| "subhead" | "text"
				| "image" | "pagebreak"
				| "collapse" | "divider"
				| "button" | "captcha"
		)
	}

	fn parts(&self, id: &SmolStr) -> Vec<AskedPart> {
		let title = self.get("text");
		let part = |part: &str, usual: &str, is_needed, schema| {
			let label = self.sublabel(part);
			let label = match label.is_empty() {
				true => usual,
				false => label.as_str(),
			};
			AskedPart {
				id: WireAnswer::part_id(id, part),
				label: format!("{title}: {label}").into(),
				is_needed,
				schema,
			}
		};
		let text = || ValueSchema::String(default());
		match self.kind().as_str() {
			"fullname" => [
				("prefix", "Prefix", self.is("prefix")),
				("first", "First Name", true),
				("middle", "Middle Name", self.is("middle")),
				("last", "Last Name", true),
				("suffix", "Suffix", self.is("suffix")),
			]
			.into_iter()
			.filter(|(_, _, is_asked)| *is_asked)
			.map(|(name, usual, _)| {
				let is_needed = matches!(name, "first" | "last");
				part(name, usual, is_needed, text())
			})
			.collect(),
			"address" => {
				let asked = self.list("subfields");
				[
					("st1", "addr_line1", "Street Address"),
					("st2", "addr_line2", "Street Address Line 2"),
					("city", "city", "City"),
					("state", "state", "State"),
					("zip", "postal", "Postal Code"),
					("country", "country", "Country"),
				]
				.into_iter()
				.filter(|(name, ..)| {
					asked.is_empty() || asked.iter().any(|asked| asked == name)
				})
				// which of them are needed is not told
				.map(|(_, name, usual)| part(name, usual, false, text()))
				.collect()
			}
			"matrix" => self
				.list("mrows")
				.iter()
				.map(|row| part(row, row, true, self.cells()))
				.collect(),
			_ => vec![AskedPart {
				id: id.clone(),
				label: title,
				is_needed: true,
				schema: self.schema(),
			}],
		}
	}

	fn schema(&self) -> ValueSchema {
		let number = |name: &str| self.get(name).parse::<f64>().ok();
		match self.kind().as_str() {
			"textarea" => ValueSchema::String(StringSchema {
				multiline: true,
				..default()
			}),
			"textbox" | "autocomp" | "hidden" | "autoincrement" | "phone"
			| "datetime" | "birthdate" | "time" => ValueSchema::String(default()),
			"email" => ValueSchema::String(StringSchema {
				constraints: vec![StringConstraint::Email],
				..default()
			}),
			"dropdown" | "radio" => self.choice(),
			"checkbox" => Self::several(self.choice()),
			"number" | "spinner" => {
				Self::number(number("minValue"), number("maxValue"))
			}
			// both five unless they say
			"rating" => Self::number(Some(1.), number("stars").or(Some(5.))),
			"scale" => {
				Self::number(Some(1.), number("scaleAmount").or(Some(5.)))
			}
			"slider" => Self::number(None, number("maxValue")),
			"fileupload" => FormFile::list_schema(),
			_ => ValueSchema::Any,
		}
	}

	/// What a row of a table takes, one of the columns, several, or a cell for
	/// each.
	fn cells(&self) -> ValueSchema {
		match self.get("inputType").as_str() {
			"" | "Radio Button" => Self::one_of(&self.list("mcolumns")),
			"Check Box" => Self::several(Self::one_of(&self.list("mcolumns"))),
			"Text Box" | "Drop Down" => ValueSchema::List(ListSchema {
				item: Box::new(ValueSchema::String(default())),
				..default()
			}),
			_ => ValueSchema::Any,
		}
	}

	/// One of the options, or any text where another may be typed or they are a
	/// collection of Jotform's own, ie its countries.
	fn choice(&self) -> ValueSchema {
		let special = self.get("special");
		let is_special = !matches!(special.as_str(), "" | "None");
		match self.is("allowOther") || is_special {
			true => ValueSchema::String(default()),
			false => Self::one_of(&self.list("options")),
		}
	}

	fn one_of(options: &[SmolStr]) -> ValueSchema {
		if options.is_empty() {
			return ValueSchema::String(default());
		}
		ValueSchema::Enum(EnumSchema {
			variants: options
				.iter()
				.map(|option| VariantSchema {
					name: option.clone(),
					payload: None,
				})
				.collect(),
			..default()
		})
	}

	fn several(item: ValueSchema) -> ValueSchema {
		ValueSchema::List(ListSchema {
			item: Box::new(item),
			unique: true,
			..default()
		})
	}

	fn number(min: Option<f64>, max: Option<f64>) -> ValueSchema {
		let min = min.map(|value| {
			F64Constraint::Min(F64Min {
				value,
				behavior: default(),
			})
		});
		let max = max.map(|value| {
			F64Constraint::Max(F64Max {
				value,
				behavior: default(),
			})
		});
		ValueSchema::F64(F64Schema {
			constraints: min.into_iter().chain(max).collect(),
		})
	}

	/// The question's own words, and what its schema does not say of an
	/// answer.
	fn description(&self) -> Option<SmolStr> {
		let end = |place: &str, name: &str| {
			let label = self.get(name);
			(!label.is_empty()).then(|| format!("{place} is `{label}`."))
		};
		let hint = match self.kind().as_str() {
			"datetime" if self.get("allowTime") != "No" => {
				"A day and its time, ie `2027-03-01T14:30`.".to_string()
			}
			"datetime" | "birthdate" => "A day, ie `2027-03-01`.".into(),
			"time" if self.is("range") => {
				"Two times of day, ie `09:00/17:30`.".into()
			}
			"time" => "A time of day, ie `14:30`.".into(),
			"scale" => {
				let most = self.get("scaleAmount");
				let most = if most.is_empty() { "5" } else { &most };
				[end("1", "fromText"), end(most, "toText")]
					.into_iter()
					.flatten()
					.collect::<Vec<_>>()
					.join(" ")
			}
			"matrix"
				if matches!(
					self.get("inputType").as_str(),
					"Text Box" | "Drop Down"
				) =>
			{
				format!(
					"One for each of `{}`, empty where none was given.",
					self.list("mcolumns").join("`, `")
				)
			}
			kind if self.schema() == ValueSchema::Any && kind != "matrix" => {
				format!("Jotform's `{}`.", self.get("type"))
			}
			_ => String::new(),
		};
		let description = [self.get("description"), hint.into()]
			.iter()
			.map(SmolStr::as_str)
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(" ");
		(!description.is_empty()).then(|| description.into())
	}
}
