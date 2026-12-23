//! [`GoogleFormsProvider`], the [`FormProvider`].
use super::api::*;
use super::question::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Clone)]
pub(super) struct GoogleFormsProvider {
	pub api: GoogleFormsApi,
}

impl GoogleForm {
	pub fn definition(&self) -> Result<FormDefinition> {
		// one nobody titled goes by its name in Drive
		let title = match self.info.title.is_empty() {
			true => &self.info.document_title,
			false => &self.info.title,
		};
		FormDefinition {
			id: FormId::parse(&self.form_id)?,
			schema: StructSchema {
				name: (!title.is_empty()).then(|| title.as_str().into()),
				description: None,
				allow_additional: false,
				fields: AskedQuestion::all(self)
					.iter()
					.map(AskedQuestion::field)
					.collect(),
			},
		}
		.xok()
	}
}

impl Submission {
	pub fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_iso8601(text)
			.ok_or_else(|| bevyhow!("google gave the time `{text}`"))
	}

	fn response(
		self,
		form: &FormId,
		questions: &HashMap<SmolStr, QuestionKind>,
	) -> Result<FormResponse> {
		let mut answers = Map::default();
		if let Some(email) = self.respondent_email {
			answers.insert(AskedQuestion::EMAIL, email);
		}
		for (question, answer) in self.answers {
			let kind = questions.get(&question);
			if let Some(answer) = QuestionKind::read(kind, answer)? {
				answers.insert(question, answer);
			}
		}
		FormResponse {
			id: FormResponseId::parse(&self.response_id)?,
			form: form.clone(),
			submitted: Self::time(&self.create_time)?,
			answers,
		}
		.xok()
	}
}

impl ProductProvider for GoogleFormsProvider {
	fn id(&self) -> &'static str { "google_forms" }
	fn describe(&self) -> String { "google forms".into() }
}

impl FormProvider for GoogleFormsProvider {
	fn lacks(&self, ability: FormAbility) -> Option<&'static str> {
		match ability {
			FormAbility::SeesEdited => Some(
				"google does not say which submission of an edited response its \
				 filter goes by",
			),
			FormAbility::ListForms | FormAbility::SinceFilter => None,
		}
	}

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let api = self.api.clone();
		Box::pin(async move {
			api.form(&form)
				.await?
				.map(|form| form.definition())
				.transpose()
		})
	}

	fn responses(
		&self,
		query: ResponseQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<FormResponse>> {
		let api = self.api.clone();
		Box::pin(async move {
			let questions = api.questions(&query.form).await?;
			let found =
				api.responses(&query.form, query.since, page, None).await?;
			Paged {
				items: found
					.responses
					.into_iter()
					.map(|found| found.response(&query.form, &questions))
					.collect::<Result<Vec<_>>>()?,
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn response(
		&self,
		form: FormId,
		response: FormResponseId,
	) -> Reply<Option<FormResponse>> {
		let api = self.api.clone();
		Box::pin(async move {
			let Some(found) = api.response(&form, &response).await? else {
				return None.xok();
			};
			let questions = api.questions(&form).await?;
			found.response(&form, &questions)?.xsome().xok()
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let api = self.api.clone();
		Box::pin(async move {
			let found = api.forms(page).await?;
			Paged {
				items: found
					.files
					.into_iter()
					.map(|file| {
						FormSummary {
							id: FormId::parse(&file.id)?,
							title: file.name,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
				next: found.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}
}
