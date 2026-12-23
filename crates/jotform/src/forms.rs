//! The [`FormProvider`] of a [`JotformClient`].
use crate::client::*;
use crate::question::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl JotformClient {
	fn response(&self, submission: WireSubmission) -> Result<FormResponse> {
		let submitted = self.time(&submission.created_at)?;
		let mut answers = Map::default();
		for (question, answer) in submission.answers.0 {
			for (id, answer) in answer.read(&question)? {
				answers.insert(id, answer);
			}
		}
		FormResponse {
			id: FormResponseId::parse(&submission.id)?,
			form: FormId::parse(&submission.form_id)?,
			submitted,
			answers,
		}
		.xok()
	}
}

impl FormProvider for JotformClient {
	fn lacks(&self, _: FormAbility) -> Option<&'static str> { None }

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let this = self.clone();
		Box::pin(async move {
			let ask = |part| Request::get(Self::path(&form, &[part]));
			let properties = this
				.read::<WireContent<WireProperties>>(
					"get form",
					ask("properties"),
				)
				.await;
			let Some(properties) = Self::found(properties)? else {
				return None.xok();
			};
			let questions = this
				.read::<WireContent<_>>("list questions", ask("questions"))
				.await?;
			AskedForm {
				properties: properties.content,
				questions: questions.content,
			}
			.definition(form)
			.xsome()
			.xok()
		})
	}

	fn responses(
		&self,
		query: ResponseQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<FormResponse>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.submissions(Some(&query.form), query.since, page.as_ref())
				.await?;
			Paged {
				items: found
					.items
					.into_iter()
					.map(|submission| {
						JotformClient::response(&this, submission)
					})
					.collect::<Result<Vec<_>>>()?,
				next: found.next,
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
			let path = Url::coerce("submission").push(response.as_str());
			let found = this
				.read::<WireContent<WireSubmission>>(
					"get submission",
					Request::get(path),
				)
				.await;
			Self::found(found)?
				.map(|found| found.content)
				// "Check form_id before applying field mappings"
				.filter(|found| {
					found.form_id == form.as_str()
						&& found.status != Self::DELETED
				})
				.map(|found| JotformClient::response(&this, found))
				.transpose()
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let offset = match &page {
				Some(page) => page.as_str().parse::<usize>()?,
				None => 0,
			};
			let found = this
				.read::<WirePage<WireForm>>(
					"list forms",
					Self::page(Url::coerce("user/forms"), offset),
				)
				.await?;
			let next = found.may_follow().then(|| {
				PageCursor::new((offset + found.content.len()).to_string())
			});
			Paged {
				items: found
					.content
					.into_iter()
					.filter(|form| form.status != Self::DELETED)
					.map(|form| {
						FormSummary {
							id: FormId::parse(&form.id)?,
							title: form.title.into(),
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
				next,
			}
			.xok()
		})
	}
}
