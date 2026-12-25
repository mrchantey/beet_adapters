//! [`GoogleTasksFeed`], what changes in one task list.
use super::api::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Asked for by modified time, those removed among them. Google tells of a task
/// in no other way.
pub(super) struct GoogleTasksFeed;

/// A task of a listing.
pub(super) struct ListedTask {
	id: SmolStr,
	modified: Timestamp,
	is_removed: bool,
}

impl ModifiedEntry for ListedTask {
	const TELLS_REMOVED: bool = true;
	fn is_removed(&self) -> bool { self.is_removed }
	fn id(&self) -> SmolStr { self.id.clone() }
	fn modified(&self) -> Timestamp { self.modified }
}

impl GoogleTasksFeed {
	pub const RESOURCE: &'static str = "tasks";

	/// The tasks of `list`, each item as [`TaskRef`] writes it.
	pub fn new(
		api: GoogleTasksApi,
		list: TaskBoardId,
		scope: FeedScope,
	) -> impl ChangeFeedProvider + use<> {
		ModifiedFeed {
			product: Arc::new(api.clone()),
			resource: Self::RESOURCE.into(),
			scope,
			interval: Duration::from_secs(5 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let (api, list) = (api.clone(), list.clone());
				Box::pin(async move {
					let filter = TaskFilter {
						open_only: false,
						since,
					};
					api.tasks(list.as_str(), filter, page)
						.await?
						.read(|task| ListedTask::read(&list, task))
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}

impl ListedTask {
	fn read(list: &TaskBoardId, task: WireTask) -> Result<Self> {
		Self {
			id: TaskRef::new(list.clone(), TaskId::parse(&task.id)?)?
				.to_string()
				.into(),
			modified: task.modified()?,
			is_removed: task.deleted,
		}
		.xok()
	}
}
