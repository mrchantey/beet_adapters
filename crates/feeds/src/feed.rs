//! [`FeedItems`], what is new in one feed.

use crate::prelude::*;
use crate::source::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

/// The changes of one feed, told by comparing its file with the last.
#[derive(Debug, Clone)]
pub(crate) struct FeedItems {
	source: FeedSource,
	/// The seconds its publisher suggests between two asks, 0 until one is
	/// read that says.
	keeps: Arc<AtomicU64>,
}

/// What a feed held when it was last read.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct FeedCursor {
	validators: FeedValidators,
	/// By the digest that ends an item's id.
	items: BTreeMap<SmolStr, SeenItem>,
}

/// An item that was told of.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct SeenItem {
	version: SmolStr,
	/// The day it was first missed, `None` while it is there.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	missed: Option<i64>,
}

impl FeedItems {
	pub const RESOURCE: &'static str = "feed-items";
	/// Most readers ask once an hour
	/// ([RSS profile, 4.1.1.18](https://www.rssboard.org/rss-profile)).
	const HOURLY: Duration = Duration::from_secs(60 * 60);
	/// The least and the most a publisher's own suggestion is taken for.
	const SOONEST: u64 = 15 * 60;
	const LATEST: u64 = 24 * 60 * 60;
	/// How many days an item gone from the feed is known for, so one that a
	/// server leaves out for a while is not new when it is back.
	const REMEMBERED: i64 = 7;

	pub fn new(source: FeedSource) -> Self {
		Self {
			source,
			keeps: default(),
		}
	}

	/// What of `file` is new to `seen`, the oldest first, and what is known
	/// from then on.
	fn compare(
		&self,
		file: &FeedFile,
		seen: &FeedCursor,
		today: i64,
	) -> (Vec<Change>, FeedCursor) {
		let document = &file.document;
		if let Some(keeps) = document.keeps {
			self.keeps.store(keeps.as_secs(), Ordering::Relaxed);
		}
		let mut items = BTreeMap::new();
		let mut changes = Vec::new();
		// 1. what is there
		let present = document
			.items
			.iter()
			.map(|item| {
				let version = item.version();
				let change =
					Change::changed(Self::RESOURCE, item.id.clone(), &version);
				let key = item.id.rsplit(':').next().unwrap_or_default();
				(SmolStr::new(key), version, change)
			})
			.chain(document.unread.iter().map(|unread| {
				let item = format!("{}:{}", self.source.name, unread.key);
				let change =
					Change::unread(Self::RESOURCE, item, unread.error.clone());
				(unread.key.clone(), "unread".into(), change)
			}));
		for (key, version, change) in present {
			let is_known = seen
				.items
				.get(&key)
				.is_some_and(|seen| seen.version == version);
			if !is_known {
				changes.push(change);
			}
			items.insert(key, SeenItem {
				version,
				missed: None,
			});
		}
		changes.reverse();
		// 2. what is not, for as long as it may come back
		for (key, item) in &seen.items {
			let missed = item.missed.unwrap_or(today);
			if !items.contains_key(key) && today - missed <= Self::REMEMBERED {
				items.insert(key.clone(), SeenItem {
					version: item.version.clone(),
					missed: Some(missed),
				});
			}
		}
		(changes, FeedCursor {
			validators: file.validators.clone(),
			items,
		})
	}

	fn today() -> i64 { Timestamp::now().secs().div_euclid(24 * 60 * 60) }
}

impl ProductProvider for FeedItems {
	fn id(&self) -> &'static str { Feeds::ID }
	fn describe(&self) -> String { format!("the feed {}", self.source.name) }
}

