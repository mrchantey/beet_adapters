//! [`GithubFeed`], the issues of a repository that changed.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Tells what changed by when each issue and pull request says it was updated,
/// by
/// [list repository issues](https://docs.github.com/en/rest/issues/issues#list-repository-issues).
pub(crate) struct GithubFeed;

impl GithubFeed {
	/// The word `watch` has for them.
	pub const TASKS: &'static str = "tasks";
	const INTERVAL: Duration = Duration::from_secs(60);

	pub fn tasks(
		client: GithubClient,
		repository: RepositoryName,
		board: TaskBoardId,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(client.clone()),
			resource: Self::TASKS.into(),
			scope: FeedScope::Known(board.as_str().into()),
			interval: Self::INTERVAL,
			// how far behind a listing may be is not said
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since: Option<Timestamp>,
			           page: Option<PageCursor>|
			      -> Reply<Paged<ModifiedItem>> {
				let (client, repository, board) =
					(client.clone(), repository.clone(), board.clone());
				Box::pin(async move {
					let page = client
						.changed(&repository, since, page.as_ref())
						.await?;
					Paged {
						items: page
							.items
							.iter()
							.map(|issue| {
								ModifiedItem {
									id: issue.task(&board)?.to_string().into(),
									modified: issue.updated()?,
								}
								.xok()
							})
							.collect::<Result<_>>()?,
						next: page.next,
					}
					.xok()
				})
			},
			lists_all: true,
		}
	}
}
