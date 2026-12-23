//! [`AskedQuestion`], one thing a form asks in the contract's words.
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A question by the id its answers go by.
#[derive(Debug, Clone)]
pub(super) struct AskedQuestion {
	pub id: SmolStr,
	pub label: SmolStr,
	pub description: SmolStr,
	/// Whether no response is without it.
	pub is_required: bool,
	pub kind: QuestionKind,
}

#[derive(Debug, Clone)]
pub(super) enum QuestionKind {
	Text {
		paragraph: bool,
	},
	Email,
	Choice {
		/// None where another may be typed.
		options: Option<Vec<SmolStr>>,
		is_many: bool,
	},
	Number {
		low: i32,
		high: i32,
		/// What either end is called, empty where it is called nothing.
		ends: [SmolStr; 2],
	},
	Date {
		time: bool,
		year: bool,
	},
	Time,
	Duration,
	Files,
	/// One this has no word for.
	Other,
}

impl AskedQuestion {
	/// What a respondent's address is kept under, being no question's id, each
	/// of which is a hexadecimal number.
	pub const EMAIL: &'static str = "respondentEmail";

	/// All a form asks in the order it does, the respondent's address first
	/// where it is collected.
	///
	/// A page may be passed over for an answer given on another, or by a
	/// setting of its own that Google does not tell, so only the first page's
	/// are always asked.
	pub fn all(form: &GoogleForm) -> Vec<Self> {
		let mut asked = Vec::new();
		let collects =
			form.settings.email_collection_type.as_deref().is_some_and(
				|kind| matches!(kind, "VERIFIED" | "RESPONDER_INPUT"),
			);
		if collects {
			asked.push(Self {
				id: Self::EMAIL.into(),
				label: "Email".into(),
				description: default(),
				is_required: true,
				kind: QuestionKind::Email,
			});
		}
		let mut is_first_page = true;
		for item in &form.items {
			is_first_page &= item.page_break_item.is_none();
			// 1. one question, by the title of its item
			if let Some(QuestionItem { question }) = &item.question_item {
				asked.push(Self {
					id: question.question_id.clone(),
					label: item.title.clone(),
					description: item.description.clone(),
					is_required: question.required && is_first_page,
					kind: QuestionKind::of(question, None),
				});
			}
			// 2. a grid's, one for each row
			let Some(group) = &item.question_group_item else {
				continue;
			};
			let columns = group.grid.as_ref().map(|grid| &grid.columns);
			for question in &group.questions {
				let row = question
					.row_question
					.as_ref()
					.map_or_else(SmolStr::default, |row| row.title.clone());
				let label = [&item.title, &row]
					.into_iter()
					.filter(|text| !text.is_empty())
					.map(SmolStr::as_str)
					.collect::<Vec<_>>()
					.join(": ");
				asked.push(Self {
					id: question.question_id.clone(),
					label: label.into(),
					description: item.description.clone(),
					is_required: question.required && is_first_page,
					kind: QuestionKind::of(question, columns),
				});
			}
		}
		asked
	}

	pub fn field(&self) -> NamedFieldSchema {
		let mut field =
			NamedFieldSchema::new(self.id.clone(), self.kind.schema());
		field.required = self.is_required;
		field.label = (!self.label.is_empty()).then(|| self.label.clone());
		let description = [self.description.as_str(), &self.kind.hint()]
			.into_iter()
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(" ");
		field.description =
			(!description.is_empty()).then(|| description.into());
		field
	}
}

impl QuestionKind {
	/// `columns` are the choices of a grid, which each of its rows shares.
	fn of(question: &Question, columns: Option<&ChoiceQuestion>) -> Self {
		let choice = question.choice_question.as_ref().or(
			// a row holds no choices of its own
			columns.filter(|_| question.row_question.is_some()),
		);
		if let Some(choice) = choice {
			let has_other = choice.options.iter().any(|option| option.is_other);
			return Self::Choice {
				options: (!has_other).then(|| {
					choice
						.options
						.iter()
						.map(|option| option.value.clone())
						.collect()
				}),
				is_many: matches!(
					choice.kind.as_str(),
					"CHECKBOX" | "CHECK_BOX"
				),
			};
		}
		if let Some(text) = &question.text_question {
			return Self::Text {
				paragraph: text.paragraph,
			};
		}
		if let Some(scale) = &question.scale_question {
			return Self::Number {
				low: scale.low,
				high: scale.high,
				ends: [scale.low_label.clone(), scale.high_label.clone()],
			};
		}
		if let Some(rating) = &question.rating_question {
			return Self::Number {
				low: 1,
				high: rating.rating_scale_level,
				ends: default(),
			};
		}
		if let Some(date) = &question.date_question {
			return Self::Date {
				time: date.include_time,
				year: date.include_year,
			};
		}
		match &question.time_question {
			Some(time) if time.duration => Self::Duration,
			Some(_) => Self::Time,
			None if question.file_upload_question.is_some() => Self::Files,
			None => Self::Other,
		}
	}

