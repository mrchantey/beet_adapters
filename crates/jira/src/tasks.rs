//! Jira's issues as the tasks of [`TaskProvider`].
use crate::client::*;
use crate::document::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl JiraClient {
	/// When a task is due, as the `duedate` field has it.
	///
	/// # Errors
	/// Errors for a month or a year, which no task is due in.
	fn due(due: Option<PrecisionDate>) -> Result<Json> {
		match due {
			None => Json::Null,
			Some(PrecisionDate::YearMonthDay(day)) => json!(day.to_string()),
			Some(due) => bevybail!("a task is due on a day, not in {due}"),
		}
		.xok()
	}
}

impl TaskProvider for JiraClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::DoneFlag => {
				Some("the category of its status says whether it is done")
			}
			TaskAbility::ManyAssignees => Some("an issue has one assignee"),
			TaskAbility::DueTime => Some("an issue is due on a day"),
			TaskAbility::Remove => Some(
				"an issue deleted is gone for good, and archiving one takes an \
				 administrator and a Premium plan",
			),
			TaskAbility::Keyed => Some("no request key is documented"),
			TaskAbility::Assign
			| TaskAbility::Due
			| TaskAbility::Description => None,
		}
	}

	/// A cursor is the place of the page's first project.
	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			let start = match &page {
				Some(page) => page.as_str().parse::<usize>()?,
				None => 0,
			};
			let projects = this.projects(start).await?;
			let next = start + projects.values.len();
			Paged {
				next: (!projects.is_last && next > start)
					.then(|| PageCursor::new(next.to_string())),
				items: projects
					.values
					.into_iter()
					.map(|project| {
						TaskBoard {
							id: TaskBoardId::parse(&project.id)?,
							name: project.name.into(),
						}
						.xok()
					})
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}

	/// Those of every type of issue, each once and the open ones first, since
	/// Jira gives them no order.
	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		let this = self.clone();
		Box::pin(async move {
			let kinds = this.statuses_of(board.as_str()).await?;
			WireStatus::listed(kinds.iter().flat_map(|kind| &kind.statuses))
		})
	}

	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			this.assignable(board.as_str())
				.await?
				.iter()
				.map(WireUser::assignee)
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
			let page = this.issues(&query, page).await?;
			Paged {
				items: page
					.items
					.iter()
					.map(|issue| issue.tracked(&this.site))
					.collect::<Result<_>>()?,
				next: page.next,
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			this.issue(&task)
				.await?
				.map(|issue| issue.tracked(&this.site))
				.transpose()
		})
	}

	/// In the status its workflow starts with, then moved to the one asked
	/// for, since the ways to it are told only of an issue there is.
	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let board = task.board.as_str();
			// 1. what it is to be
			let kind = this.new_type(board).await?;
			let mut fields = json!({
				"project": { "id": board },
				"issuetype": { "id": kind.id },
				"summary": task.title,
			});
			if let Some(text) = task.description.filter(|text| !text.is_empty())
			{
				fields["description"] = AtlassianDocument::write(&text);
			}
			if task.due.is_some() {
				fields["duedate"] = Self::due(task.due)?;
			}
			if let Some(assignee) = task.assignees.first() {
				fields["assignee"] =
					json!({ "id": JiraId::user(assignee.as_str())? });
			}
			// 2. the issue
			let made = this.create_issue(board, &kind, fields).await?;
			let made_as =
				TaskRef::new(task.board.clone(), TaskId::parse(&made.id)?)?;
			// 3. where it is to be, all that fails from here on saying that
			// it was made
			let placed = async {
				let issue = this.require_issue(&made_as).await?;
				let issue = match &task.status {
					Some(status) => {
						this.move_to(&made_as, issue, status).await?
					}
					None => issue,
				};
				issue.tracked(&this.site)
			};
			placed.await.map_err(|err| {
				ApiError {
					product: Jira::ID.into(),
					action: "create task".into(),
					failure: ApiFailure::new(
						ApiFailureKind::OutcomeUnknown,
						format!(
							"`{made_as}` was made, as {}, and is not known to \
							 be as asked: {err}",
							made.key
						),
					),
				}
				.into()
			})
		})
	}

	/// By
	/// [edit issue](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issues/#api-rest-api-3-issue-issueidorkey-put)
	/// and
	/// [assign issue](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issues/#api-rest-api-3-issue-issueidorkey-assignee-put),
	/// which one who may not edit may still do.
	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let issue = this.require_issue(&task).await?;
			let path = format!("issue/{}", issue.id);
			let changed = match op {
				TaskOp::SetStatus(status) => {
					this.move_to(&task, issue, &status).await?
				}
				TaskOp::SetDone(done) => {
					this.move_to_done(&task, issue, done).await?
				}
				TaskOp::SetTitle(title) => {
					let body = json!({ "fields": { "summary": title } });
					this.write("retitle issue", Request::put(path), &body)
						.await?;
					this.require_issue(&task).await?
				}
				TaskOp::SetDue(due) => {
					let body =
						json!({ "fields": { "duedate": Self::due(due)? } });
					this.write(
						"set when an issue is due",
						Request::put(path),
						&body,
					)
					.await?;
					this.require_issue(&task).await?
				}
				TaskOp::SetAssignees(assignees) => {
					let user = assignees
						.first()
						.map(|assignee| JiraId::user(assignee.as_str()))
						.transpose()?;
					let request = Request::put(format!("{path}/assignee"));
					let body = json!({ "accountId": user });
					this.write("assign issue", request, &body).await?;
					this.require_issue(&task).await?
				}
			};
			changed.tracked(&this.site)
		})
	}

	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move { this.description_of(&task).await })
	}
}
