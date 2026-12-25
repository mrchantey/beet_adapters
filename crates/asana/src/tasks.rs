//! Asana's tasks as those of [`TaskProvider`].
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl TaskProvider for AsanaClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::Keyed => Some(
				"no request key is documented, and only an OAuth app may give \
				 a task an id of its own",
			),
			TaskAbility::ManyAssignees => Some("a task has one assignee"),
			TaskAbility::DoneFlag
			| TaskAbility::Assign
			| TaskAbility::Due
			| TaskAbility::DueTime
			| TaskAbility::Description
			| TaskAbility::Remove => None,
		}
	}

	/// By [projects](https://developers.asana.com/reference/getprojects), a
	/// workspace at a time, since a user of several must name one.
	///
	/// A cursor is the workspace, then `:` and an offset within it.
	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. where to go on
			let workspaces = this.workspaces().await?;
			let (workspace, offset) = match &page {
				None => match workspaces.first() {
					Some(first) => (first.gid.as_str(), None),
					None => return Paged::whole(Vec::new()).xok(),
				},
				Some(page) => match page.as_str().split_once(':') {
					Some((workspace, offset)) => (workspace, Some(offset)),
					None => (page.as_str(), None),
				},
			};
			// 2. its projects
			let request = Request::get("projects")
				.with_param("workspace", workspace)
				.with_param("archived", "false")
				.with_param("opt_fields", "name");
			let projects = this
				.page::<WireNamed>("list projects", request, offset)
				.await?;
			// 3. more of it, else the workspace after
			let next = match projects.next {
				Some(next) => Some(PageCursor::new(format!(
					"{workspace}:{}",
					next.as_str()
				))),
				None => workspaces
					.iter()
					.skip_while(|held| held.gid != workspace)
					.nth(1)
					.map(|after| PageCursor::new(after.gid.clone())),
			};
			Paged {
				items: projects
					.items
					.into_iter()
					.map(|project| {
						TaskBoard {
							id: TaskBoardId::parse(&project.gid)?,
							name: project.name.into(),
						}
						.xok()
					})
					.collect::<Result<_>>()?,
				next,
			}
			.xok()
		})
	}

	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		let this = self.clone();
		Box::pin(async move {
			this.sections(board.as_str())
				.await?
				.iter()
				.map(WireNamed::status)
				.collect()
		})
	}

	/// Everyone in the project's workspace, by
	/// [users](https://developers.asana.com/reference/getusers), since a task
	/// can be assigned to somebody who is no member of its project.
	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			let workspace = this.workspace_of(board.as_str()).await?;
			this.all::<WireNamed>("list users", || {
				Request::get("users")
					.with_param("workspace", &workspace)
					.with_param("opt_fields", "name")
			})
			.await?
			.iter()
			.map(WireNamed::assignee)
			.collect()
		})
	}

	fn tasks(
		&self,
		query: TaskQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			let tasks = this
				.tasks_of::<WireTask>(
					query.board.as_str(),
					WireTask::FIELDS,
					query.open_only,
					page.as_ref(),
				)
				.await?;
			Paged {
				items: tasks
					.items
					.iter()
					.map(|task| task.tracked(&query.board))
					.collect::<Result<_>>()?,
				next: tasks.next,
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			this.task_of(&task)
				.await?
				.map(|found| found.tracked(task.board()))
				.transpose()
		})
	}

	/// By [create a task](https://developers.asana.com/reference/createtask).
	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what it goes in, the board's first where nothing says
			let board = AsanaId::check("project", task.board.as_str())?;
			let section = match &task.status {
				Some(status) => this.section(board, status).await?.xsome(),
				None => this.sections(board).await?.into_iter().next(),
			};
			// 2. the task
			let (due, value) = Self::due(task.due)?;
			let mut fields = json!({
				"name": task.title,
				"notes": task.description.unwrap_or_default(),
				"projects": [board],
				"assignee": task.assignees.first(),
			});
			fields[due] = value;
			if let Some(section) = section {
				fields["memberships"] =
					json!([{ "project": board, "section": section.gid }]);
			}
			let request = Request::post("tasks")
				.with_param("opt_fields", WireTask::FIELDS)
				.with_json_body(&json!({ "data": fields }))?;
			this.api
				.send("create task", request, Resend::Once {
					look: "look in the project",
				})
				.await?
				.json::<WireData<WireTask>>()?
				.data
				.tracked(&task.board)
		})
	}

	/// By [update a task](https://developers.asana.com/reference/updatetask),
	/// and
	/// [add a task to a section](https://developers.asana.com/reference/addtaskforsection)
	/// for its status.
	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let found = this.require_task(&task).await?;
			let (action, fields) = match op {
				TaskOp::SetStatus(status) => {
					let section =
						this.section(task.board().as_str(), &status).await?;
					let request = Request::post(format!(
						"sections/{}/addTask",
						section.gid
					))
					.with_json_body(
						&json!({ "data": { "task": found.gid } }),
					)?;
					// in the one section however often it is asked
					this.api.send("move task", request, Resend::Safe).await?;
					// the answer is empty
					return this
						.require_task(&task)
						.await?
						.tracked(task.board());
				}
				TaskOp::SetTitle(title) => {
					("retitle task", json!({ "name": title }))
				}
				TaskOp::SetDone(done) => {
					("mark task done", json!({ "completed": done }))
				}
				TaskOp::SetDue(due) => {
					let (due, value) = Self::due(due)?;
					let mut fields = json!({});
					fields[due] = value;
					("set when a task is due", fields)
				}
				TaskOp::SetAssignees(assignees) => {
					("assign task", json!({ "assignee": assignees.first() }))
				}
			};
			this.set(action, &task, fields).await?.tracked(task.board())
		})
	}

	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move { this.notes(&task).await })
	}

	/// To the trash, by
	/// [delete a task](https://developers.asana.com/reference/deletetask),
	/// where it can be brought back from for 30 days.
	fn remove(&self, task: TaskRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let found = this.require_task(&task).await?;
			let request = Request::delete(format!("tasks/{}", found.gid));
			let answer =
				this.api.send("remove task", request, Resend::Safe).await;
			// one gone already is as asked
			Self::found(answer)?;
			OK
		})
	}
}
