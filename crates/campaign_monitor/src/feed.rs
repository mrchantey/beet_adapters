//! What has changed in the lists of a [`CampaignMonitorClient`], asked for by
//! the day.
use crate::newsletter::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::VecDeque;

/// Where a walk of several lists goes on: how far into the first of those left,
/// written `unconfirmed:2:<id>,<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListWalk {
	at: ListingPage,
	lists: VecDeque<SmolStr>,
}

impl ListWalk {
	fn read(page: &PageCursor) -> Result<Self> {
		let Some((at, lists)) = page.as_str().rsplit_once(':') else {
			bevybail!("`{}` is no page of these lists", page.as_str());
		};
		Self {
			at: ListingPage::read(at)?,
			lists: lists.split(',').map(SmolStr::new).collect(),
		}
		.xok()
	}

	/// Where to go on, `next` being the list's own next page.
	fn onward(mut self, next: Option<ListingPage>) -> Option<PageCursor> {
		if next.is_none() {
			self.lists.pop_front();
		}
		if self.lists.is_empty() {
			return None;
		}
		let at = next.unwrap_or(ListingPage::START);
		let lists = self.lists.make_contiguous().join(",");
		PageCursor::new(format!("{at}:{lists}")).xsome()
	}
}

impl CampaignMonitorClient {
	pub(crate) const SUBSCRIPTIONS: &'static str = "subscriptions";

	/// Five calls for each list, of an API that publishes no limit.
	const INTERVAL: Duration = Duration::from_secs(15 * 60);
	/// The lag nobody states, and the hour a wall clock reads twice as summer
	/// time ends, whose second reading is taken for its first.
	const OVERLAP: Duration = Duration::from_secs(65 * 60);

	/// Whoever joined, left, bounced or was removed. One whose details alone
	/// changed is told of by nothing.
	pub(crate) fn changed_subscriptions(
		&self,
	) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: Self::SUBSCRIPTIONS.into(),
			scope: FeedScope::Tenant(self.client.clone()),
			interval: Self::INTERVAL,
			overlap: Self::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.walk(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// A page of the changes of each list in turn.
	async fn walk(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ChangedSubscription>> {
		// 1. which list, and which of its states
		let zone = self.known_zone().await?;
		let walk = match page {
			Some(page) => ListWalk::read(&page)?,
			None => ListWalk {
				at: ListingPage::START,
				lists: self
					.lists()
					.await?
					.into_iter()
					.map(|list| list.id)
					.collect(),
			},
		};
		let Some(list) = walk.lists.front() else {
			return Paged::whole(Vec::new()).xok();
		};
		let audience = AudienceId::parse(list)?;
		// 2. those after the day before, the day named being left out of some
		let after = match since {
			Some(since) => Some(zone.date(since)?.add_days(-1)),
			None => None,
		};
		let (held, next) = self
			.listing("list changed subscriptions", &audience, after, walk.at)
			.await?;
		let mut items = Vec::new();
		for held in held {
			let changed = zone.time(&held.date)?;
			if since.is_none_or(|since| changed >= since) {
				items.push(ChangedSubscription {
					audience: audience.clone(),
					email: held.email_address,
					changed,
				});
			}
		}
		Paged {
			items,
			next: walk.onward(next),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each list is read to its end, then the one after.
	#[beet::test]
	fn walks_each_list() {
		let walk = ListWalk {
			at: ListingPage::START,
			lists: ["a1", "b2"].map(SmolStr::new).into(),
		};
		let next = walk
			.onward(ListingPage::read("bounced:3").unwrap().xsome())
			.unwrap();
		next.as_str().xpect_eq("bounced:3:a1,b2");
		let next = ListWalk::read(&next).unwrap().onward(None).unwrap();
		next.as_str().xpect_eq("active:1:b2");
		ListWalk::read(&next).unwrap().onward(None).xpect_none();
		ListWalk::read(&PageCursor::new("a1,b2")).xpect_err();
	}
}
