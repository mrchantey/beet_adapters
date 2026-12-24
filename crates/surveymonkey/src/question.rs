//! What a survey asks, in the contract's words, by
//! [its question types](https://github.com/SurveyMonkey/public_api_docs/blob/main/includes/_questions.md).
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A survey, which its answers are read by, each naming only ids.
pub(crate) struct AskedSurvey {
	pub wire: WireSurvey,
	pub parts: Vec<AskedPart>,
}

/// One answer a question asks for, a question of rows or of columns asking for
/// several.
#[derive(Clone)]
pub(crate) struct AskedPart {
	pub key: SmolStr,
	/// The question it is of.
	pub question: SmolStr,
	/// The row and the column an answer to it names, empty where it has none.
	pub row: SmolStr,
	pub col: SmolStr,
	/// The box it is typed in, for a comment beside the choices.
	pub comment: SmolStr,
	pub kind: AskedKind,
	label: String,
	description: String,
	/// What may be picked.
	pub choices: Vec<WireOption>,
	/// What each row says, which a ranking is answered with.
	pub rows: Vec<WireOption>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AskedKind {
	Text {
		is_long: bool,
	},
	Email,
	Number {
		min: Option<f64>,
		max: Option<f64>,
	},
	Moment(AskedMoment),
	Files,
	/// `is_open` where another may be typed.
	Choice {
		is_open: bool,
	},
	Choices {
		is_open: bool,
	},
	/// Pictures alone, each worth a number.
	Rating,
	/// The rows in the order they were put in.
	Ranking,
	/// One this has no word for.
	Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AskedMoment {
	Day { is_day_first: bool },
	DayTime { is_day_first: bool },
	Time,
}

impl AskedSurvey {
	pub fn new(wire: WireSurvey) -> Self {
		let parts = wire
			.pages
			.iter()
			.flat_map(|page| &page.questions)
			.filter(|question| question.visible)
			.flat_map(WireQuestion::parts)
			.collect();
		Self { wire, parts }
	}

	/// What the variable `name` is kept under, no question's id holding a
	/// letter.
	pub fn variable_key(name: &str) -> SmolStr {
		format!("variable:{name}").into()
	}

	/// Each question in the order asked, then the variables.
	///
	/// None is said to be required, since a survey may skip any and the API
	/// tells of no such logic.
	pub fn definition(&self, id: FormId) -> FormDefinition {
		let variables =
			self.wire.custom_variables.iter().map(|(name, label)| {
				let mut field = NamedFieldSchema::new(
					Self::variable_key(name),
					ValueSchema::String(default()),
				);
				field.required = false;
				field.label = match label.is_empty() {
					true => name.clone(),
					false => label.clone(),
				}
				.xsome();
				field.description = Some(
					"Not asked, but carried by the survey's address.".into(),
				);
				field
			});
		FormDefinition {
			id,
			schema: StructSchema {
				name: (!self.wire.title.is_empty())
					.then(|| self.wire.title.as_str().into()),
				description: None,
				allow_additional: false,
				fields: self
					.parts
					.iter()
					.map(AskedPart::field)
					.chain(variables)
					.collect(),
			},
		}
	}
}

impl WireOption {
	/// What a person reads of it, or its id for a picture that goes without.
	pub fn label(&self) -> SmolStr {
		[&self.text, &self.description, &self.id]
			.into_iter()
			.find(|text| !text.trim().is_empty())
			.cloned()
			.unwrap_or_default()
	}

	/// The kind of contact detail, as a person would write it.
	fn detail(&self) -> SmolStr {
		match (self.text.is_empty(), self.r#type.as_str()) {
			(false, _) => self.text.clone(),
			(_, "address2") => "Address 2".into(),
			(_, "zip") => "ZIP or postal code".into(),
			(_, kind) => {
				let mut letters = kind.chars();
				letters
					.next()
					.into_iter()
					.flat_map(char::to_uppercase)
					.chain(letters)
					.collect::<String>()
					.into()
			}
		}
	}
}

impl WireQuestion {
	/// The box for another answer, and whether it is a comment beside the
	/// choices rather than one of them.
	pub fn boxes(&self) -> impl Iterator<Item = (&WireOption, bool)> {
		let is_matrix = self.family == "matrix";
		self.answers.other.iter().map(move |other| {
			(other, !other.is_answer_choice.unwrap_or(!is_matrix))
		})
	}

	/// Each answer it asks for.
	fn parts(&self) -> Vec<AskedPart> {
		let display = &self.display_options;
		let is_open = self
			.boxes()
			.any(|(other, is_comment)| other.visible && !is_comment);
		let blank = AskedPart {
			key: self.id.clone(),
			question: self.id.clone(),
			row: default(),
			col: default(),
			comment: default(),
			kind: AskedKind::Other,
			label: self.heading(),
			description: default(),
			choices: self.answers.choices.clone(),
			rows: self.answers.rows.clone(),
		};
		let one = |kind| {
			vec![AskedPart {
				kind,
				..blank.clone()
			}]
		};
		// a contact's parts are made as choices
		let lines = match self.family == "demographic"
			&& self.answers.rows.is_empty()
		{
			true => &self.answers.choices,
			false => &self.answers.rows,
		};
		let rows = |kind: &dyn Fn(&WireOption) -> AskedKind| {
			lines
				.iter()
				.filter(|row| row.visible)
				.map(|row| AskedPart {
					key: format!("{}:{}", self.id, row.id).into(),
					row: row.id.clone(),
					kind: kind(row),
					..blank.beside(&row.detail())
				})
				.collect::<Vec<_>>()
		};
		// 1. what the question asks
		let mut parts = match (self.family.as_str(), self.subtype.as_str()) {
			// words and pictures, answered by nobody
			("presentation", _) => Vec::new(),
			("open_ended", _) if display.display_type == "file_upload" => {
				one(AskedKind::Files)
			}
			("open_ended", _) if display.display_type == "slider" => {
				vec![AskedPart {
					kind: self.number(),
					description: Self::ends(
						&self.validation.min,
						&display.left_label,
						&self.validation.max,
						&display.right_label,
					),
					..blank.clone()
				}]
			}
			("open_ended", "multi") => rows(&|_| self.typed(false)),
			("open_ended", "numerical") => rows(&|_| self.number()),
			("open_ended", subtype) => one(self.typed(subtype == "essay")),
			("demographic", _) => rows(&|row| match row.r#type.as_str() {
				"email" | "email_address" => AskedKind::Email,
				_ => AskedKind::Text { is_long: false },
			}),
			("datetime", subtype) => {
				let is_day_first = self.validation.r#type == "date_intl";
				rows(&|_| {
					AskedKind::Moment(match subtype {
						"date_only" => AskedMoment::Day { is_day_first },
						"time_only" => AskedMoment::Time,
						_ => AskedMoment::DayTime { is_day_first },
					})
				})
			}
			("single_choice", _) => one(AskedKind::Choice { is_open }),
			("multiple_choice", _) => one(AskedKind::Choices { is_open }),
			("matrix", "ranking") => one(AskedKind::Ranking),
			("matrix", "rating") if self.is_wordless() => {
				rows(&|_| AskedKind::Rating)
			}
			("matrix", "rating") => rows(&|_| AskedKind::Choice { is_open })
				.into_iter()
				.map(|part| AskedPart {
					description: self.worth(),
					..part
				})
				.collect(),
			("matrix", "single") => rows(&|_| AskedKind::Choice { is_open }),
			("matrix", "multi") => rows(&|_| AskedKind::Choices { is_open }),
			("matrix", "menu") => rows(&|_| AskedKind::Choice { is_open })
				.into_iter()
				.flat_map(|row| self.menus(row))
				.collect(),
			_ => one(AskedKind::Other),
		};
		// 2. a comment beside it
		parts.extend(
			self.boxes()
				.filter(|(other, is_comment)| other.visible && *is_comment)
				.map(|(other, _)| AskedPart {
					key: format!("{}:{}", self.id, other.id).into(),
					comment: other.id.clone(),
					kind: AskedKind::Text { is_long: true },
					choices: default(),
					..blank.beside(match other.text.is_empty() {
						true => "Comment",
						false => &other.text,
					})
				}),
		);
		// 3. in SurveyMonkey's words where there is none here
		for part in &mut parts {
			if part.kind == AskedKind::Other {
				part.description = format!(
					"SurveyMonkey's `{}`, `{}`.",
					self.family, self.subtype
				);
			}
		}
		parts
	}

	/// Each wording a question may be asked in, which only its respondents
	/// chose between.
	fn heading(&self) -> String {
		self.headings
			.iter()
			.map(|heading| heading.heading.as_str())
			.filter(|heading| !heading.is_empty())
			.collect::<Vec<_>>()
			.join(" / ")
	}

	/// One part of a row for each column, whose choices are its own.
	fn menus<'a>(
		&'a self,
		row: AskedPart,
	) -> impl Iterator<Item = AskedPart> + 'a {
		self.answers
			.cols
			.iter()
			.filter(|col| col.visible)
			.map(move |col| AskedPart {
				key: format!("{}:{}", row.key, col.id).into(),
				col: col.id.clone(),
				choices: col.choices.clone(),
				..row.beside(&col.text)
			})
	}

	/// Whether its choices are stars or the like, with no words to them.
	fn is_wordless(&self) -> bool {
		let choices = &self.answers.choices;
		!choices.is_empty()
			&& choices
				.iter()
				.filter(|choice| !choice.is_na)
				.all(|choice| choice.text.trim().is_empty())
	}

	/// What each choice of a rating counts for.
	fn worth(&self) -> String {
		let worth = self
			.answers
			.choices
			.iter()
			.filter(|choice| choice.visible && !choice.is_na)
			.filter_map(|choice| {
				format!("`{}` is {}", choice.label(), choice.weight?).xsome()
			})
			.collect::<Vec<_>>()
			.join(", ");
		match worth.is_empty() {
			true => worth,
			false => format!("{worth}."),
		}
	}

	/// What a box takes, by what it is checked for.
	fn typed(&self, is_long: bool) -> AskedKind {
		match self.validation.r#type.as_str() {
			"integer" | "decimal" => self.number(),
			"email" => AskedKind::Email,
			"date_us" => AskedKind::Moment(AskedMoment::Day {
				is_day_first: false,
			}),
			"date_intl" => {
				AskedKind::Moment(AskedMoment::Day { is_day_first: true })
			}
			_ => AskedKind::Text { is_long },
		}
	}

	fn number(&self) -> AskedKind {
		AskedKind::Number {
			min: self.validation.min.parse().ok(),
			max: self.validation.max.parse().ok(),
		}
	}

	/// What each end of a slider is called.
	fn ends(min: &str, left: &str, max: &str, right: &str) -> String {
		[(min, "The least", left), (max, "The most", right)]
			.into_iter()
			.filter(|(_, _, label)| !label.is_empty())
			.map(|(end, unsaid, label)| {
				let end = if end.is_empty() { unsaid } else { end };
				format!("{end} is `{label}`.")
			})
			.collect::<Vec<_>>()
			.join(" ")
	}
}

