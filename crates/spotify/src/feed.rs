//! What a user hears, as they hear it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl SpotifyClient {
	pub(crate) const HISTORY: &'static str = "history";
	/// How long after it was heard a track may still come into the history. No
	/// page says, and one more hour costs no more requests.
	const LATE: Duration = Duration::from_secs(60 * 60);

	/// Each track heard, by the uri `spotify/item` reads. One heard again is
	/// another change of the same item.
	pub(crate) fn heard(&self) -> impl ChangeFeedProvider + use<> {
		let client = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::HISTORY.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: Self::LATE,
			ask: move |since, page| {
				let client = client.clone();
				Box::pin(async move {
					client
						.history(since, page)
						.await?
						.map(|heard| ModifiedItem {
							id: heard.item.uri.as_str().into(),
							modified: heard.heard,
						})
						.xok()
				}) as Reply<_>
			},
			lists_all: false,
		}
	}
}
