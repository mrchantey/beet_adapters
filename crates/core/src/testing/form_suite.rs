//! The suite of [`Forms`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a mock holds for the suite of [`Forms`].
#[derive(Debug, Clone)]
pub struct FormMockIds {
	/// A form asking each question below, titled `title`.
	pub form: FormId,
	pub title: String,
	/// Every question of the form in the order asked, with the kind of schema
	/// it has.
	pub questions: Vec<(QuestionId, FormMockKind)>,
	/// Every finished response, over at least three pages, the first submitted
	/// first and each at a time of its own.
	pub responses: Vec<FormResponseId>,
	/// One of `responses`, whole.
	pub whole: FormResponse,
	/// A question answered with files in `whole`, `None` where the product asks
	/// for none.
	pub files: Option<QuestionId>,
	/// Another form, with no responses.
	pub other: FormId,
	/// The id of no form, in the vendor's shape.
	pub missing: FormId,
	/// The id of no response, in the vendor's shape.
	pub missing_response: FormResponseId,
}

/// The schema of a question, as the contract's table names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormMockKind {
	Text,
	Email,
	Number,
	Bool,
	/// A day or a time, its description saying which.
	Time,
	Choice,
	/// One choice among those there are and any other typed.
	OpenChoice,
	Choices,
	Files,
	Other,
}

impl FormMockKind {
	fn is(self, field: &NamedFieldSchema) -> bool {
		let is_email = |schema: &StringSchema| {
			schema.constraints.contains(&StringConstraint::Email)
		};
		match (self, &field.schema) {
			(Self::Text | Self::OpenChoice, ValueSchema::String(schema)) => {
				!is_email(schema)
			}
			(Self::Email, ValueSchema::String(schema)) => is_email(schema),
			(Self::Time, ValueSchema::String(_)) => field.description.is_some(),
			(Self::Number, ValueSchema::F64(_))
			| (Self::Bool, ValueSchema::Bool(_)) => true,
			(Self::Choice, ValueSchema::Enum(choices)) => {
				!choices.variants.is_empty()
			}
			(Self::Choices, ValueSchema::List(list)) => matches!(
				&*list.item,
				ValueSchema::Enum(_) | ValueSchema::String(_)
			),
			(Self::Files, schema) => *schema == FormFile::list_schema(),
			(Self::Other, ValueSchema::Any) => field.description.is_some(),
			_ => false,
		}
	}
}

impl ContractSuite for Forms {
	type MockIds = FormMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = FormSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.asks().await?;
			suite.responses().await?;
			suite.since().await?;
			suite.response().await?;
			suite.lists().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct FormSuite {
	checks: ContractChecks,
	handle: Forms,
	ids: FormMockIds,
}

impl FormSuite {
	/// What the form asks, each question by its id and of its kind.
	async fn asks(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let schema = self.schema().await?;
		let is_titled = schema.name.as_deref() == Some(ids.title.as_str());
		self.expect("form", "title", is_titled)?;
		let is_ordered = schema
			.fields
			.iter()
			.map(|field| &field.key)
			.eq(ids.questions.iter().map(|(question, _)| question.as_str()));
		if !is_ordered {
			let asked = schema.fields.iter().map(|field| field.key.as_str());
			bevybail!(
				"`form` answered the questions {}, and not each in the order \
				 it is asked",
				asked.collect::<Vec<_>>().join(", ")
			);
		}
		for (field, (question, kind)) in
			schema.fields.iter().zip(&ids.questions)
		{
			if !kind.is(field) {
				bevybail!(
					"`form` has `{question}` as {}, and it is {kind:?}",
					field.schema
				);
			}
			let is_labeled = field
				.label
				.as_ref()
				.is_some_and(|label| !label.trim().is_empty());
			self.expect("form", "label of each question", is_labeled)?;
		}
		checks
			.read("form", || handle.form(ids.form.clone()))
			.await?;
		checks
			.missing("form", || handle.form(ids.missing.clone()))
			.await
	}

	/// Every response once, and each answer of the kind its question asks for.
	async fn responses(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. all of them
		let query = |form: &FormId| ResponseQuery {
			form: form.clone(),
			since: None,
		};
		let ask = |page| handle.responses(query(&ids.form), page);
		let all = checks.pages("responses", ask).await?;
		self.expect_ids("responses", &all, &ids.responses)?;
		let whole = all.iter().find(|found| found.id == ids.whole.id);
		self.expect(
			"responses",
			"response as it was given",
			whole == Some(&ids.whole),
		)?;
		// 2. each by its form, an answer fitting what was asked
		let schema = self.schema().await?;
		for response in &all {
			self.expect(
				"responses",
				"form of each",
				response.form == ids.form,
			)?;
			for field in &schema.fields {
				let Ok(answer) = response.answers.get(&field.key) else {
					continue;
				};
				self.expect_answer(field, answer)?;
			}
		}
		// 3. another form's, of which there are none
		let ask = |page| handle.responses(query(&ids.other), page);
		let none = checks.listing("responses", ask).await?;
		self.expect("responses", "end of none", none.is_empty())?;
		checks.read("responses", || ask(None)).await?;
		let gone = || handle.responses(query(&ids.missing), None);
		checks.missing_parent("responses", gone).await
	}

