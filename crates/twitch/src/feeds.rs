//! What a channel may ask after: who is live, and who follows it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

impl TwitchClient {
	pub(crate) const LIVE: &'static str = "live";
	pub(crate) const FOLLOWERS: &'static str = "followers";
	/// How late one may be listed, which no page says.
	const LATE: Duration = Duration::from_secs(60 * 60);

	/// Each stream of a channel the user follows, by the login `twitch/channel`
	/// reads. Its end is not told of.
	pub(crate) fn goes_live(&self) -> impl ChangeFeedProvider + use<> {
		let client = self.clone();
		self.feed(
			Self::LIVE,
			Duration::from_secs(2 * 60),
			move |since: Option<Timestamp>, page| {
				let client = client.clone();
				Box::pin(async move {
					let mut found = client.live(page).await?;
					// the most watched is first, so every page is read
					if let Some(since) = since {
						found.items.retain(|stream| stream.started >= since);
					}
					found
						.map(|stream| ModifiedItem {
							id: stream.channel.login,
							modified: stream.started,
						})
						.xok()
				}) as Reply<_>
			},
		)
	}

	/// Each user who starts to follow the user's channel, by their login.
	pub(crate) fn is_followed(&self) -> impl ChangeFeedProvider + use<> {
		let client = self.clone();
		self.feed(
			Self::FOLLOWERS,
			Duration::from_secs(5 * 60),
			move |since: Option<Timestamp>, page| {
				let client = client.clone();
				Box::pin(async move {
					let mut found = client.followers(None, page).await?;
					// the last to follow is first, so none after an older one
					// is newer
					let count = found.items.len();
					if let Some(since) = since {
						found.items.retain(|follow| follow.followed >= since);
					}
					if found.items.len() < count {
						found.next = None;
					}
					found
						.map(|follow| ModifiedItem {
							id: follow.user.login,
							modified: follow.followed,
						})
						.xok()
				}) as Reply<_>
			},
		)
	}

	fn feed<F>(
		&self,
		resource: &'static str,
		interval: Duration,
		ask: F,
	) -> ModifiedFeed<F> {
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: resource.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval,
			overlap: Self::LATE,
			ask,
			lists_all: false,
		}
	}
}
