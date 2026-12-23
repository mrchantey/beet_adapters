//! [`SurveyMonkeyClient`], what the forms, their feed and their hook share.
use crate::prelude::*;
use crate::question::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

#[derive(Clone)]
pub(crate) struct SurveyMonkeyClient {
	pub api: ApiClient,
	pub account: VendorAccount,
	/// Those watched.
	pub surveys: Vec<FormId>,
	/// What each survey last read asks, and when it was read.
	pub held: Arc<Mutex<HashMap<FormId, (Timestamp, Arc<AskedSurvey>)>>>,
}

impl ProductProvider for SurveyMonkeyClient {
	fn id(&self) -> &'static str { SurveyMonkey::ID }
	fn describe(&self) -> String {
		format!("surveymonkey {}", self.account.name())
	}
}

impl SurveyMonkeyClient {
	/// "Max of 100 allowed per page".
	pub const PAGE: usize = 100;
	/// How long what a survey asks is read answers by, a day's calls being few.
	const HOLD: Duration = Duration::from_secs(5 * 60);

	/// The path of a survey, or of a part of it.
	pub fn path(survey: &FormId, segments: &[&str]) -> Url {
		segments.iter().fold(
			Url::coerce("surveys").push(survey.as_str()),
			|url, segment| url.push(*segment),
		)
	}

	/// What was answered, `None` where it is not found.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Ok(found) => Some(found).xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The page of a listing a cursor names.
	pub fn page(page: Option<&PageCursor>) -> Result<u32> {
		page.map_or(Ok(1), |page| page.as_str().parse::<u32>())?
			.xok()
	}

	/// The page after `page`, where there is one.
	pub fn next(page: u32, links: &WireLinks) -> Option<PageCursor> {
		links
			.next
			.as_ref()
			.filter(|next| !next.is_empty())
			.map(|_| PageCursor::new((page + 1).to_string()))
	}

	/// What a survey asks, read now.
	pub async fn survey(&self, survey: &FormId) -> Result<Arc<AskedSurvey>> {
		let request = Request::get(Self::path(survey, &["details"]));
		let asked = self
			.api
			.send("get survey", request, Resend::Safe)
			.await?
			.json::<WireSurvey>()?
			.xmap(AskedSurvey::new)
			.xmap(Arc::new);
		self.held
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.insert(survey.clone(), (Timestamp::now(), asked.clone()));
		asked.xok()
	}

	/// Each response in the contract's words, by what the survey asked when it
	/// was last read, and by what it asks now where that knows them not.
	pub async fn read(
		&self,
		survey: &FormId,
		responses: Vec<WireResponse>,
	) -> Result<Vec<FormResponse>> {
		if responses.is_empty() {
			return Vec::new().xok();
		}
		let held = self
			.held
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.get(survey)
			.filter(|(read, _)| *read + Self::HOLD > Timestamp::now())
			.map(|(_, asked)| asked.clone())
			.filter(|asked| {
				responses.iter().all(|response| asked.knows(response))
			});
		let asked = match held {
			Some(asked) => asked,
			None => self.survey(survey).await?,
		};
		responses
			.into_iter()
			.map(|response| asked.read(response, survey))
			.collect()
	}

	/// A page of the finished responses of `survey` last changed at or after
	/// `since`, the last changed first, and where to go on.
	///
	/// By number, so one that changes while they are listed comes to the front
	/// and moves another to be answered twice, never past.
	pub async fn responses(
		&self,
		survey: &FormId,
		since: Option<Timestamp>,
		page: u32,
	) -> Result<Paged<WireResponse>> {
		let mut request =
			Request::get(Self::path(survey, &["responses", "bulk"]))
				.with_param("per_page", &Self::PAGE.to_string())
				.with_param("page", &page.to_string())
				.with_param("status", WireResponse::COMPLETED)
				.with_param("sort_by", "date_modified")
				.with_param("sort_order", "DESC");
		if let Some(since) = since {
			// "after this date", so from the second before it
			let from = Timestamp::from_secs(since.secs().max(1) - 1);
			request = request.with_param(
				"start_modified_at",
				from.format_iso8601_secs().trim_end_matches('Z'),
			);
		}
		let found = self
			.api
			.send("list responses", request, Resend::Safe)
			.await?
			.json::<WirePage<WireResponse>>()?;
		let mut items = Vec::new();
		for response in found.data {
			let is_since = match since {
				Some(since) => response.modified()? >= since,
				None => true,
			};
			if is_since && response.response_status == WireResponse::COMPLETED {
				items.push(response);
			}
		}
		Paged {
			items,
			next: Self::next(page, &found.links),
		}
		.xok()
	}
}
