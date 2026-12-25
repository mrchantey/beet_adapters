//! Cards as the tasks of [`TaskProvider`].
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl TaskProvider for TrelloClient {
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
		match ability {
			TaskAbility::Keyed => Some("no request key is documented"),
			TaskAbility::DoneFlag
			| TaskAbility::Assign
			| TaskAbility::ManyAssignees
			| TaskAbility::Due
			| TaskAbility::DueTime
			| TaskAbility::Description
			| TaskAbility::Remove => None,
		}
	}

	/// By
	/// [boards of a member](https://developer.atlassian.com/cloud/trello/rest/api-group-members/#api-members-id-boards-get),
	/// all of them at once.
	fn boards(&self, _: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get("members/me/boards")
				.with_param("filter", "open")
				.with_param("fields", "id,name");
			this.api
				.send("list boards", request, Resend::Safe)
				.await?
				.json::<Vec<WireBoard>>()?
				.into_iter()
				.map(|board| {
					TaskBoard {
						id: TaskBoardId::parse(&board.id)?,
						name: board.name,
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()
				.map(Paged::whole)
		})
	}

	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
		let this = self.clone();
		Box::pin(async move {
			let board = TrelloId::check("board", board.as_str())?;
			WireStatuses::of(&this.lists(board, "open").await?)
		})
	}

	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let this = self.clone();
		Box::pin(async move {
			let board = TrelloId::check("board", board.as_str())?;
			this.members(board)
				.await?
				.iter()
				.map(WireMember::assignee)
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
			let board = TrelloId::check("board", query.board.as_str())?;
			let cards = this.cards(board, page.as_ref()).await?;
			// read after them, so the list of each is among these
			let lists = this.lists(board, "all").await?;
			Paged {
				items: cards
					.items
					.iter()
					.filter(|card| !query.open_only || !card.due_complete)
					.map(|card| this.task(card, &lists, &card.members))
					.collect::<Result<_>>()?,
				next: cards.next,
			}
			.xok()
		})
	}

	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
		let this = self.clone();
		Box::pin(async move {
			this.shown(&task)
				.await?
				.map(|card| this.whole_task(&card))
				.transpose()
		})
	}

	/// By
	/// [create a card](https://developer.atlassian.com/cloud/trello/rest/api-group-cards/#api-cards-post).
	///
	/// All that the answer names is read before the card is made, so nothing
	/// can fail once it is.
	fn create(&self, task: NewTask, _: CallToken) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let board = TrelloId::check("board", task.board.as_str())?;
			// 1. what it goes in, and whose it is
			let lists = this.lists(board, "open").await?;
			let list = match &task.status {
				Some(status) => WireStatuses::find(&lists, status)?,
				None => lists.first().ok_or_else(|| {
					bevyhow!(
						"the board `{board}` has no list for a card to go in"
					)
				})?,
			};
			let members = match task.assignees.is_empty() {
				true => Vec::new(),
				false => this.members(board).await?,
			};
			// 2. the card
			let mut card = json!({
				"idList": list.id,
				"name": task.title,
				"desc": task.description.unwrap_or_default(),
				"idMembers": task.assignees,
			});
			if let Some(due) = &task.due {
				card["due"] = json!(this.days.write(due)?.format_iso8601());
			}
			let request = Request::post("cards").with_json_body(&card)?;
			let made = this
				.api
				.send("create card", request, Resend::Once {
					look: "look on the board",
				})
				.await?
				.json::<WireCard>()?;
			this.task(&made, &lists, &members)
		})
	}

	/// By
	/// [update a card](https://developer.atlassian.com/cloud/trello/rest/api-group-cards/#api-cards-id-put),
	/// each field set to what it is to be.
	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let this = self.clone();
		Box::pin(async move {
			let (action, fields) = match op {
				TaskOp::SetTitle(title) => {
					("retitle card", json!({ "name": title }))
				}
				TaskOp::SetStatus(status) => {
					// a list of another board would take the card there
					let board =
						TrelloId::check("board", task.board().as_str())?;
					let lists = this.lists(board, "open").await?;
					let list = WireStatuses::find(&lists, &status)?;
					("move card", json!({ "idList": list.id }))
				}
				TaskOp::SetDone(done) => {
					("mark card done", json!({ "dueComplete": done }))
				}
				TaskOp::SetDue(due) => {
					let due = due
						.map(|due| this.days.write(&due))
						.transpose()?
						.map(|due| due.format_iso8601());
					("set when a card is due", json!({ "due": due }))
				}
				TaskOp::SetAssignees(assignees) => {
					("assign card", json!({ "idMembers": assignees }))
				}
			};
			this.set(action, task.id().as_str(), &fields).await?;
			// the answer names neither its list nor its members
			let card =
				this.card(task.id().as_str()).await?.ok_or_else(|| {
					bevyhow!("task `{task}` was changed and is now gone")
				})?;
			this.whole_task(&card)
		})
	}

	/// Markdown at Trello, its marks dropped here.
	fn description(&self, task: TaskRef) -> Reply<String> {
		let this = self.clone();
		Box::pin(async move {
			let card = this
				.shown(&task)
				.await?
				.ok_or_else(|| bevyhow!("there is no task `{task}`"))?;
			PostMarkup::parse(&card.desc).text.xok()
		})
	}

	/// Archived, a deleted card being gone for good.
	fn remove(&self, task: TaskRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			this.set(
				"archive card",
				task.id().as_str(),
				&json!({ "closed": true }),
			)
			.await
		})
	}
}

/// The lists of a board as its statuses.
struct WireStatuses;

impl WireStatuses {
	fn of(lists: &[WireList]) -> Result<Vec<TaskStatus>> {
		lists.iter().map(WireList::status).collect()
	}

	/// The one of `lists` a status names.
	fn find<'a>(
		lists: &'a [WireList],
		wanted: &TaskStatusId,
	) -> Result<&'a WireList> {
		match lists.iter().find(|list| list.id == wanted.as_str()) {
			Some(list) => list.xok(),
			None => Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable: Self::of(lists)?,
			}
			.into()),
		}
	}
}
