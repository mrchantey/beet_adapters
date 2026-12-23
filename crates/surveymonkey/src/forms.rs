//! The [`FormProvider`] of a [`SurveyMonkeyClient`].
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl FormProvider for SurveyMonkeyClient {
	fn lacks(&self, ability: FormAbility) -> Option<&'static str> {
		match ability {
			FormAbility::ListForms
			| FormAbility::SinceFilter
			| FormAbility::SeesEdited => None,
		}
	}

	fn form(&self, form: FormId) -> Reply<Option<FormDefinition>> {
		let this = self.clone();
		Box::pin(async move {
			Self::found(this.survey(&form).await)?
				.map(|survey| survey.definition(form))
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
			let ResponseQuery { form, since } = query;
			let page = Self::page(page.as_ref())?;
			let found =
				SurveyMonkeyClient::responses(&this, &form, since, page)
					.await?;
			Paged {
				items: this.read(&form, found.items).await?,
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
			let path =
				Self::path(&form, &["responses", response.as_str(), "details"]);
			let found = this
				.api
				.send("get response", Request::get(path), Resend::Safe)
				.await
				.and_then(|found| found.json::<WireResponse>());
			match Self::found(found)? {
				Some(found)
					if found.response_status == WireResponse::COMPLETED =>
				{
					this.read(&form, vec![found]).await?.pop().xok()
				}
				_ => None.xok(),
			}
		})
	}

	fn forms(&self, page: Option<PageCursor>) -> Reply<Paged<FormSummary>> {
		let this = self.clone();
		Box::pin(async move {
			let page = Self::page(page.as_ref())?;
			let request = Request::get("surveys")
				.with_param("per_page", "1000")
				.with_param("page", &page.to_string())
				// so one changed while they are listed moves none past
				.with_param("sort_by", "date_modified")
				.with_param("sort_order", "DESC");
			let found = this
				.api
				.send("list surveys", request, Resend::Safe)
				.await?
				.json::<WirePage<WireSurveySummary>>()?;
			Paged {
				items: found
					.data
					.into_iter()
					.map(|survey| {
						FormSummary {
							id: FormId::parse(&survey.id)?,
							title: survey.title,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
				next: Self::next(page, &found.links),
			}
			.xok()
		})
	}
}
