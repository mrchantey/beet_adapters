//! [`NotionFeed`], the pages of a data source that changed.
use crate::client::*;
use crate::column::*;
use crate::reader::*;
use crate::tables::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Tells what changed in a data source by when each of its pages was last
/// edited.
///
/// Notion tells that to the minute, so a second edit within one would pass for
/// the first. What a page holds is told by the milliseconds after it, which
/// Notion never gives.
pub(crate) struct NotionFeed;

impl NotionFeed {
	/// The word `watch` has for the tasks of a board.
	pub const TASKS: &'static str = "tasks";
	/// The word `watch` has for the rows of a table.
	pub const ROWS: &'static str = "table-rows";
	/// Within what a connection may ask in a minute, however many it watches,
	/// a change being told no sooner than the minute it is of.
	const INTERVAL: Duration = Duration::from_secs(60);

	/// Each task that changed.
	pub fn tasks(
		client: NotionClient,
		source: SmolStr,
	) -> impl ChangeFeedProvider {
		Self::feed(
			Self::TASKS,
			client,
			source,
			|client, source, since, page| {
				Box::pin(async move {
					client.changed_tasks(&source, since, page).await
				})
			},
		)
	}

	/// The table, where any row of it changed.
	pub fn rows(
		client: NotionClient,
		source: SmolStr,
	) -> impl ChangeFeedProvider {
		Self::feed(Self::ROWS, client, source, |client, source, since, _| {
			Box::pin(async move { client.changed_table(&source, since).await })
		})
	}

	fn feed(
		resource: &'static str,
		client: NotionClient,
		source: SmolStr,
		ask: fn(
			NotionClient,
			SmolStr,
			Option<Timestamp>,
			Option<PageCursor>,
		) -> Reply<Paged<ModifiedItem>>,
	) -> impl ChangeFeedProvider {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: resource.into(),
			scope: FeedScope::Known(source.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>, page: Option<PageCursor>| {
				let asked = ask(client.clone(), source.clone(), since, page);
				Box::pin(async move {
					asked.await.map_err(|err| {
						WatchEnded::by(err, NotionReader::is_blocked)
					})
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}

impl NotionClient {
	/// `minute` and, within it, what `held` says.
	fn version(minute: Timestamp, held: &str) -> Timestamp {
		const MINUTE: u64 = 60_000;
		let within = digest_ext::stable_u64(held.as_bytes()) % MINUTE;
		Timestamp::from_millis(minute.millis() + within as i64)
	}

	async fn changed_tasks(
		&self,
		source: &str,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let board = self.board(source).await?;
		let query = PageQuery {
			source: source.into(),
			properties: board.names(),
			filters: default(),
			time: PageTime::Edited,
		};
		// a listing goes on from the minute it came to
		let since = match &page {
			Some(page) => Some(PageMinute::read(page)?),
			None => since,
		};
		let (pages, next) = self.pages(&query, since).await?;
		Paged {
			items: pages
				.iter()
				.map(|page| {
					let task = board.tracked(page)?;
					ModifiedItem {
						id: task.task.to_string().into(),
						modified: Self::version(
							task.modified,
							&serde_json::to_string(&task)?,
						),
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			next: next.map(PageMinute::write),
		}
		.xok()
	}

	/// The table as of the last minute anybody edited a row, in one call where
	/// a page holds the rows of that minute.
	async fn changed_table(
		&self,
		source: &str,
		since: Option<Timestamp>,
	) -> Result<Paged<ModifiedItem>> {
		let table = self.source(source).await?;
		let id = table.id.clone();
		// what Notion works out may differ each time it is asked
		let columns = PropertyColumn::all(table)?
			.into_iter()
			.filter(|column| column.is_writable())
			.collect::<Vec<_>>();
		let query = PageQuery {
			source: source.into(),
			properties: columns
				.iter()
				.map(|column| column.name().clone())
				.collect(),
			filters: default(),
			time: PageTime::Edited,
		};
		let newest = self.newest(&query, since).await?;
		let Some(first) = newest.first() else {
			return Paged {
				items: default(),
				next: None,
			}
			.xok();
		};
		let mut held = newest
			.iter()
			.map(|page| {
				columns
					.iter()
					.map(|column| column.digest(page))
					.chain([page.id.to_string()])
					.collect::<Vec<_>>()
					.join("\n")
			})
			.collect::<Vec<_>>();
		held.sort();
		Paged {
			items: vec![ModifiedItem {
				id,
				modified: Self::version(
					PageTime::Edited.of(first)?,
					&held.join("\n"),
				),
			}],
			next: None,
		}
		.xok()
	}
}
