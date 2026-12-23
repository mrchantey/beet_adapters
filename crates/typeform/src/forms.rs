//! The [`FormProvider`] of a [`TypeformClient`].
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl FormProvider for TypeformClient {
	fn lacks(&self, ability: FormAbility) -> Option<&'static str> {
		match ability {
			FormAbility::SeesEdited => {
				Some("a response of typeform's is never edited once submitted")
			}
			FormAbility::ListForms | FormAbility::SinceFilter => None,
		}
	}

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let this = self.clone();
		Box::pin(async move {
			Self::found(TypeformClient::form(&this, &form).await)?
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
			let before = page.as_ref().map(PageCursor::as_str);
			let found = TypeformClient::responses(
				&this,
				&query.form,
				query.since,
				before,
			)
			.await?;
			Paged {
				items: found
					.items
					.into_iter()
					.map(|response| response.read(&query.form))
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
			// as `responses` does, and for the same reason
			if Self::found(TypeformClient::form(&this, &form).await)?.is_none()
			{
				return None.xok();
			}
			let request = Request::get(Self::path(&form, &["responses"]))
				.with_param("included_response_ids", response.as_str())
				.with_param("response_type", "completed");
			this.api
				.send("get response", request, Resend::Safe)
				.await?
				.json::<WireResponses>()?
				.items
				.into_iter()
				.find(|found| found.id() == response.as_str())
				.map(|found| found.read(&form))
				.transpose()
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let page = match &page {
				Some(page) => page.as_str().parse::<u32>()?,
				None => 1,
			};
			let request = Request::get("forms")
				.with_param("page", &page.to_string())
				.with_param("page_size", "200")
				// so one made while they are listed moves none past
				.with_param("sort_by", "created_at")
				.with_param("order_by", "asc");
			let found = this
				.api
				.send("list forms", request, Resend::Safe)
				.await?
				.json::<WireForms>()?;
			Paged {
				items: found
					.items
					.into_iter()
					.map(|form| {
						FormSummary {
							id: FormId::parse(&form.id)?,
							title: form.title,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
				next: (page < found.page_count)
					.then(|| PageCursor::new((page + 1).to_string())),
			}
			.xok()
		})
	}
}
