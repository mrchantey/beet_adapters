//! The [`FormProvider`] of a [`WixClient`]: the
//! [forms](https://dev.wix.com/docs/api-reference/crm/forms/form-schemas/introduction)
//! made in a site's editor and what was
//! [submitted](https://dev.wix.com/docs/api-reference/crm/forms/form-submissions/introduction)
//! to each.
use crate::product::*;
use crate::question::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

#[derive(Deserialize)]
struct WireOneForm {
	form: WireForm,
}

#[derive(Deserialize)]
struct WireOneSubmission {
	submission: WireSubmission,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSubmission {
	pub id: SmolStr,
	pub form_id: SmolStr,
	status: SmolStr,
	/// Each answer by its question's target.
	#[serde(default)]
	submissions: serde_json::Map<String, Json>,
	created_date: WireTime,
	pub updated_date: WireTime,
}

impl WireSubmission {
	/// One that waits for a payment or a person is finished once that is done.
	const FINISHED: &'static str = "CONFIRMED";

	fn read(self, questions: &[FormQuestion]) -> Result<FormResponse> {
		let mut answers = Map::default();
		for (target, held) in self.submissions {
			let question = questions
				.iter()
				.find(|question| question.field.key == target.as_str());
			let answer = match question {
				Some(question) => question.answer(held)?,
				None => FormQuestion::unasked(held)?,
			};
			if let Some(answer) = answer {
				answers.insert(target, answer);
			}
		}
		FormResponse {
			id: FormResponseId::parse(&self.id)?,
			form: FormId::parse(&self.form_id)?,
			submitted: self.created_date.0,
			answers,
		}
		.xok()
	}
}

impl WixClient {
	/// The one [namespace](https://dev.wix.com/docs/api-reference/crm/forms/introduction)
	/// of the forms a site's own editor makes, bookings and the like having
	/// others.
	const NAMESPACE: &'static str = "wix.form_app.form";

	/// Finished responses changed since, of every form.
	pub(crate) fn submissions(since: Option<Timestamp>) -> Listing {
		Listing::new(
			"list submissions",
			"form-submission-service/v4/submissions/namespace/query",
			match since {
				Some(_) => "updatedDate",
				None => "createdDate",
			},
		)
		.matching("namespace", Self::NAMESPACE)
		.matching("status", WireSubmission::FINISHED)
		.since("updatedDate", since)
	}

	async fn find_form(&self, form: &FormId) -> Result<Option<WireForm>> {
		self.find::<WireOneForm>(
			"get form",
			"form-schema-service/v4/forms",
			form.as_str(),
			&[],
		)
		.await?
		.map(|found| found.form)
		.xok()
	}
}

impl FormProvider for WixClient {
	fn lacks(&self, _: FormAbility) -> Option<&'static str> { None }

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_form(&form)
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
		let this = self.clone();
		Box::pin(async move {
			// a form that is gone would answer as one nobody filled in
			let form = this.find_form(&query.form).await?.ok_or_else(|| {
				Self::failure(
					"list submissions",
					ApiFailureKind::NotFound,
					format!("there is no form `{}`", query.form),
				)
			})?;
			let questions = form.questions();
			let listing = Self::submissions(query.since)
				.matching("formId", query.form.as_str());
			let found =
				this.page::<WireSubmission>(&listing, page.as_ref()).await?;
			Paged {
				items: found
					.items
					.into_iter()
					.map(|submission| submission.read(&questions))
					.collect::<Result<_>>()?,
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
			let Some(held) = this.find_form(&form).await? else {
				return None.xok();
			};
			this.find::<WireOneSubmission>(
				"get submission",
				"form-submission-service/v4/submissions",
				response.as_str(),
				&[],
			)
			.await?
			.map(|found| found.submission)
			.filter(|submission| {
				submission.form_id == form.as_str()
					&& submission.status == WireSubmission::FINISHED
			})
			.map(|submission| submission.read(&held.questions()))
			.transpose()
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = Listing::new(
				"list forms",
				"form-schema-service/v4/forms/query",
				"createdDate",
			)
			.with_first("namespace", Self::NAMESPACE);
			this.page::<WireForm>(&listing, page.as_ref())
				.await?
				.try_map(|form| {
					FormSummary {
						id: FormId::parse(&form.id)?,
						title: form.name.unwrap_or_default().to_string(),
					}
					.xok()
				})
		})
	}
}
