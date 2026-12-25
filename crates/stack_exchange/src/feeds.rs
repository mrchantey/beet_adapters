//! What changes on a site and in an inbox, asked for.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The feeds of a [`StackExchange`], each a listing by when it last changed.
pub(crate) struct StackExchangeFeed;

/// An inbox item, which cannot be read again by an id, having none.
struct InboxEntry(StackExchangeInboxItem);

impl ModifiedEntry for InboxEntry {
	/// Of what never changes in it.
	fn id(&self) -> SmolStr {
		let named =
			format!("{} {} {}", self.0.kind, self.0.created.secs(), self.0.url);
		digest_ext::stable_id(named.as_bytes())
	}
	fn modified(&self) -> Timestamp { self.0.created }
	fn body(&self) -> Option<Value> { Value::from_serde(&self.0).ok() }
}

impl StackExchangeFeed {
	/// The words `watch` has for them.
	pub const QUESTIONS: &'static str = "questions";
	pub const INBOX: &'static str = "inbox";
	/// Five minutes, 10,000 requests being a user's whole day.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// The questions of all of `tags` something happened to.
	pub fn questions(
		client: StackExchangeClient,
		tags: SmolStr,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::QUESTIONS.into(),
			scope: FeedScope::Known(format!("{}:{tags}", client.site).into()),
			interval: Self::INTERVAL,
			// answers are kept a while, how long being unsaid
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>,
			           page: Option<PageCursor>|
			      -> Reply<Paged<ModifiedItem>> {
				let (client, tags) = (client.clone(), tags.clone());
				Box::pin(async move {
					client
						.active_questions(&tags, since, page.as_ref())
						.await?
						.map(|question| ModifiedItem {
							id: question.id.to_string().into(),
							modified: question.active,
						})
						.xok()
				})
			},
			// a site has millions
			lists_all: false,
		}
	}

	/// What comes to the account's inbox and is unread as it is asked for.
	pub fn inbox(
		client: StackExchangeClient,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::INBOX.into(),
			scope: FeedScope::Account(client.account.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>,
			           page: Option<PageCursor>|
			      -> Reply<Paged<InboxEntry>> {
				let client = client.clone();
				Box::pin(async move {
					client
						.inbox(true, since, page.as_ref())
						.await?
						.map(InboxEntry)
						.xok()
				})
			},
			lists_all: false,
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An item has no id, so its name is of what tells two apart, and it says
	/// what it is, since it cannot be read again.
	#[beet::test]
	fn names_an_inbox_item() {
		let entry = |created: i64, kind: &str| {
			InboxEntry(StackExchangeInboxItem {
				kind: kind.into(),
				site: None,
				title: "Example Title".into(),
				excerpt: None,
				url: Url::parse("https://example.stackexchange.com/a/1")
					.unwrap(),
				created: Timestamp::from_secs(created),
				is_unread: true,
				question: None,
				answer: None,
				comment: None,
			})
		};
		let id = entry(1, "comment").id();
		entry(1, "comment").id().xpect_eq(id.clone());
		entry(2, "comment").id().xpect_not_eq(id.clone());
		entry(1, "new_answer").id().xpect_not_eq(id);
		entry(1, "comment")
			.body()
			.unwrap()
			.into_serde::<StackExchangeInboxItem>()
			.unwrap()
			.xpect_eq(entry(1, "comment").0);
	}
}
