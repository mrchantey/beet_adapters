//! monday's items as the tasks of [`TaskProvider`].
use crate::client::*;
use crate::documents::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl MondayClient {
	/// Every user of the account by
	/// [users](https://developer.monday.com/api-reference/reference/users), those
	/// deactivated left out.
	async fn users(&self) -> Result<Vec<WireNamed>> {
		let mut users = Vec::new();
		for page in 1_i64.. {
			let answer = self
				.ask::<WireUsers>(
					documents::LIST_USERS,
					value!({ "limit": (Self::PAGE), "page": page }),
					Resend::Safe,
				)
				.await?
				.users;
			let is_last = (answer.len() as i64) < Self::PAGE;
			users.extend(answer);
			if is_last {
				break;
			}
		}
		users.xok()
	}

	/// An empty name is kept as it was, and answered as if it were not.
	fn check_title(title: &str) -> Result {
		match title.trim().is_empty() {
			true => bevybail!("a task needs a title"),
			false => OK,
		}
	}
}

impl TaskProvider for MondayClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::DoneFlag => Some("its label says whether it is done"),
			TaskAbility::Assign
			| TaskAbility::ManyAssignees
			| TaskAbility::Due
			| TaskAbility::DueTime
			| TaskAbility::Description
			| TaskAbility::Remove
			| TaskAbility::Keyed => None,
		}
	}

	/// By [boards](https://developer.monday.com/api-reference/reference/boards),
	/// a cursor being the number of a page.
	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			let page = match &page {
				Some(page) => page.as_str().parse::<i64>()?,
				None => 1,
			};
			let boards = this
				.ask::<WireBoards>(
					documents::LIST_BOARDS,
					value!({ "limit": (Self::PAGE), "page": page }),
					Resend::Safe,
				)
				.await?
				.boards;
			let is_last = (boards.len() as i64) < Self::PAGE;
			Paged {
				items: boards
					.into_iter()
					.filter(|board| board.is_tasks() && !board.is_multi_level())
					.map(|board| {
						TaskBoard {
							id: TaskBoardId::parse(&board.id)?,
							name: board.name,
						}
						.xok()
					})
					.collect::<Result<_>>()?,
				next: (!is_last)
					.then(|| PageCursor::new((page + 1).to_string())),
			}
			.xok()
		})
	}

	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		let this = self.clone();
		Box::pin(async move { this.board(&board).await?.statuses() })
	}

	/// Everyone in the account, then its teams, since who a task may be
	/// assigned to is not told for each board.
	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			MondayId::check("board", board.as_str())?;
			let users = this.users().await?;
			let teams = this
				.ask::<WireTeams>(
					documents::LIST_TEAMS,
					value!({}),
					Resend::Safe,
				)
				.await?
				.teams;
			let users = users
				.iter()
				.map(|user| WirePerson::user(user).assignee(user.name.clone()));
			let teams = teams
				.iter()
				.map(|team| WirePerson::team(team).assignee(team.name.clone()));
			users.chain(teams).collect()
		})
	}

	fn tasks(
		&self,
		query: TaskQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			let (columns, page) = this.items(&query, page.as_ref()).await?;
			let names = this.names(&columns, &page.items).await?;
			Paged {
				items: page
					.items
					.iter()
					.map(|item| {
						columns.tracked(item, |person| names.of(person))
					})
					.collect::<Result<_>>()?,
				next: page.cursor.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			match this.item(&task).await? {
				Some((columns, item)) => {
					this.tracked(&columns, item).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	/// By
	/// [create an item](https://developer.monday.com/api-reference/reference/items#create-an-item),
	/// in the board's first group.
	fn create(&self, task: NewTask, token: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			Self::check_title(&task.title)?;
			// 1. what its columns are to hold
			let columns = this.board(&task.board).await?;
			let mut values = Vec::new();
			if let Some(status) = &task.status {
				values.push(columns.write_status(status)?);
			}
			if task.due.is_some() {
				values.push(columns.write_due(task.due)?);
			}
			if !task.assignees.is_empty() {
				values.push(columns.write_assignees(&task.assignees)?);
			}
			// 2. the task
			let made = this
				.ask_once::<WireWritten>(
					documents::CREATE_TASK,
					value!({
						"board": (task.board.as_str()),
						"title": (task.title),
						"values": (Self::values(values)),
					}),
					&token,
				)
				.await?
				.task
				.ok_or_else(|| bevyhow!("monday answered no task it made"))?;
			// 3. its description, which is no column
			if let Some(text) = task.description.filter(|text| !text.is_empty())
			{
				this.describe_item(&made.id, &text).await?;
			}
			this.tracked(&columns, made).await
		})
	}

	/// By
	/// [change multiple column values](https://developer.monday.com/api-reference/reference/columns#change-multiple-column-values),
	/// a title being the value of a column as well.
	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let (columns, item) = this.require_item(&task).await?;
			let value: (SmolStr, Json) = match op {
				TaskOp::SetTitle(title) => {
					Self::check_title(&title)?;
					("name".into(), json!(title))
				}
				TaskOp::SetStatus(status) => columns.write_status(&status)?,
				TaskOp::SetDone(done) => {
					// one that says so already keeps its label
					let held = columns.tracked(&item, |_| default())?;
					if held.done == done {
						return this.tracked(&columns, item).await;
					}
					columns.write_done(done)?
				}
				TaskOp::SetDue(due) => columns.write_due(due)?,
				TaskOp::SetAssignees(assignees) => {
					columns.write_assignees(&assignees)?
				}
			};
			let changed = this.change(&task, [value]).await?;
			this.tracked(&columns, changed).await
		})
	}

	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move { this.description_of(&task).await })
	}

	/// To its board's archive, by
	/// [archive an item](https://developer.monday.com/api-reference/reference/items#archive-item),
	/// where it is kept until somebody restores it.
	fn remove(&self, task: TaskRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (_, item) = this.require_item(&task).await?;
			let answer = this
				.ask::<Json>(
					documents::ARCHIVE_TASK,
					value!({ "item": (item.id) }),
					Resend::Safe,
				)
				.await;
			// one gone already is as asked
			Self::found(answer)?;
			OK
		})
	}
}
