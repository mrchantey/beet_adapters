//! What a form asks, in the contract's words.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl WireForm {
	/// What the hidden field `name` is kept under, no question's id holding a
	/// `:`.
	pub fn hidden_id(name: &str) -> SmolStr { format!("hidden:{name}").into() }

	/// Each question in the order asked, those of a group and the rows of a
	/// matrix in its place, then the hidden fields.
	pub fn definition(&self) -> Result<FormDefinition> {
		let mut asked = AskedFields {
			// a form may begin elsewhere by what its address carries
			is_always: !self.jumps().any(|logic| logic.r#type == "hidden"),
			form: self,
			fields: Vec::new(),
		};
		for field in &self.fields {
			asked.ask(field, None);
		}
		let hidden = self.hidden.iter().flatten().map(|name| {
			let mut field = NamedFieldSchema::new(
				Self::hidden_id(name),
				ValueSchema::String(default()),
			);
			field.required = false;
			field.label = Some(name.clone());
			field.description =
				Some("Not asked, but carried by the form's address.".into());
			field
		});
		FormDefinition {
			id: FormId::parse(&self.id)?,
			schema: StructSchema {
				name: (!self.title.is_empty())
					.then(|| self.title.as_str().into()),
				description: None,
				allow_additional: false,
				fields: asked.fields.into_iter().chain(hidden).collect(),
			},
		}
		.xok()
	}

	/// The [logic](https://www.typeform.com/developers/create/logic-jumps/)
	/// that may pass over a question.
	fn jumps(&self) -> impl Iterator<Item = &WireLogic> {
		self.logic.iter().flatten().filter(|logic| {
			logic.actions.iter().any(|action| action.action == "jump")
		})
	}
}

/// The questions so far.
struct AskedFields<'a> {
	form: &'a WireForm,
	/// Whether every response has come this far, none having had a jump to
	/// take.
	is_always: bool,
	fields: Vec<NamedFieldSchema>,
}

impl AskedFields<'_> {
	/// Add `field`, or each within it, one of a compound question being told
	/// by both labels.
	fn ask(&mut self, field: &WireField, compound: Option<&WireField>) {
		if !field.properties.fields.is_empty() {
			// a group is a heading over questions of their own
			let compound = (field.r#type != "group").then_some(field);
			for nested in &field.properties.fields {
				self.ask(nested, compound);
			}
		} else if field.r#type != "statement" && field.r#type != "group" {
			let is_required = [Some(field), compound]
				.into_iter()
				.flatten()
				.any(|field| field.validations.required);
			let label = [compound, Some(field)]
				.into_iter()
				.flatten()
				.map(|field| field.title.as_str())
				.filter(|title| !title.is_empty())
				.collect::<Vec<_>>()
				.join(": ");
			let mut asked =
				NamedFieldSchema::new(field.id.clone(), field.schema());
			asked.required = is_required && self.is_always;
			asked.label = (!label.is_empty()).then(|| label.into());
			asked.description = field.description();
			self.fields.push(asked);
		}
		self.is_always &=
			!self.form.jumps().any(|logic| logic.r#ref == field.r#ref);
	}
}

impl WireField {
	/// Both ends of a scale, by
	/// [its properties](https://www.typeform.com/developers/create/reference/create-form/).
	fn ends(&self) -> Option<[f64; 2]> {
		let steps = f64::from(self.properties.steps?);
		match (self.r#type.as_str(), self.properties.start_at_one) {
			("rating", _) | (_, true) => [1., steps],
			(_, false) => [0., steps - 1.],
		}
		.xsome()
	}

	fn schema(&self) -> ValueSchema {
		let list = |item| {
			ValueSchema::List(ListSchema {
				item: Box::new(item),
				unique: true,
				..default()
			})
		};
		match self.r#type.as_str() {
			"long_text" => ValueSchema::String(StringSchema {
				multiline: true,
				..default()
			}),
			"short_text" | "website" | "phone_number" | "calendly"
			| "google_calendar" | "date" => ValueSchema::String(default()),
			"email" => ValueSchema::String(StringSchema {
				constraints: vec![StringConstraint::Email],
				..default()
			}),
			"yes_no" | "legal" => ValueSchema::Bool(default()),
			"number" => Self::number(
				self.validations.min_value,
				self.validations.max_value,
			),
			"rating" | "opinion_scale" => {
				let ends = self.ends();
				Self::number(ends.map(|ends| ends[0]), ends.map(|ends| ends[1]))
			}
			// how likely, always from none to ten
			"nps" => Self::number(Some(0.), Some(10.)),
			"multiple_choice" | "picture_choice"
				if !self.properties.allow_multiple_selection =>
			{
				self.choice()
			}
			"dropdown" => self.choice(),
			"multiple_choice" | "picture_choice" | "ranking" | "checkbox" => {
				list(self.choice())
			}
			"file_upload" | "signature" => FormFile::list_schema(),
			_ => ValueSchema::Any,
		}
	}

	/// One of the labels, or any text where another may be typed or a picture
	/// goes without one.
	fn choice(&self) -> ValueSchema {
		let choices = &self.properties.choices;
		if self.properties.allow_other_choice
			|| choices.iter().any(|choice| choice.label.is_empty())
		{
			return ValueSchema::String(default());
		}
		ValueSchema::Enum(EnumSchema {
			variants: choices
				.iter()
				.map(|choice| VariantSchema {
					name: choice.label.clone(),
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

	/// The question's own words, and what its schema does not say of an
	/// answer.
	fn description(&self) -> Option<SmolStr> {
		let labels = &self.properties.labels;
		let [low, high] = self.ends().unwrap_or_default();
		let hint = match self.r#type.as_str() {
			"date" => "A day, ie `2027-03-01`.".to_string(),
			"rating" | "opinion_scale" => [
				(format!("{low}"), &labels.left),
				("The middle".into(), &labels.center),
				(format!("{high}"), &labels.right),
			]
			.into_iter()
			.filter_map(|(place, label)| {
				let label = label.as_ref().filter(|label| !label.is_empty())?;
				format!("{place} is `{label}`.").xsome()
			})
			.collect::<Vec<_>>()
			.join(" "),
			kind if self.schema() == ValueSchema::Any => {
				format!("Typeform's `{kind}`.")
			}
			_ => String::new(),
		};
		let description = self
			.properties
			.description
			.iter()
			.map(SmolStr::as_str)
			.chain([hint.as_str()])
			.filter(|text| !text.is_empty())
			.collect::<Vec<_>>()
			.join(" ");
		(!description.is_empty()).then(|| description.into())
	}
}
