//! The feed of calls that ended.
use super::client::*;
use super::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl ProductProvider for GoogleMeetClient {
	fn id(&self) -> &'static str { GoogleMeet::ID }
	fn describe(&self) -> String { self.account.name().to_string() }
}

impl GoogleMeetClient {
	/// Its feed's word.
	pub(super) const CONFERENCES: &'static str = "conferences";

	/// Each call the user organized as it is over, by when it ended. Google
	/// tells of one at once only through a
	/// [Pub/Sub topic](https://developers.google.com/workspace/meet/api/guides/events-overview)
	/// in a project of the person's own, which this does without.
	pub(super) fn feed(&self) -> impl ChangeFeedProvider + use<> {
		let client = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::CONFERENCES.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let client = client.clone();
				Box::pin(async move {
					let found = client.ended_conferences(since, page).await?;
					Paged {
						items: found
							.items
							.into_iter()
							.filter_map(|one| {
								ModifiedItem {
									modified: one.until?,
									id: one.id,
								}
								.xsome()
							})
							.collect(),
						next: found.next,
					}
					.xok()
				}) as Reply<_>
			},
			// a call is forgotten thirty days after
			lists_all: false,
		}
	}
}
