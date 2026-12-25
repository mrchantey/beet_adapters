//! What Google Tasks does beside its contract: another list, and where a task
//! stands.
use super::api::*;
use super::product::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Make a task list, answered as `tasks/boards` has one.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTasksCreateList(
	/// What to call it.
	#[param]
	title: String,
	/// Names this act, so asking again makes one list. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let api = ProductMount::own_of::<GoogleTasksApi>(&cx.caller).await?;
	let receipts = CallReceipts::nearest(
		cx.caller.clone(),
		GoogleTasks::ID,
		api.account.clone(),
	);
	let token = token.map_or_else(CallToken::mint, CallToken::new);
	let list = api.create_list(&receipts, title, token).await?;
	MediaBytes::serialize(MediaType::Json, &list)
}

/// Move a task within its list, to beneath another task, or to another list.
///
/// With nothing but the task it goes to the top of its list. Its subtasks go
/// with it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleTasksMove(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	/// The id of the task to go beneath, the top level where left out.
	#[param]
	parent: Option<SmolStr>,
	/// The id of the task to go straight after, the first where left out.
	#[param]
	previous: Option<SmolStr>,
	/// The id of the list to go to, its own where left out.
	#[param]
	list: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let place = TaskPlace {
		parent,
		previous,
		list,
	};
	let moved = ProductMount::own_of::<GoogleTasksApi>(&cx.caller)
		.await?
		.move_task(TaskRef::parse(&task)?, place)
		.await?;
	MediaBytes::serialize(MediaType::Json, &moved)
}

/// Where a task is to stand.
#[derive(Debug, Default, Clone)]
pub(super) struct TaskPlace {
	pub parent: Option<SmolStr>,
	pub previous: Option<SmolStr>,
	pub list: Option<SmolStr>,
}

impl GoogleTasksApi {
	/// By [tasklists.insert](https://developers.google.com/workspace/tasks/reference/rest/v1/tasklists/insert).
	pub fn create_list(
		&self,
		receipts: &CallReceipts,
		title: String,
		token: CallToken,
	) -> Reply<TaskBoard> {
		const ACTION: &str = "create task list";
		let (this, again) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_tasks/create-list",
			token,
			title.clone(),
			move |_| {
				Box::pin(async move {
					this.check_title(ACTION, &title)?;
					let request = Request::post(Self::lists_path([]))
						.with_json_body(&json!({ "title": title }))?;
					this.send::<WireTaskList>(ACTION, request, Resend::Once {
						look: "look among the task lists",
					})
					.await?
					.board()
				})
			},
			|made| vec![made.id.clone().into()],
			move |ids| {
				Box::pin(async move {
					let path =
						Self::lists_path(ids.iter().map(SmolStr::as_str));
					again
						.find::<WireTaskList>(
							"get task list",
							Request::get(path),
						)
						.await?
						.ok_or_else(|| {
							bevyhow!("the list was made and is now gone")
						})?
						.board()
				})
			},
		)
	}

	/// By [tasks.move](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/move).
	pub async fn move_task(
		&self,
		task: TaskRef,
		place: TaskPlace,
	) -> Result<TrackedTask> {
		const ACTION: &str = "move task";
		// 1. one that was removed is not there to move
		self.require_task(ACTION, &task).await?;
		// 2. twice within its list is where once put it, and a second time to
		// another list finds it gone from the first
		let list = match &place.list {
			Some(list) if list != task.board().as_str() => {
				Some(TaskBoardId::parse(list)?)
			}
			_ => None,
		};
		let resend = match &list {
			Some(_) => Resend::Once {
				look: "look in both task lists",
			},
			None => GoogleReader::repeatable(),
		};
		let mut request = Request::post(Self::task_path(&task).push("move"));
		for (name, value) in [
			("parent", place.parent.as_deref()),
			("previous", place.previous.as_deref()),
			(
				"destinationTasklist",
				list.as_ref().map(TaskBoardId::as_str),
			),
		] {
			if let Some(value) = value {
				request = request.with_param(name, value);
			}
		}
		let moved = self.send::<WireTask>(ACTION, request, resend).await?;
		// 3. where it now is
		if moved.parent != place.parent {
			return Err(self.error(
				ACTION,
				ApiFailureKind::Unknown,
				format!(
					"Google moved the task `{task}` and did not put it beneath \
					 the parent asked for"
				),
			));
		}
		moved.tracked(list.as_ref().unwrap_or(task.board()))
	}
}
