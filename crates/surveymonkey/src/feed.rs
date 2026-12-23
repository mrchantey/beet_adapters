//! The responses given to the surveys watched, asked for by when each last
//! changed.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl SurveyMonkeyClient {
	pub const RESOURCE: &'static str = "form-responses";

	/// One feed over every survey, since a hook lands what it is told only
	/// where its resource has one.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::RESOURCE.into(),
			scope: FeedScope::Known(
				self.surveys
					.iter()
					.map(FormId::as_str)
					.collect::<Vec<_>>()
					.join(",")
					.into(),
			),
			// each survey is a call, of the 500 a day an app begins with
			interval: Duration::from_secs(15 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.changed(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// What names a response in the feed and to the hook alike, as it was last
	/// changed.
	pub fn item(response: &WireResponse) -> Result<ModifiedItem> {
		ModifiedItem {
			id: format!("{}:{}", response.survey_id, response.id).into(),
			modified: response.modified()?,
		}
		.xok()
	}

	/// A page of one survey after another, written `<place>:<page>`.
	async fn changed(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		// 1. the survey, by its place
		let page = page.as_ref().map_or("0:1", PageCursor::as_str);
		let (place, page) = page
			.split_once(':')
			.ok_or_else(|| bevyhow!("`{page}` is no page of responses"))?;
		let (place, page) = (place.parse::<usize>()?, page.parse::<u32>()?);
		let Some(survey) = self.surveys.get(place) else {
			return Paged::whole(Vec::new()).xok();
		};
		// 2. its page
		let found = self.responses(survey, since, page).await?;
		Paged {
			items: found
				.items
				.iter()
				.map(Self::item)
				.collect::<Result<Vec<_>>>()?,
			// 3. then its next, or the next survey's first
			next: match found.next {
				Some(next) => Some(format!("{place}:{}", next.as_str())),
				None => (place + 1 < self.surveys.len())
					.then(|| format!("{}:1", place + 1)),
			}
			.map(PageCursor::new),
		}
		.xok()
	}
}