	/// Those submitted at a time and after it, and none before.
	async fn since(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let since = |since| {
			move |page| {
				let query = ResponseQuery {
					form: ids.form.clone(),
					since: Some(since),
				};
				handle.responses(query, page)
			}
		};
		let middle = ids.responses.len() / 2;
		let submitted = self.get(&ids.responses[middle]).await?.submitted;
		let found = checks.listing("responses", since(submitted)).await?;
		self.expect_ids("responses", &found, &ids.responses[middle..])?;
		let later = submitted + Duration::from_millis(1);
		let found = checks.listing("responses", since(later)).await?;
		self.expect_ids("responses", &found, &ids.responses[middle + 1..])
	}

	/// One by its id, its files read back.
	async fn response(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let whole = self.get(&ids.whole.id).await?;
		self.expect("response", "whole of it", whole == ids.whole)?;
		if let Some(question) = &ids.files {
			let files = whole.files(question)?;
			self.expect("response", "files", !files.is_empty())?;
		}
		let get = |form: &FormId, response: &FormResponseId| {
			handle.response(form.clone(), response.clone())
		};
		checks
			.read("response", || get(&ids.form, &ids.whole.id))
			.await?;
		checks
			.missing("response", || get(&ids.form, &ids.missing_response))
			.await
	}

	/// The account's forms by their titles.
	async fn lists(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let first = checks
			.ability(
				"forms",
				handle.supports(FormAbility::ListForms),
				handle.forms(None),
			)
			.await?;
		if first.is_none() {
			return OK;
		}
		let all = checks.listing("forms", |page| handle.forms(page)).await?;
		let titled = FormSummary {
			id: ids.form.clone(),
			title: ids.title.clone(),
		};
		self.expect("forms", "form by its title", all.contains(&titled))?;
		let is_other = all.iter().any(|form| form.id == ids.other);
		self.expect("forms", "other form", is_other)?;
		checks.read("forms", || handle.forms(None)).await
	}

	// ---- what the checks are made of ----

	async fn schema(&self) -> Result<StructSchema> {
		let found = self.handle.form(self.ids.form.clone()).await;
		self.checks
			.ok("form", found)?
			.ok_or_else(|| bevyhow!("`form` answered none for one there is"))?
			.schema
			.xok()
	}

	async fn get(&self, response: &FormResponseId) -> Result<FormResponse> {
		let found = self
			.handle
			.response(self.ids.form.clone(), response.clone())
			.await;
		self.checks.ok("response", found)?.ok_or_else(|| {
			bevyhow!("`response` answered none for one that was listed")
		})
	}

	/// An answer as its schema has it, one that did not parse being text.
	fn expect_answer(
		&self,
		field: &NamedFieldSchema,
		answer: &Value,
	) -> Result {
		let fits = match (&field.schema, answer) {
			(ValueSchema::F64(_), Value::Str(text)) => {
				text.parse::<f64>().is_err()
			}
			(ValueSchema::F64(_), answer) => answer.as_f64().is_ok(),
			(ValueSchema::Bool(_), answer) => matches!(answer, Value::Bool(_)),
			(ValueSchema::List(_), answer) => matches!(answer, Value::List(_)),
			(ValueSchema::Any, _) => true,
			(_, answer) => matches!(answer, Value::Str(_)),
		};
		self.expect("responses", "answer of its question's kind", fits)
	}

	/// These and no other, whatever their order.
	fn expect_ids(
		&self,
		what: &str,
		found: &[FormResponse],
		expected: &[FormResponseId],
	) -> Result {
		let is_same = found.len() == expected.len()
			&& expected
				.iter()
				.all(|id| found.iter().any(|response| response.id == *id));
		if !is_same {
			bevybail!(
				"`{what}` answered {} responses and not the {} its mock holds",
				found.len(),
				expected.len()
			);
		}
		OK
	}

	fn expect(&self, what: &str, part: &str, is_met: bool) -> Result {
		if !is_met {
			bevybail!("`{what}` did not answer the {part} its mock holds");
		}
		OK
	}
}
