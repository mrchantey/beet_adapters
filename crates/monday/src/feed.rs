//! [`MondayFeed`], the tasks of a board that changed.
use crate::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Tells what changed on a board by when each item says it was
/// [last updated](https://developer.monday.com/api-reference/reference/items).
pub(crate) struct MondayFeed;

impl MondayFeed {
	/// The word `watch` has for them.
	const TASKS: &'static str = "tasks";
	/// Within what a free account may ask in a day, which a poll a minute is
	/// seven times over.
	const INTERVAL: Duration = Duration::from_secs(10 * 60);

	pub fn tasks(
		client: MondayClient,
		board: SmolStr,
	) -> impl ChangeFeedProvider {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::TASKS.into(),
			scope: FeedScope::Known(board.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>,
			           page: Option<PageCursor>|
			      -> Reply<Paged<ModifiedItem>> {
				let (client, board) = (client.clone(), board.clone());
				Box::pin(
					async move { client.changed(&board, since, page).await },
				)
			},
			lists_all: true,
		}
	}
}
