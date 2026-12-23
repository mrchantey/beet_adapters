//! The responses submitted to the forms watched, asked for by when.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl TypeformClient {
	pub const RESOURCE: &'static str = "form-responses";
	/// "Very recent responses (say within the last 30 minutes) may not be
	/// [returned](https://www.typeform.com/developers/responses/reference/retrieve-responses/)",
	/// so each is asked for until twice that has passed.
	const OVERLAP: Duration = Duration::from_secs(60 * 60);

	/// One feed over every form, since a hook lands what it is told only where
	/// its resource has one, and Typeform may not answer for it yet.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::RESOURCE.into(),
			scope: FeedScope::Known(
				self.forms
					.iter()
					.map(FormId::as_str)
					.collect::<Vec<_>>()
					.join(",")
					.into(),
			),
			interval: Duration::from_secs(5 * 60),
			overlap: Self::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.submitted(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// What names a response in the feed and to the hook alike.
	pub fn item(form: &str, response: &WireResponse) -> SmolStr {
		format!("{form}:{}", response.id()).into()
	}

	/// A page of one form after another, written `<form>:<token>`.
	async fn submitted(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		// 1. the form, by its place
		let page = page.as_ref().map_or("0:", PageCursor::as_str);
		let (place, before) = page
			.split_once(':')
			.ok_or_else(|| bevyhow!("`{page}` is no page of responses"))?;
		let place = place.parse::<usize>()?;
		let Some(form) = self.forms.get(place) else {
			return Paged::whole(Vec::new()).xok();
		};
		let before = (!before.is_empty()).then_some(before);
		// 2. its page
		let found = self.responses(form, since, before).await?;
		Paged {
			items: found
				.items
				.iter()
				.map(|response| {
					ModifiedItem {
						id: Self::item(form.as_str(), response),
						modified: response.submitted()?,
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()?,
			// 3. then its next, or the next form's first
			next: match found.next {
				Some(next) => Some(format!("{place}:{}", next.as_str())),
				None => (place + 1 < self.forms.len())
					.then(|| format!("{}:", place + 1)),
			}
			.map(PageCursor::new),
		}
		.xok()
	}
}
