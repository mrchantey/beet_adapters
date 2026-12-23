//! What changed among the articles, and what was submitted to the forms.
use crate::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl WebflowClient {
	pub const ARTICLES: &'static str = "articles";
	pub const RESPONSES: &'static str = "form-responses";

	/// By when each was last updated.
	pub fn article_feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::ARTICLES.into(),
			// one site may be watched by a tag for each collection
			scope: match &self.names.collection {
				Some(collection) => FeedScope::Known(collection.clone()),
				None => FeedScope::Tenant(self.tenant.clone()),
			},
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let offset = Self::offset(page.as_ref())?;
					let found =
						this.items("lastUpdated", since, offset).await?;
					Paged {
						next: found
							.pagination
							.next(found.items.len())
							.map(|next| PageCursor::new(next.to_string())),
						items: found
							.items
							.into_iter()
							.map(|item| ModifiedItem {
								modified: item.changed(),
								id: item.id,
							})
							.collect(),
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// One feed over every form watched. Webflow filters by no time and tells
	/// no order, so each poll reads them all.
	pub fn response_feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::RESPONSES.into(),
			scope: match self.forms.is_empty() {
				true => FeedScope::Tenant(self.tenant.clone()),
				false => FeedScope::Known(
					self.forms
						.iter()
						.map(FormId::as_str)
						.collect::<Vec<_>>()
						.join(",")
						.into(),
				),
			},
			interval: Duration::from_secs(15 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.submitted(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// What names a response in the feed and to the hook alike.
	pub fn response_item(form: &str, response: &str) -> SmolStr {
		format!("{form}:{response}").into()
	}

	/// A page of one form after another, written `<place>:<offset>`, or of the
	/// whole site's.
	async fn submitted(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		// 1. the form, by its place
		let page = page.as_ref().map_or("0:0", PageCursor::as_str);
		let read = page.split_once(':').and_then(|(place, offset)| {
			(place.parse::<usize>().ok()?, offset.parse::<usize>().ok()?)
				.xsome()
		});
		let Some((place, offset)) = read else {
			bevybail!("`{page}` is no page of responses");
		};
		let form = self.forms.get(place);
		// 2. its page
		let found = self.submissions(form, offset).await?;
		let count = found.form_submissions.len();
		let next = match form {
			Some(_) => found.pagination.next(count),
			// the site's total is kept for up to a day, so only a short page
			// ends its listing
			None => (count >= Self::PAGE).then(|| offset + count),
		};
		let mut items = Vec::new();
		for submission in &found.form_submissions {
			let modified = submission.date_submitted.0;
			if since.is_some_and(|since| modified < since) {
				continue;
			}
			// the site lists those of no form too
			let Some(form) = form
				.map(FormId::as_str)
				.or(submission.form_id.as_deref())
			else {
				warn!(
					"Webflow did not say which form response `{}` is to, so it \
					 is passed over: name those to watch as `forms`",
					submission.id
				);
				continue;
			};
			items.push(ModifiedItem {
				id: Self::response_item(form, &submission.id),
				modified,
			});
		}
		// 3. then its next, or the next form's first
		Paged {
			items,
			next: match next {
				Some(next) => Some(format!("{place}:{next}")),
				None => (place + 1 < self.forms.len())
					.then(|| format!("{}:0", place + 1)),
			}
			.map(PageCursor::new),
		}
		.xok()
	}
}
