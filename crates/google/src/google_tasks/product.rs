//! [`GoogleTasks`], the tag.
use super::api::*;
use super::feed::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The task lists of a [`GoogleAccount`], on [`TaskTracker`].
///
/// ```bsx
/// <GoogleTasks account=$entity:office
/// 	verbs=["tasks", "tasks/create"] watch=["tasks"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleTasks>)]
pub struct GoogleTasks {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `tasks` for what changes in each of `lists`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The lists watched, each an id as `tasks/boards` has it. The one each
	/// person begins with, `@default`, where empty.
	#[reflect(default)]
	pub lists: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleTasks {
	const ALL: &'static str = "https://www.googleapis.com/auth/tasks";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/tasks.readonly";
	/// The list each person has, whatever its id.
	const DEFAULT: &'static str = "@default";
}

impl ProductTag for GoogleTasks {
	const ID: &'static str = "google_tasks";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the reference lists them for each method, `tasks/statuses` asking
	/// Google nothing.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&str] = &[Self::READONLY, Self::ALL];
		let write: &[&str] = &[Self::ALL];
		[
			("tasks/boards", read),
			("tasks/list", read),
			("tasks/get", read),
			("tasks/create", write),
			("tasks/set-title", write),
			("tasks/set-status", write),
			("tasks/set-done", write),
			("tasks/set-due", write),
			("tasks/remove", write),
			("google_tasks/create-list", write),
			("google_tasks/move", write),
			("watch/tasks", read),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|scope| [*scope].into_iter().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = GoogleTasksApi {
			api: GoogleAccount::client(mount, "https://tasks.googleapis.com/")?,
			account: mount.account()?.name().into(),
		};
		mount.contract(TaskTracker::new(api.clone()))?;
		mount.own(api.clone());
		mount.verb(Verb::write::<GoogleTasksCreateList>(
			"google_tasks/create-list",
		));
		mount.verb(Verb::write::<GoogleTasksMove>("google_tasks/move/:task"));

		let lists = match self.lists.is_empty() {
			true => vec![Self::DEFAULT.into()],
			false => self.lists.clone(),
		};
		for list in lists {
			let scope = match list.as_str() {
				Self::DEFAULT => FeedScope::Account(mount.account()?.clone()),
				list => FeedScope::Known(list.into()),
			};
			mount.feed(GoogleTasksFeed::new(
				api.clone(),
				TaskBoardId::parse(&list)?,
				scope,
			));
		}
		OK
	}
}
