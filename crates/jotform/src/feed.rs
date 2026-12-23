//! What is submitted and edited, asked for by when.
use crate::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl JotformClient {
	pub const RESOURCE: &'static str = "form-responses";
	/// A day of a free account's thousand calls has room for this and more, at
	/// two to four each time.
	const INTERVAL: Duration = Duration::from_secs(15 * 60);
	/// The hour that a clock put back reads twice, whose second is taken for
	/// its first, and the usual five minutes.
	const OVERLAP: Duration = Duration::from_secs(65 * 60);

	/// One feed over every form watched, which one listing answers for.
	pub fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::RESOURCE.into(),
			scope: match self.forms.is_empty() {
				true => FeedScope::Account(self.account.clone()),
				false => FeedScope::Known(
					self.forms
						.iter()
						.map(FormId::as_str)
						.collect::<Vec<_>>()
						.join(",")
						.into(),
				),
			},
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let found =
						this.submissions(None, since, page.as_ref()).await?;
					Paged {
						items: found
							.items
							.iter()
							.map(|submission| {
								ModifiedItem {
									id: format!(
										"{}:{}",
										submission.form_id, submission.id
									)
									.into(),
									modified: this.modified(submission)?,
								}
								.xok()
							})
							.collect::<Result<Vec<_>>>()?,
						next: found.next,
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
