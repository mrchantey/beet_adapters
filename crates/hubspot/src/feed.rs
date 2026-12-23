//! What has changed among the contacts of a [`HubSpotClient`], asked for by
//! time.
use crate::client::*;
use crate::properties::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl HubSpotClient {
	/// A call or two of the 250,000 a day the least plan allows.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// The contacts of the account, each item a [`ContactId`].
	///
	/// "It may take a few moments" for a change to be found, which the overlap
	/// is for.
	pub fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: "contacts".into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let action = "list changed contacts";
					let page = page.as_ref();
					let (contacts, next) = match since {
						Some(since) => {
							this.search_updated(action, since, page).await?
						}
						None => {
							let names = CustomProperties::default();
							let page = this
								.list_contacts(action, &names, page)
								.await?;
							let next = page.next();
							(page.results, next)
						}
					};
					Paged {
						items: contacts
							.into_iter()
							.filter_map(|contact| {
								ModifiedItem {
									modified: contact.updated_at?,
									id: contact.id,
								}
								.xsome()
							})
							.collect(),
						next,
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
