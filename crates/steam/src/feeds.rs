//! What is posted about a game, asked for.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The feeds of a [`Steam`].
pub(crate) struct SteamFeed;

/// A post, which cannot be read again by its id.
struct NewsEntry(SteamPost);

impl ModifiedEntry for NewsEntry {
	fn id(&self) -> SmolStr { self.0.id.clone() }
	fn modified(&self) -> Timestamp { self.0.posted }
	fn body(&self) -> Option<Value> { Value::from_serde(&self.0).ok() }
}

impl SteamFeed {
	/// The word `watch` has for it.
	pub const NEWS: &'static str = "news";
	const INTERVAL: Duration = Duration::from_secs(30 * 60);
	/// A post says when it was written, and may be listed later than that.
	const OVERLAP: Duration = Duration::from_secs(24 * 60 * 60);
	/// The most of a text a change holds, `steam/news` reading the whole.
	const LENGTH: u32 = 500;

	/// What is posted about `game`.
	pub fn news(
		client: SteamClient,
		game: u32,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::NEWS.into(),
			scope: FeedScope::Known(game.to_string().into()),
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask: move |since: Option<Timestamp>,
			           page: Option<PageCursor>|
			      -> Reply<Paged<NewsEntry>> {
				let client = client.clone();
				Box::pin(async move {
					let mut posts = client
						.news(game, Some(Self::LENGTH), page.as_ref())
						.await?;
					// the latest come first, and nothing asks from a time
					if let Some(since) = since {
						let listed = posts.items.len();
						posts.items.retain(|post| post.posted >= since);
						if posts.items.len() < listed {
							posts.next = None;
						}
					}
					posts.map(NewsEntry).xok()
				})
			},
			// a game may have years of it
			lists_all: false,
		}
	}
}