impl ChangeFeedProvider for FeedItems {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals => Some(
				"an item leaves a feed as newer ones come, and nothing tells \
				 that from one withdrawn",
			),
			ChangeAbility::Lists => Some(
				"a feed holds its newest items, so what is in it is not all \
				 there is",
			),
			ChangeAbility::Acknowledges => {
				Some("a feed is a file, the same for whoever reads it")
			}
			ChangeAbility::Waits => {
				Some("a feed's server answers at once, a hub telling of more")
			}
			ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	/// Its name, which its items' ids begin with, and a digest of its address,
	/// so another feed under the same name starts afresh.
	fn scope(&self) -> Reply<SmolStr> {
		let source = self.source.clone();
		Box::pin(async move {
			let url = source.address.url().await?.to_string();
			let address = digest_ext::stable_id(url.as_bytes());
			SmolStr::from(format!("{}-{address}", source.name)).xok()
		})
	}

	fn interval(&self) -> Duration {
		match self.keeps.load(Ordering::Relaxed) {
			0 => Self::HOURLY,
			keeps => {
				Duration::from_secs(keeps.clamp(Self::SOONEST, Self::LATEST))
			}
		}
	}

	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let file = this.source.read().await?;
			let (_, cursor) = this.compare(&file, &default(), Self::today());
			ChangeCursor::new(json_ext::to_string(&cursor)?).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let seen = json_ext::from_str::<FeedCursor>(cursor.as_str())?;
			match this.source.ask(&seen.validators).await? {
				FeedAnswer::Unchanged => ChangePoll::last(Vec::new(), cursor),
				FeedAnswer::Read(file) => {
					let (changes, seen) =
						this.compare(&file, &seen, Self::today());
					let cursor = json_ext::to_string(&seen)?;
					ChangePoll::last(changes, ChangeCursor::new(cursor))
				}
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::document::*;

	/// A file holding an item for each of `guids`, the newest first.
	fn file(guids: &[&str]) -> FeedFile {
		let items = guids
			.iter()
			.map(|guid| format!("<item><guid>{guid}</guid></item>"))
			.collect::<String>();
		let feed = format!("<rss><channel><ttl>5</ttl>{items}</channel></rss>");
		FeedFile {
			address: FeedAddress::Public(default()),
			document: FeedDocument::read("news", feed.as_bytes(), None, None)
				.unwrap()
				.xmap(Arc::new),
			validators: default(),
		}
	}

	fn feed() -> FeedItems {
		FeedItems::new(FeedSource {
			name: "news".into(),
			address: FeedAddress::Public(default()),
			api: ApiClient::new(
				Feeds::ID,
				default(),
				Arc::new(FeedAuth),
				FeedReply,
			),
		})
	}

	#[beet::test]
	fn tells_the_oldest_first() {
		let file = file(&["c", "b", "a"]);
		let (changes, _) = feed().compare(&file, &default(), 0);
		let told = changes
			.iter()
			.map(|change| change.event.item().unwrap().clone())
			.collect::<Vec<_>>();
		let mut published = file
			.document
			.items
			.iter()
			.map(|item| item.id.clone())
			.collect::<Vec<_>>();
		published.reverse();
		told.xpect_eq(published);
	}

	/// An item gone for a week is new again, one gone for less is not.
	#[beet::test]
	fn remembers_an_item_a_while() {
		let feed = feed();
		let count = |file: &FeedFile, seen: &FeedCursor, day| {
			let (changes, seen) = feed.compare(file, seen, day);
			(changes.len(), seen)
		};
		let (both, one) = (file(&["b", "a"]), file(&["b"]));
		let (_, seen) = count(&both, &default(), 0);
		let (_, seen) = count(&one, &seen, 1);
		let (_, seen) = count(&one, &seen, 8);
		count(&both, &seen, 8).0.xpect_eq(0);
		let (_, seen) = count(&one, &seen, 9);
		count(&both, &seen, 9).0.xpect_eq(1);
	}

	/// A publisher's suggestion is taken within reason.
	#[beet::test]
	fn asks_as_often_as_suggested() {
		let feed = feed();
		feed.interval().xpect_eq(FeedItems::HOURLY);
		feed.compare(&file(&[]), &default(), 0);
		feed.interval()
			.xpect_eq(Duration::from_secs(FeedItems::SOONEST));
	}
}
