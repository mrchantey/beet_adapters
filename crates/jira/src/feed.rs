//! [`JiraFeed`], the tasks of a project that changed.
use crate::client::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Tells what changed in a project by when each issue says it was
/// [updated](https://support.atlassian.com/jira-software-cloud/docs/jql-fields/#Updated).
pub(crate) struct JiraFeed;

impl JiraFeed {
	/// The word `watch` has for them.
	const TASKS: &'static str = "tasks";
	const INTERVAL: Duration = Duration::from_secs(60);

	pub fn tasks(
		client: JiraClient,
		board: SmolStr,
	) -> impl ChangeFeedProvider {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::TASKS.into(),
			scope: FeedScope::Known(board.clone()),
			interval: Self::INTERVAL,
			// a search may be behind by an amount Jira does not say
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