	/// What its schema alone does not say of an answer.
	fn hint(&self) -> SmolStr {
		let hint = match self {
			Self::Number { low, high, ends } => {
				return [low, high]
					.into_iter()
					.zip(ends)
					.filter(|(_, called)| !called.is_empty())
					.map(|(end, called)| format!("{end} is `{called}`."))
					.collect::<Vec<_>>()
					.join(" ")
					.into();
			}
			Self::Date {
				time: false,
				year: true,
			} => "A day, ie `2027-03-01`.",
			Self::Date {
				time: true,
				year: true,
			} => "A day and a time, ie `2027-03-01T14:30:00`.",
			Self::Date {
				time: false,
				year: false,
			} => "A day of any year, ie `03-01`.",
			Self::Date {
				time: true,
				year: false,
			} => "A day of any year and a time, ie `03-01 14:30`.",
			Self::Time => "A time of day, ie `14:30:00`.",
			Self::Duration => "How long, ie `PT1H30M`.",
			Self::Other => "A question of a kind Google has added since.",
			_ => "",
		};
		SmolStr::new_static(hint)
	}

	fn schema(&self) -> ValueSchema {
		match self {
			Self::Text { paragraph } => ValueSchema::String(StringSchema {
				multiline: *paragraph,
				..default()
			}),
			Self::Email => ValueSchema::String(StringSchema {
				constraints: vec![StringConstraint::Email],
				..default()
			}),
			Self::Choice { options, is_many } => {
				let choice = match options {
					Some(options) => ValueSchema::Enum(EnumSchema {
						variants: options
							.iter()
							.map(|option| VariantSchema {
								name: option.clone(),
								payload: None,
							})
							.collect(),
						..default()
					}),
					None => ValueSchema::String(default()),
				};
				match is_many {
					true => ValueSchema::List(ListSchema {
						item: Box::new(choice),
						unique: true,
						..default()
					}),
					false => choice,
				}
			}
			Self::Number { low, high, .. } => ValueSchema::F64(F64Schema {
				constraints: vec![
					F64Constraint::Min(F64Min {
						value: f64::from(*low),
						behavior: default(),
					}),
					F64Constraint::Max(F64Max {
						value: f64::from(*high),
						behavior: default(),
					}),
				],
			}),
			Self::Date { .. } | Self::Time | Self::Duration => {
				ValueSchema::String(default())
			}
			Self::Files => FormFile::list_schema(),
			Self::Other => ValueSchema::Any,
		}
	}

	/// What was answered, by
	/// [`TextAnswer`](https://developers.google.com/workspace/forms/api/reference/rest/v1/forms.responses#TextAnswer),
	/// `None` where that is nothing. Without a kind the question is one no
	/// longer asked.
	pub fn read(
		kind: Option<&Self>,
		answer: GoogleAnswer,
	) -> Result<Option<Value>> {
		if let Some(files) = answer.file_upload_answers {
			let files = files
				.answers
				.into_iter()
				.map(|file| {
					FormFile {
						source: FormFileSource::Stored(FileId::parse(
							&file.file_id,
						)?),
						name: file.file_name,
						media_type: file.mime_type.map(|media_type| {
							MediaType::from_content_type(&media_type)
						}),
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()?;
			return FormFile::answer(&files)?.xsome().xok();
		}
		let mut texts = answer
			.text_answers
			.map(|answers| answers.answers)
			.unwrap_or_default()
			.into_iter()
			.map(|answer| answer.value)
			.collect::<Vec<_>>();
		let is_many = match kind {
			Some(Self::Choice { is_many, .. }) => *is_many,
			_ => texts.len() > 1,
		};
		if texts.is_empty() {
			return None.xok();
		}
		if is_many {
			return Value::List(texts.into_iter().map(Value::Str).collect())
				.xsome()
				.xok();
		}
		let text = texts.remove(0);
		kind.and_then(|kind| kind.parse(&text))
			.unwrap_or(Value::Str(text))
			.xsome()
			.xok()
	}

	/// None for what stays as Google has it, one that does not parse among
	/// them.
	fn parse(&self, text: &str) -> Option<Value> {
		match self {
			Self::Number { .. } => text.parse::<f64>().ok().map(Value::Float),
			Self::Date {
				time: true,
				year: true,
			} => {
				let (day, time) = text.split_once(' ')?;
				let [hours, minutes] = Self::clock(time)?;
				Value::Str(format!("{day}T{hours:02}:{minutes:02}:00").into())
					.xsome()
			}
			Self::Time => {
				let [hours, minutes] = Self::clock(text)?;
				Value::Str(format!("{hours:02}:{minutes:02}:00").into()).xsome()
			}
			Self::Duration => {
				let [hours, minutes] = Self::clock(text)?;
				Value::Str(format!("PT{hours}H{minutes}M").into()).xsome()
			}
			_ => None,
		}
	}

	/// `HH:MM`.
	fn clock(text: &str) -> Option<[u32; 2]> {
		let (hours, minutes) = text.split_once(':')?;
		[hours.parse().ok()?, minutes.parse().ok()?].xsome()
	}
}
