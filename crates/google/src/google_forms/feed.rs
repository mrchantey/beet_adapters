//! [`GoogleFormsFeed`], the responses a form is given.
use super::api::*;
use super::forms::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Asked for by submitted time. Google tells of one at once only through a
/// [Pub/Sub topic](https://developers.google.com/workspace/forms/api/guides/push-notifications)
/// in a project of the person's own, which this does without.
pub(super) struct GoogleFormsFeed;

impl GoogleFormsFeed {
	pub const RESOURCE: &'static str = "form-responses";
	/// All that is asked of each, no answer being kept.
	const FIELDS: &'static str = "nextPageToken,\
		responses(responseId,createTime,lastSubmittedTime)";

	/// The responses of `form`, each item the form and the response joined by
	/// `:`. One submitted again is a change of its own, where Google's filter
	/// answers it.
	pub fn new(
		api: GoogleFormsApi,
		form: FormId,
		every: Duration,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(GoogleFormsProvider { api: api.clone() }),
			resource: Self::RESOURCE.into(),
			scope: FeedScope::Known(form.as_str().into()),
			interval: every,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let (api, form) = (api.clone(), form.clone());
				Box::pin(async move {
					let found = api
						.responses(&form, since, page, Some(Self::FIELDS))
						.await?;
					Paged {
						items: found
							.responses
							.into_iter()
							.map(|found| {
								ModifiedItem {
									id: format!("{form}:{}", found.response_id)
										.into(),
									modified: Submission::time(
										&found.last_submitted_time,
									)?,
								}
								.xok()
							})
							.collect::<Result<Vec<_>>>()?,
						next: found.next_page_token.map(PageCursor::new),
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
