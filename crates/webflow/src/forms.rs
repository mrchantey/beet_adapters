//! The [`FormProvider`] of a [`WebflowClient`], by
//! [Working with Forms](https://developers.webflow.com/data/docs/working-with-forms).
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

impl WebflowClient {
	async fn read_form(&self, form: &FormId) -> Result<WireForm> {
		let request = Request::get(Self::form_path(form));
		self.api
			.send("read form", request, Resend::Safe)
			.await?
			.json::<WireForm>()
	}
}

impl WireForm {
	/// What it asks. Whether an answer is needed is not told.
	fn definition(self) -> Result<FormDefinition> {
		FormDefinition {
			id: FormId::parse(&self.id)?,
			schema: StructSchema {
				name: Some(self.display_name.into()),
				description: None,
				allow_additional: false,
				fields: self
					.fields
					.0
					.into_iter()
					.map(|(id, field)| field.schema(id))
					.collect(),
			},
		}
		.xok()
	}
}

impl WireFormField {
	const NUMBER: &'static str = "Number";

	fn schema(self, id: SmolStr) -> NamedFieldSchema {
		let schema = match self.r#type.as_str() {
			"Plain" | "Phone" | "Password" => ValueSchema::String(default()),
			"Email" => ValueSchema::String(StringSchema {
				constraints: vec![StringConstraint::Email],
				..default()
			}),
			Self::NUMBER => ValueSchema::F64(default()),
			_ => ValueSchema::Any,
		};
		let description = (schema == ValueSchema::Any)
			.then(|| format!("Webflow's `{}`.", self.r#type).into());
		let mut asked = NamedFieldSchema::new(id, schema);
		asked.required = false;
		asked.label = Some(self.display_name);
		asked.description = description;
		asked
	}
}

impl WireSubmission {
	/// Whether it was made to `form`, by its name where its id is not told.
	fn is_of(&self, form: &WireForm) -> bool {
		match &self.form_id {
			Some(id) => *id == form.id,
			None => self.display_name == form.display_name,
		}
	}

	/// As the contract has it, each answer under the id of the field of its
	/// name. One whose field was renamed or taken away since stays under the
	/// name it was given.
	fn read(self, form: &WireForm) -> Result<FormResponse> {
		let mut answers = Map::default();
		for (name, answer) in self.form_response {
			let field = form
				.fields
				.0
				.iter()
				.find(|(_, field)| field.display_name == name);
			let answer = match (answer, field) {
				(Json::Null, _) => continue,
				(Json::String(text), _) if text.is_empty() => continue,
				(answer, Some((_, field)))
					if field.r#type == WireFormField::NUMBER =>
				{
					let text = Self::text(&answer);
					match text.trim().parse::<f64>() {
						Ok(number) if number.is_finite() => {
							Value::Float(number)
						}
						_ => Value::Str(text.into()),
					}
				}
				(answer @ (Json::Array(_) | Json::Object(_)), _) => {
					Value::from_serde(answer)?
				}
				(answer, _) => Value::Str(Self::text(&answer).into()),
			};
			let question =
				field.map_or_else(|| name.into(), |(id, _)| id.clone());
			answers.insert(question, answer);
		}
		FormResponse {
			id: FormResponseId::parse(&self.id)?,
			form: FormId::parse(&form.id)?,
			submitted: self.date_submitted.0,
			answers,
		}
		.xok()
	}

	fn text(answer: &Json) -> String {
		match answer {
			Json::String(text) => text.clone(),
			answer => answer.to_string(),
		}
	}
}

impl FormProvider for WebflowClient {
	fn lacks(&self, ability: FormAbility) -> Option<&'static str> {
		match ability {
			FormAbility::ListForms => None,
			FormAbility::SinceFilter => Some(
				"webflow lists every submission, and the rest are left out here",
			),
			FormAbility::SeesEdited => {
				Some("webflow does not say when a submission is edited")
			}
		}
	}

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let this = self.clone();
		Box::pin(async move {
			Self::found(this.read_form(&form).await)?
				.map(WireForm::definition)
				.transpose()
		})
	}

	fn responses(
		&self,
		query: ResponseQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<FormResponse>> {
		let this = self.clone();
		Box::pin(async move {
			let offset = Self::offset(page.as_ref())?;
			// an answer names its question only as the form does
			let form = this.read_form(&query.form).await?;
			let found = this.submissions(Some(&query.form), offset).await?;
			let next = found.pagination.next(found.form_submissions.len());
			Paged {
				items: found
					.form_submissions
					.into_iter()
					.filter(|submission| {
						query.since.is_none_or(|since| {
							submission.date_submitted.0 >= since
						})
					})
					.map(|submission| submission.read(&form))
					.collect::<Result<_>>()?,
				next: next.map(|next| PageCursor::new(next.to_string())),
			}
			.xok()
		})
	}

	fn response(
		&self,
		form: FormId,
		response: FormResponseId,
	) -> Reply<Option<FormResponse>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(form) = Self::found(this.read_form(&form).await)? else {
				return None.xok();
			};
			let request = Request::get(
				this.site_path(&["form_submissions", response.as_str()])
					.await?,
			);
			let answer =
				this.api.send("read response", request, Resend::Safe).await;
			Self::found(answer)?
				.map(|answer| answer.json::<WireSubmission>())
				.transpose()?
				.filter(|submission| submission.is_of(&form))
				.map(|submission| submission.read(&form))
				.transpose()
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let offset = Self::offset(page.as_ref())?;
			let request = Request::get(this.site_path(&["forms"]).await?);
			let found = this
				.api
				.send("list forms", Self::paged(request, offset), Resend::Safe)
				.await?
				.json::<WireForms>()?;
			Paged {
				next: found
					.pagination
					.next(found.forms.len())
					.map(|next| PageCursor::new(next.to_string())),
				items: found
					.forms
					.into_iter()
					.map(|form| {
						FormSummary {
							id: FormId::parse(&form.id)?,
							title: form.display_name.into(),
						}
						.xok()
					})
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}
}
