//! [`FeedReader`], the feeds of a [`Feeds`] as they are asked for.
use crate::document::*;
use crate::prelude::*;
use crate::source::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Reads the feeds a [`Feeds`] names, which its verbs resolve.
///
/// A feed is asked for again each time, its server answering that nothing
/// changed where that is so.
#[derive(Clone, Component)]
pub struct FeedReader(Arc<Vec<HeldFeed>>);

impl core::fmt::Debug for FeedReader {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		let names = self.0.iter().map(|feed| &feed.source.name);
		f.debug_list().entries(names).finish()
	}
}

/// A feed, and the file last read of it.
struct HeldFeed {
	source: FeedSource,
	/// Held while it is asked for, so whoever asks meanwhile waits for that
	/// answer.
	file: async_lock::Mutex<Option<FeedFile>>,
}

impl HeldFeed {
	/// Its newest items as they are now.
	async fn current(&self) -> Result<FeedFile> {
		let mut held = self.file.lock().await;
		let known = held.as_ref().map(|file| file.validators.clone());
		match self.source.ask(&known.unwrap_or_default()).await? {
			FeedAnswer::Read(file) => {
				*held = Some(file.clone());
				file.xok()
			}
			FeedAnswer::Unchanged => held.clone().ok_or_else(|| {
				self.source
					.unread("it answered that nothing changed, unasked")
			}),
		}
	}
}

/// A page of a feed's items: which of its files, and how far into it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct FeedPage {
	file: usize,
	offset: usize,
}

impl FeedPage {
	/// The most items of a page.
	const SIZE: usize = 50;
	/// The most files read for a page, each older one named only by the one
	/// before it.
	const FILES: usize = 100;

	fn parse(cursor: &PageCursor) -> Result<Self> {
		cursor
			.as_str()
			.split_once('-')
			.and_then(|(file, offset)| {
				Self {
					file: file.parse().ok()?,
					offset: offset.parse().ok()?,
				}
				.xsome()
			})
			.ok_or_else(|| {
				bevyhow!(
					"`{}` is no page of a feed: give the `next` of the page \
					 before it",
					cursor.as_str()
				)
			})
	}

	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!("{}-{}", self.file, self.offset))
	}
}

impl FeedReader {
	pub(crate) fn new(sources: Vec<FeedSource>) -> Self {
		sources
			.into_iter()
			.map(|source| HeldFeed {
				source,
				file: default(),
			})
			.collect::<Vec<_>>()
			.xmap(Arc::new)
			.xmap(Self)
	}

	/// Every feed and what it says of itself, one that cannot be read saying
	/// why.
	pub async fn feeds(&self) -> Vec<FeedListing> {
		let asks = self.0.iter().map(async |feed| {
			let name = feed.source.name.clone();
			match feed.current().await {
				Ok(file) => FeedListing {
					name,
					about: Some(file.document.about.clone()),
					error: None,
				},
				Err(err) => FeedListing {
					name,
					about: None,
					error: Some(err.to_string()),
				},
			}
		});
		async_ext::join_all(asks).await
	}

	/// The items of `feed` in its publisher's order, most often the newest
	/// first, then the older ones it links.
	///
	/// # Errors
	/// Errors where the scene has no such feed, or it cannot be read.
	pub async fn items(
		&self,
		feed: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<FeedEntry>> {
		let page = page.as_ref().map(FeedPage::parse).transpose()?;
		let page = page.unwrap_or_default();
		let feed = self.feed(feed)?;
		let Some(document) = Self::file(feed, page.file).await? else {
			return Paged::whole(Vec::new()).xok();
		};
		let end = page.offset.saturating_add(FeedPage::SIZE);
		let next = match end < document.items.len() {
			true => Some(FeedPage {
				offset: end,
				..page
			}),
			false => document.older.is_some().then_some(FeedPage {
				file: page.file + 1,
				offset: 0,
			}),
		};
		Paged {
			items: document
				.items
				.iter()
				.skip(page.offset)
				.take(FeedPage::SIZE)
				.map(FeedItem::entry)
				.collect(),
			next: next.map(|page| page.cursor()),
		}
		.xok()
	}

	/// The item `id` whole, `None` where it is not among the newest of its
	/// feed, or on `page` where it was listed there.
	///
	/// # Errors
	/// Errors where the scene has no such feed, or it cannot be read.
	pub async fn item(
		&self,
		id: &str,
		page: Option<PageCursor>,
	) -> Result<Option<FeedItem>> {
		let Some((feed, _)) = id.split_once(':') else {
			bevybail!("`{id}` is no item: one is `<feed>:<digest>`");
		};
		let page = page.as_ref().map(FeedPage::parse).transpose()?;
		let feed = self.feed(feed)?;
		Self::file(feed, page.unwrap_or_default().file)
			.await?
			.and_then(|document| {
				document.items.iter().find(|item| item.id == id).cloned()
			})
			.xok()
	}

	fn feed(&self, name: &str) -> Result<&HeldFeed> {
		self.0
			.iter()
			.find(|feed| feed.source.name == name)
			.ok_or_else(|| {
				let names = self
					.0
					.iter()
					.map(|feed| format!("`{}`", feed.source.name))
					.collect::<Vec<_>>();
				ApiError {
					product: Feeds::ID.into(),
					action: "find a feed".into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						format!(
							"there is no feed `{name}`, only {}",
							names.join(", ")
						),
					),
				}
				.into()
			})
	}

	/// The file of `feed` at `index`, each before it read for the address of
	/// the next. `None` past the last.
	async fn file(
		feed: &HeldFeed,
		index: usize,
	) -> Result<Option<Arc<FeedDocument>>> {
		if index >= FeedPage::FILES {
			return Err(feed.source.unread(&format!(
				"it goes on past the {} files that are read",
				FeedPage::FILES
			)));
		}
		let mut file = feed.current().await?;
		let mut seen = vec![file.address.url().await?];
		for _ in 0..index {
			let Some(older) = file.document.older.clone() else {
				return None.xok();
			};
			file = feed.source.older(&file.address, &older).await?;
			// a publisher's mistake, which would go around for ever
			let url = file.address.url().await?;
			if seen.contains(&url) {
				return Err(feed
					.source
					.unread("its older items link back to newer ones"));
			}
			seen.push(url);
		}
		let document = file.document;
		Some(document).xok()
	}
}