impl AskedPart {
	/// This with `text` after its own words.
	fn beside(&self, text: &str) -> Self {
		let label = [self.label.as_str(), text]
			.into_iter()
			.filter(|text| !text.trim().is_empty())
			.collect::<Vec<_>>()
			.join(": ");
		Self {
			label,
			..self.clone()
		}
	}

	fn field(&self) -> NamedFieldSchema {
		let mut field = NamedFieldSchema::new(self.key.clone(), self.schema());
		field.required = false;
		field.label =
			(!self.label.is_empty()).then(|| self.label.as_str().into());
		let hint = match self.kind {
			AskedKind::Moment(AskedMoment::Day { .. }) => {
				"A day, ie `2027-03-01`."
			}
			AskedKind::Moment(AskedMoment::DayTime { .. }) => {
				"A day and a time in no zone, ie `2027-03-01T14:30`."
			}
			AskedKind::Moment(AskedMoment::Time) => "A time, ie `14:30`.",
			AskedKind::Ranking => "The first is the one put first.",
			_ => "",
		};
		field.description = [self.description.as_str(), hint]
			.into_iter()
			.find(|text| !text.is_empty())
			.map(SmolStr::new);
		field
	}

	fn schema(&self) -> ValueSchema {
		let list = |item| {
			ValueSchema::List(ListSchema {
				item: Box::new(item),
				unique: true,
				..default()
			})
		};
		match self.kind {
			AskedKind::Text { is_long } => ValueSchema::String(StringSchema {
				multiline: is_long,
				..default()
			}),
			AskedKind::Email => ValueSchema::String(StringSchema {
				constraints: vec![StringConstraint::Email],
				..default()
			}),
			AskedKind::Moment(_) => ValueSchema::String(default()),
			AskedKind::Number { min, max } => Self::number(min, max),
			AskedKind::Rating => {
				let weights = || {
					self.choices
						.iter()
						.filter(|choice| !choice.is_na)
						.filter_map(|choice| choice.weight)
				};
				Self::number(
					weights().reduce(f64::min),
					weights().reduce(f64::max),
				)
			}
			AskedKind::Files => FormFile::list_schema(),
			AskedKind::Choice { is_open } => self.choice_schema(is_open),
			AskedKind::Choices { is_open } => list(self.choice_schema(is_open)),
			// its choices are places, and its rows what is put in them
			AskedKind::Ranking => list(ValueSchema::String(default())),
			AskedKind::Other => ValueSchema::Any,
		}
	}

	/// One of the labels, or any text where another may be typed.
	fn choice_schema(&self, is_open: bool) -> ValueSchema {
		if is_open {
			return ValueSchema::String(default());
		}
		ValueSchema::Enum(EnumSchema {
			variants: self
				.choices
				.iter()
				.filter(|choice| choice.visible)
				.map(|choice| VariantSchema {
					name: choice.label(),
					payload: None,
				})
				.collect(),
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
}

#[cfg(test)]
mod test {
	use super::*;

	/// By [how one is made](https://api.surveymonkey.com/v3/docs#api-endpoints--formatting-question-types).
	#[beet::test]
	fn asks_each_part_of_a_contact() {
		let parts = serde_json::from_value::<WireQuestion>(serde_json::json!({
			"id": "31", "family": "demographic", "subtype": "email",
			"headings": [{ "heading": "Email address" }],
			"answers": { "choices": [{
				"id": "3101", "type": "email_address", "visible": true,
				"text": "Please provide your email address",
			}]},
		}))
		.unwrap()
		.parts();
		parts.len().xpect_eq(1);
		parts[0].key.as_str().xpect_eq("31:3101");
		parts[0].kind.xpect_eq(AskedKind::Email);
	}
}
