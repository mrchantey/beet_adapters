//! The pages of a data source that has a status, as the tasks of
//! [`TaskProvider`].
use crate::board::*;
use crate::client::*;
use crate::column::*;
use crate::tables::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl NotionClient {
	/// The most blocks a page is made with.
	const BLOCKS: usize = 100;

	pub async fn board(&self, board: &str) -> Result<BoardProperties> {
		BoardProperties::new(self.source(board).await?, &self.picks)
	}

	/// The task, which is of its board and not in the trash.
	async fn required_task(&self, task: &TaskRef) -> Result<WirePage> {
		self.page(task.board().as_str(), task.id().as_str())
			.await?
			.ok_or_else(|| {
				bevyhow!(
					"there is no task `{}` on the board `{}`",
					task.id(),
					task.board()
				)
			})
	}

	/// `text` as the blocks of a page, a paragraph for each line.
	fn paragraphs(text: &str) -> Result<Vec<Json>> {
		let lines = text.split('\n').collect::<Vec<_>>();
		// lines past as many as there may be blocks share them
		lines
			.chunks(lines.len().div_ceil(Self::BLOCKS))
			.map(|lines| {
				json!({
					"object": "block",
					"type": "paragraph",
					"paragraph": {
						"rich_text":
							PropertyColumn::write_text(&lines.join("\n"))?,
					},
				})
				.xok()
			})
			.collect()
	}
}

impl TaskProvider for NotionClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::DoneFlag => Some("its status says whether it is done"),
			TaskAbility::Keyed => {
				Some("Notion keeps no key a page is made under")
			}
			TaskAbility::Assign
			| TaskAbility::ManyAssignees
			| TaskAbility::Due
			| TaskAbility::DueTime
			| TaskAbility::Description
			| TaskAbility::Remove => None,
		}
	}

	/// Every one at once.
	fn boards(&self, _: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			Paged {
				items: this
					.all_sources()
					.await?
					.iter()
					.filter(|source| BoardProperties::is_board(source))
					.map(|source| {
						TaskBoard {
							id: TaskBoardId::parse(&source.id)?,
							name: source.name().into(),
						}
						.xok()
					})
					.collect::<Result<_>>()?,
				next: None,
			}
			.xok()
		})
	}

	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		let this = self.clone();
		Box::pin(async move { this.board(board.as_str()).await?.statuses() })
	}

	/// Everyone in the workspace, since who a page may be assigned to is not
	/// told for each data source.
	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			NotionId::check("board", board.as_str())?;
			this.users()
				.await?
				.iter()
				.map(AssignedPerson::assignee)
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
			let since = page.as_ref().map(PageMinute::read).transpose()?;
			let board = this.board(query.board.as_str()).await?;
			let (pages, next) = this
				.pages(
					&PageQuery {
						source: query.board.as_str().into(),
						properties: board.names(),
						filters: board
							.open_filter()
							.filter(|_| query.open_only)
							.into_iter()
							.collect(),
						time: PageTime::Created,
					},
					since,
				)
				.await?;
			let mut items = Vec::with_capacity(pages.len());
			for page in pages {
				items.push(board.tracked(&this.completed(page).await?)?);
			}
			Paged {
				items,
				next: next.map(PageMinute::write),
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			let (board, id) = (task.board().as_str(), task.id().as_str());
			let Some(page) = this.page(board, id).await? else {
				return None.xok();
			};
			this.board(board).await?.tracked(&page).map(Some)
		})
	}

	/// As a page of the data source, its description the page's own text.
	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let board = this.board(task.board.as_str()).await?;
			let mut values = vec![board.write_title(&task.title)?];
			if let Some(status) = &task.status {
				values.push(board.write_status(status)?);
			}
			if task.due.is_some() {
				values.push(board.write_due(task.due)?);
			}
			if !task.assignees.is_empty() {
				values.push(board.write_assignees(&task.assignees)?);
			}
			let body = match &task.description {
				Some(text) if !text.is_empty() => Self::paragraphs(text)?,
				_ => default(),
			};
			let page = this
				.create_page(task.board.as_str(), Self::object(values), body)
				.await?;
			board.tracked(&page)
		})
	}

	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let board = this.board(task.board().as_str()).await?;
			let page = this.required_task(&task).await?;
			let value = match op {
				TaskOp::SetTitle(title) => board.write_title(&title)?,
				TaskOp::SetStatus(status) => board.write_status(&status)?,
				TaskOp::SetDone(done) => {
					// one that says so already keeps its status
					let held = board.tracked(&page)?;
					if held.done == done {
						return held.xok();
					}
					board.write_done(done)?
				}
				TaskOp::SetDue(due) => board.write_due(due)?,
				TaskOp::SetAssignees(assignees) => {
					board.write_assignees(&assignees)?
				}
			};
			let body = json!({ "properties": Self::object([value]) });
			let page = this.update_page(&page.id, body).await?;
			board.tracked(&page)
		})
	}

	/// The words of the page, a line for each block.
	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move {
			let page = this.required_task(&task).await?;
			this.lines(page.id).await?.join("\n").xok()
		})
	}

	/// To the trash, by
	/// [trash a page](https://developers.notion.com/reference/trash-page),
	/// from which it can be restored.
	fn remove(&self, task: TaskRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let page = this.any_page(task.id().as_str()).await?;
			if !Self::is_of(&page, task.board().as_str()) {
				bevybail!(
					"`{}` is no task of the board `{}`",
					task.id(),
					task.board()
				);
			}
			this.trash(&page).await
		})
	}
}
