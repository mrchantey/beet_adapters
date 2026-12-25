//! GitHub's issues and pull requests as the tasks of [`TaskProvider`].
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl GithubClient {
	/// The most one issue is assigned to, by
	/// [assigning issues](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/assigning-issues-and-pull-requests-to-other-github-users).
	const MOST_ASSIGNEES: usize = 10;

	/// More than GitHub keeps are refused, since no page says what becomes of
	/// the rest.
	fn check_assignees(
		&self,
		action: &str,
		assignees: &[AssigneeId],
	) -> Result {
		match assignees.len() <= Self::MOST_ASSIGNEES {
			true => OK,
			false => Err(self.error(
				action,
				ApiFailureKind::Invalid,
				format!("no more than {} are assigned", Self::MOST_ASSIGNEES),
			)),
		}
	}

	/// By [create an issue](https://docs.github.com/en/rest/issues/issues#create-an-issue),
	/// then closed where it is to be, since one is made open.
	async fn create_issue(&self, task: NewTask) -> Result<TrackedTask> {
		const ACTION: &str = "create issue";
		let repository = RepositoryName::of(&task.board)?;
		// 1. what it is to be, all that GitHub would drop refused first
		self.check_assignees(ACTION, &task.assignees)?;
		let state = match &task.status {
			Some(status) => IssueState::choose(status, &IssueState::OF_NEW)?,
			None => IssueState::Open,
		};
		let mut body = json!({ "title": task.title });
		if let Some(text) = task.description.filter(|text| !text.is_empty()) {
			body["body"] = json!(text);
		}
		if !task.assignees.is_empty() {
			body["assignees"] = json!(task.assignees);
		}
		if let Some(due) = task.due {
			let value = self.day(due)?;
			let field = self.due_field(&repository).await?;
			body["issue_field_values"] =
				json!([{ "field_id": field.id, "value": value }]);
		}
		// 2. the issue
		let request =
			Request::post(repository.path("/issues")).with_json_body(&body)?;
		let made = self
			.api
			.send(ACTION, request, Resend::Once {
				look: "look among the repository's issues",
			})
			.await?
			.json::<WireIssue>()?;
		// 3. all that fails from here on says that it was made
		let settled = async {
			if !made.is_assigned_to(&task.assignees) {
				bevybail!(
					"GitHub did not assign it as asked, which takes push \
					 access, and somebody who can be assigned"
				);
			}
			let name = IssueName {
				repository,
				number: made.number,
			};
			let issue = match state {
				IssueState::Open => made.clone(),
				state => self.move_to(&name, &made, state).await?,
			};
			let mut tracked =
				self.tracked(&task.board, &[issue]).await?.remove(0);
			if tracked.due != task.due {
				// its reply need not hold the fields
				let issue = self.require_issue(&name).await?;
				tracked = self.tracked(&task.board, &[issue]).await?.remove(0);
			}
			if tracked.due != task.due {
				bevybail!(
					"GitHub did not keep the day it is due, which takes push \
					 access"
				);
			}
			tracked.xok()
		};
		settled.await.map_err(|err| {
			self.error(
				ACTION,
				ApiFailureKind::OutcomeUnknown,
				format!(
					"issue {} was made, and is not known to be as asked: {err}",
					made.number
				),
			)
		})
	}

	/// Open or close it, by
	/// [update an issue](https://docs.github.com/en/rest/issues/issues#update-an-issue)
	/// or
	/// [a pull request](https://docs.github.com/en/rest/pulls/pulls#update-a-pull-request),
	/// `state` being one that can be [reached](IssueState::reachable).
	async fn move_to(
		&self,
		name: &IssueName,
		issue: &WireIssue,
		state: IssueState,
	) -> Result<WireIssue> {
		const ACTION: &str = "set issue state";
		let word = if state.is_done() { "closed" } else { "open" };
		let moved = match issue.is_pull() {
			true => {
				self.update_pull(ACTION, name, json!({ "state": word }))
					.await?
			}
			false => {
				let reason = match state {
					IssueState::Open => "reopened",
					state => state.id(),
				};
				let body = json!({ "state": word, "state_reason": reason });
				self.write(ACTION, Request::patch(name.path("")), &body)
					.await?
			}
		};
		match IssueState::of(&moved) == state {
			true => moved.xok(),
			false => Err(self.error(
				ACTION,
				ApiFailureKind::Unknown,
				format!(
					"GitHub took the change and has it as `{}`",
					IssueState::of(&moved).id()
				),
			)),
		}
	}

	/// Answered as the issue it also is, which is what a task is read from.
	async fn update_pull(
		&self,
		action: &str,
		name: &IssueName,
		body: serde_json::Value,
	) -> Result<WireIssue> {
		let request = Request::patch(name.pull_path());
		self.write::<serde_json::Value>(action, request, &body)
			.await?;
		self.require_issue(name).await
	}

	/// As [`TaskProvider::apply`], answering the issue as it now is.
	async fn change(&self, name: &IssueName, op: TaskOp) -> Result<WireIssue> {
		let issue = self.require_issue(name).await?;
		let state = IssueState::of(&issue);
		let reachable = state.reachable(issue.is_pull());
		match op {
			TaskOp::SetStatus(wanted) if wanted.as_str() == state.id() => {
				issue.xok()
			}
			TaskOp::SetStatus(wanted) => {
				let wanted = IssueState::choose(&wanted, reachable)?;
				self.move_to(name, &issue, wanted).await
			}
			TaskOp::SetDone(done) if done == state.is_done() => issue.xok(),
			// merged or turned down, which nothing here says
			TaskOp::SetDone(true) if issue.is_pull() => {
				Err(TaskError::AmbiguousStatus {
					choices: vec![
						IssueState::Merged.status()?,
						IssueState::Closed.status()?,
					],
				}
				.into())
			}
			TaskOp::SetDone(true) => {
				self.move_to(name, &issue, IssueState::Completed).await
			}
			TaskOp::SetDone(false) => {
				let open = TaskStatusId::parse(IssueState::Open.id())?;
				let open = IssueState::choose(&open, reachable)?;
				self.move_to(name, &issue, open).await
			}
			TaskOp::SetTitle(title) => {
				const ACTION: &str = "retitle issue";
				let body = json!({ "title": title });
				match issue.is_pull() {
					true => self.update_pull(ACTION, name, body).await,
					false => {
						let request = Request::patch(name.path(""));
						self.write(ACTION, request, &body).await
					}
				}
			}
			TaskOp::SetDue(due) => {
				self.set_due(name, &issue, due).await?;
				self.require_issue(name).await
			}
			TaskOp::SetAssignees(assignees) => {
				const ACTION: &str = "assign issue";
				self.check_assignees(ACTION, &assignees)?;
				// for a pull request too, whose assignees are its issue's
				let body = json!({ "assignees": assignees });
				let changed = self
					.write::<WireIssue>(
						ACTION,
						Request::patch(name.path("")),
						&body,
					)
					.await?;
				match changed.is_assigned_to(&assignees) {
					true => changed.xok(),
					false => Err(self.error(
						ACTION,
						ApiFailureKind::Forbidden,
						"GitHub took the change and did not assign it as \
						 asked, which takes push access, and somebody who can \
						 be assigned",
					)),
				}
			}
		}
	}
}

