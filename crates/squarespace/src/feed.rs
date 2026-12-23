//! What has changed in a [`SquarespaceClient`], by asking: its
//! [webhooks](https://developers.squarespace.com/commerce-apis/webhook-subscriptions-overview)
//! are refused to a key.
use crate::catalog::*;
use crate::orders::*;
use crate::payments::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl SquarespaceClient {
	const INTERVAL: Duration = Duration::from_secs(5 * 60);
	/// Longer, a poll reading every contact there is.
	const CONTACTS_INTERVAL: Duration = Duration::from_secs(60 * 60);

	/// A feed of `resource`, `ask` answering a page of what changed. All of
	/// them list everything there is.
	fn feed<F, A, T>(
		&self,
		resource: &'static str,
		interval: Duration,
		ask: F,
	) -> impl ChangeFeedProvider + use<F, A, T>
	where
		T: ModifiedEntry,
		F: 'static
			+ Clone
			+ Send
			+ Sync
			+ Fn(Self, Option<Timestamp>, Option<PageCursor>) -> A,
		A: 'static + Send + Future<Output = Result<Paged<T>>>,
	{
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				Box::pin(ask(this.clone(), since, page)) as Reply<_>
			},
			lists_all: true,
		}
	}

	pub(crate) fn changed_products(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"catalog",
			Self::INTERVAL,
			|this: Self, since, page: Option<PageCursor>| async move {
				let listing = Self::products().changed_since(since);
				this.page::<WireProduct>(&listing, page.as_ref())
					.await?
					.map(|product| ModifiedItem {
						id: product.id,
						modified: product.modified_on.0,
					})
					.xok()
			},
		)
	}

	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"orders",
			Self::INTERVAL,
			|this: Self, since, page: Option<PageCursor>| async move {
				let listing = Self::orders().changed_since(since);
				this.page::<WireChangedOrder>(&listing, page.as_ref())
					.await?
					.map(|order| ModifiedItem {
						id: order.id,
						modified: order.modified_on.0,
					})
					.xok()
			},
		)
	}

	/// Each payment of a document that changed.
	pub(crate) fn changed_payments(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"payments",
			Self::INTERVAL,
			|this: Self, since, page: Option<PageCursor>| async move {
				let listing = Self::transactions().changed_since(since);
				let Paged { items, next } =
					this.page::<WireDocument>(&listing, page.as_ref()).await?;
				Paged {
					items: items
						.into_iter()
						.flat_map(|document| {
							let modified = document.modified_on.0;
							document
								.ids()
								.into_iter()
								.map(move |id| ModifiedItem { id, modified })
						})
						.collect(),
					next,
				}
				.xok()
			},
		)
	}

	/// Every contact read, and those kept that joined or left, since only who
	/// joined can be asked for by when.
	pub(crate) fn changed_subscriptions(
		&self,
	) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"subscriptions",
			Self::CONTACTS_INTERVAL,
			|this: Self, since: Option<Timestamp>, page: Option<PageCursor>| async move {
				let audience =
					AudienceId::parse(&WireSite::read(&this.api).await?.id)?;
				let Paged { items, next } =
					this.contacts_page(page.as_ref()).await?;
				Paged {
					items: items
						.into_iter()
						.filter_map(|contact| {
							contact.changed_subscription(&audience)
						})
						.filter(|held| {
							since.is_none_or(|since| held.changed >= since)
						})
						.collect(),
					next,
				}
				.xok()
			},
		)
	}
}
