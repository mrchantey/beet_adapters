//! What has changed in a [`WixClient`]'s site, by asking: a
//! [webhook](https://dev.wix.com/docs/build-apps/develop-your-app/develop-a-self-managed-app/webhooks)
//! is an app's alone, and a key is of none.
use crate::contacts::*;
use crate::forms::*;
use crate::orders::*;
use crate::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl WixClient {
	/// A feed of `resource`, `ask` answering a page of what changed. All of
	/// them list everything there is.
	fn feed<F, A>(
		&self,
		resource: &'static str,
		ask: F,
	) -> impl ChangeFeedProvider + use<F, A>
	where
		F: 'static
			+ Clone
			+ Send
			+ Sync
			+ Fn(Self, Option<Timestamp>, Option<PageCursor>) -> A,
		A: 'static + Send + Future<Output = Result<Paged<ModifiedItem>>>,
	{
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				Box::pin(ask(this.clone(), since, page)) as Reply<_>
			},
			lists_all: true,
		}
	}

	pub fn changed_articles(&self) -> impl ChangeFeedProvider + use<> {
		self.feed("articles", async |this: Self, since, page| {
			this.articles(since, page)
				.await?
				.map(|article| ModifiedItem {
					id: article.id.as_str().into(),
					modified: article.updated,
				})
				.xok()
		})
	}

	/// Of every form, each named `<form>:<response>`.
	pub fn changed_responses(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"form-responses",
			async |this: Self, since, page: Option<PageCursor>| {
				let listing = Self::submissions(since);
				this.page::<WireSubmission>(&listing, page.as_ref())
					.await?
					.map(|response| ModifiedItem {
						id: format!("{}:{}", response.form_id, response.id)
							.into(),
						modified: response.updated_date.0,
					})
					.xok()
			},
		)
	}

	pub fn changed_products(&self) -> impl ChangeFeedProvider + use<> {
		self.feed("catalog", async |this: Self, since, page| {
			this.products_changed(since, page).await
		})
	}

	pub fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"orders",
			async |this: Self, since, page: Option<PageCursor>| {
				this.page::<WireOrder>(
					&Self::orders(since, None),
					page.as_ref(),
				)
				.await?
				.map(|order| ModifiedItem {
					id: order.id,
					modified: order.updated_date.0,
				})
				.xok()
			},
		)
	}

	/// Each payment of an order that changed, a refund changing nothing else.
	pub fn changed_payments(&self) -> impl ChangeFeedProvider + use<> {
		self.feed("payments", async |this: Self, since, page| {
			let Paged { items, next } = this.paid_orders(since, page).await?;
			Paged {
				items: items
					.into_iter()
					.flat_map(|(order, payments)| {
						payments.into_iter().map(move |payment| ModifiedItem {
							id: payment.id.as_str().into(),
							modified: order.changed,
						})
					})
					.collect(),
				next,
			}
			.xok()
		})
	}

	pub fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		self.feed(
			"contacts",
			async |this: Self, since, page: Option<PageCursor>| {
				this.page::<WireContact>(&Self::contacts(since), page.as_ref())
					.await?
					.map(|contact| ModifiedItem {
						id: contact.id,
						modified: contact.updated_date.0,
					})
					.xok()
			},
		)
	}
}