impl TaskProvider for GithubClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::DoneFlag => Some("its status says whether it is done"),
			TaskAbility::Due | TaskAbility::DueTime if self.due.is_none() => {
				Some(
					"an issue has no due day of its own: name a date field of \
					 the repository's owner as `due` on the tag",
				)
			}
			TaskAbility::DueTime => Some("a date field holds a day"),
			TaskAbility::Remove => Some(
				"no call of its REST API deletes an issue, which only an \
				 administrator does, in a browser and for good",
			),
			TaskAbility::Keyed => Some("no request key is documented"),
			TaskAbility::Assign
			| TaskAbility::ManyAssignees
			| TaskAbility::Due
			| TaskAbility::Description => None,
		}
	}

	/// Every repository that has issues, archived ones left out.
	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			let page = this.repositories(page.as_ref()).await?;
			Paged {
				items: page
					.items
					.iter()
					.filter(|repository| {
						repository.has_issues && !repository.archived
					})
					.map(WireRepository::board)
					.collect::<Result<_>>()?,
				next: page.next,
			}
			.xok()
		})
	}

	/// The same for every repository, so nothing is asked.
	fn statuses(&self, _: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		Box::pin(async {
			IssueState::ALL
				.into_iter()
				.map(IssueState::status)
				.collect()
		})
	}

	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			this.assignable(&RepositoryName::of(&board)?)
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
			let repository = RepositoryName::of(&query.board)?;
			let page = this
				.issues(&repository, query.open_only, page.as_ref())
				.await?;
			Paged {
				items: this.tracked(&query.board, &page.items).await?,
				next: page.next,
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(issue) = this.issue(&IssueName::of(&task)?).await? else {
				return None.xok();
			};
			this.tracked(task.board(), &[issue]).await?.pop().xok()
		})
	}

	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move { this.create_issue(task).await })
	}

	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let changed = this.change(&IssueName::of(&task)?, op).await?;
			this.tracked(task.board(), &[changed])
				.await?
				.remove(0)
				.xok()
		})
	}

	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move {
			let name = IssueName::of(&task)?;
			let request = Request::get(name.path(""))
				.with_header_raw("accept", WireIssue::TEXT);
			this.find::<WireIssue>(
				"read description",
				&name.repository,
				request,
			)
			.await?
			.ok_or_else(|| {
				this.error(
					"read description",
					ApiFailureKind::NotFound,
					format!("there is no issue `{task}`"),
				)
			})?
			.body_text
			.unwrap_or_default()
			.xok()
		})
	}
}
