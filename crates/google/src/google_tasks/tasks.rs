//! [`TaskProvider`] for Google Tasks, a board being a task list.
use super::api::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl TaskProvider for GoogleTasksApi {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::DoneFlag => Some("its status says whether it is done"),
			TaskAbility::Assign | TaskAbility::ManyAssignees => Some(
				"a list is one person's own, and only a document or a chat \
				 assigns a task to them",
			),
			TaskAbility::DueTime => {
				Some("its API neither tells nor takes a time of day")
			}
			TaskAbility::Keyed => Some("no request key is documented"),
			TaskAbility::Due
			| TaskAbility::Description
			| TaskAbility::Remove => None,
		}
	}

	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(
			async move { this.lists(page).await?.read(WireTaskList::board) },
		)
	}

	/// The same two for every list, so nothing is asked.
	fn statuses(&self, _: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		Box::pin(async { WireTask::statuses() })
	}

	fn tasks(
		&self,
		query: TaskQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			let filter = TaskFilter {
				open_only: query.open_only,
				since: None,
			};
			this.tasks(query.board.as_str(), filter, page)
				.await?
				.read(|task| task.tracked(&query.board))
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			this.task(&task)
				.await?
				.map(|found| found.tracked(task.board()))
				.transpose()
		})
	}

	/// At the top of its list, by
	/// [tasks.insert](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/insert).
	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		const ACTION: &str = "create task";
		let this = self.clone();
		Box::pin(async move {
			// 1. what Google would not hold
			this.check_title(ACTION, &task.title)?;
			let mut fields = json!({ "title": task.title });
			if let Some(notes) = &task.description {
				this.check_notes(ACTION, notes)?;
				fields["notes"] = json!(notes);
			}
			if let Some(status) = &task.status {
				fields["status"] = json!(Self::reachable(status)?);
			}
			if let Some(due) = &task.due {
				fields["due"] = json!(WireTask::write_day(due)?);
			}
			// 2. the task
			let path = Self::path(["lists", task.board.as_str(), "tasks"]);
			let made = this
				.send::<WireTask>(
					ACTION,
					Request::post(path).with_json_body(&fields)?,
					Resend::Once {
						look: "look in the task list",
					},
				)
				.await?
				.tracked(&task.board)?;
			// 3. whether it is as asked
			let is_in_status = task.status.is_none()
				|| made.status.as_ref().map(|status| &status.id)
					== task.status.as_ref();
			this.check_kept(ACTION, &made, is_in_status, "its status")?;
			this.check_kept(ACTION, &made, made.due == task.due, "its day")?;
			made.xok()
		})
	}

	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			// 1. the one field of each
			let (action, fields) = match &op {
				TaskOp::SetTitle(title) => {
					this.check_title("retitle task", title)?;
					("retitle task", json!({ "title": title }))
				}
				TaskOp::SetStatus(status) => (
					"set the status of a task",
					json!({ "status": Self::reachable(status)? }),
				),
				TaskOp::SetDone(done) => {
					("mark task done", json!({ "status": Self::word(*done) }))
				}
				TaskOp::SetDue(due) => (
					"set when a task is due",
					json!({ "due": due.as_ref().map(WireTask::write_day).transpose()? }),
				),
				TaskOp::SetAssignees(_) => {
					return Unsupported::reply(&this, TaskAbility::Assign)
						.await;
				}
			};
			// 2. written, and whether it was kept
			let changed = this
				.patch(action, &task, fields)
				.await?
				.tracked(task.board())?;
			let is_kept = match &op {
				TaskOp::SetStatus(status) => {
					changed.status.as_ref().map(|status| &status.id)
						== Some(status)
				}
				TaskOp::SetDone(done) => changed.done == *done,
				TaskOp::SetDue(due) => changed.due == *due,
				TaskOp::SetTitle(_) | TaskOp::SetAssignees(_) => true,
			};
			this.check_kept(action, &changed, is_kept, "the change")?;
			changed.xok()
		})
	}

	/// Its notes.
	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move {
			this.require_task("get task", &task)
				.await?
				.notes
				.unwrap_or_default()
				.xok()
		})
	}

	/// By [tasks.delete](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/delete),
	/// one assigned from elsewhere refused: that removes the original from its
	/// document or chat too, and it cannot be restored.
	fn remove(&self, task: TaskRef) -> Reply {
		const ACTION: &str = "remove task";
		let this = self.clone();
		Box::pin(async move {
			if this
				.require_task(ACTION, &task)
				.await?
				.assignment_info
				.is_some()
			{
				return Err(this.error(
					ACTION,
					ApiFailureKind::Forbidden,
					format!(
						"the task `{task}` was assigned in a document or a \
						 chat, whose own would go with it for good: unassign \
						 it there"
					),
				));
			}
			let request = Request::delete(Self::task_path(&task));
			let sent = this
				.api
				.send(ACTION, request, GoogleReader::repeatable())
				.await;
			match sent {
				Ok(_) => OK,
				// one gone already is as asked
				Err(err) if Self::is_missing(&err) => OK,
				Err(err) => Err(err),
			}
		})
	}
}

impl GoogleTasksApi {
	fn word(done: bool) -> &'static str {
		match done {
			true => WireTask::COMPLETED,
			false => WireTask::OPEN,
		}
	}

	/// The word of a status there is.
	fn reachable(wanted: &TaskStatusId) -> Result<&'static str> {
		match wanted.as_str() {
			WireTask::OPEN => WireTask::OPEN.xok(),
			WireTask::COMPLETED => WireTask::COMPLETED.xok(),
			_ => Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable: WireTask::statuses()?,
			}
			.into()),
		}
	}

	/// An error where Google took a write and answered without `what`.
	fn check_kept(
		&self,
		action: &'static str,
		task: &TrackedTask,
		is_kept: bool,
		what: &str,
	) -> Result {
		match is_kept {
			true => OK,
			false => Err(self.error(
				action,
				ApiFailureKind::Unknown,
				format!("Google holds the task `{}` without {what}", task.task),
			)),
		}
	}
}
