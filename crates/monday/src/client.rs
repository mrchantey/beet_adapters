//! [`MondayClient`], the GraphQL API as one account asks it.
use crate::columns::*;
use crate::documents::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What [`Monday`] asks through, shared by its contract and its feeds.
#[derive(Debug, Clone)]
pub(crate) struct MondayClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
	pub columns: ColumnPicks,
}

impl ProductProvider for MondayClient {
	fn id(&self) -> &'static str { Monday::ID }
	fn describe(&self) -> String { format!("monday as `{}`", self.account) }
}

/// What everybody a page of tasks is assigned to is called.
#[derive(Debug, Default)]
pub(crate) struct AssigneeNames {
	/// An agent among them.
	users: HashMap<SmolStr, SmolStr>,
	teams: HashMap<SmolStr, SmolStr>,
}

impl AssigneeNames {
	/// The name of `person`, their id where the account no longer says.
	pub fn of(&self, person: &WirePerson) -> SmolStr {
		match person.is_team() {
			true => &self.teams,
			false => &self.users,
		}
		.get(&person.id)
		.unwrap_or(&person.id)
		.clone()
	}
}

impl MondayClient {
	/// How many items a page holds, of the 500 that one may, by
	/// [items page](https://developer.monday.com/api-reference/reference/items-page).
	pub const ITEMS: i64 = 200;
	/// How many boards or users a page holds.
	pub const PAGE: i64 = 200;

	/// Ask `document`, whose answer is taken whole or not at all: monday
	/// answers what it can beside what it refused, which would otherwise read
	/// as there being no more.
	pub async fn ask<T: DeserializeOwned>(
		&self,
		document: Document,
		variables: Value,
		resend: Resend,
	) -> Result<T> {
		let client = GraphQlClient {
			api: self.api.clone(),
			path: default(),
		};
		let reply = client
			.send::<T>(document.operation, document.text, variables, resend)
			.await?;
		match reply.refused.into_iter().next() {
			Some(failure) => Err(Self::refusal(document, failure)),
			None => reply.data.xok(),
		}
	}

	/// [`Self::ask`] to write once under `token`, by
	/// [idempotency](https://developer.monday.com/api-reference/docs/idempotency),
	/// which holds the answer to a key for half an hour.
	pub async fn ask_once<T: DeserializeOwned>(
		&self,
		document: Document,
		variables: Value,
		token: &CallToken,
	) -> Result<T> {
		const KEPT: Duration = Duration::from_secs(30 * 60);
		let keyed = Self {
			api: self.api.clone().with_header(
				"idempotency-key",
				&token.vendor_key().to_string(),
			),
			..self.clone()
		};
		let until = Timestamp::now() + KEPT;
		keyed
			.ask(document, variables, Resend::Keyed { until })
			.await
	}

	fn refusal(document: Document, failure: ApiFailure) -> BevyError {
		ApiError {
			product: Monday::ID.into(),
			action: document.operation.into(),
			failure,
		}
		.into()
	}

	/// What stands for a refusal where monday answers an empty list for what
	/// is not there.
	fn missing(document: Document, what: String) -> BevyError {
		let failure = ApiFailure::new(ApiFailureKind::NotFound, what);
		Self::refusal(document, failure)
	}

	/// `None` for what is not there.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// The columns of the one board asked for.
	///
	/// # Errors
	/// Errors where there is none, or one whose tasks could not be written.
	fn columns_of(
		&self,
		document: Document,
		board: &str,
		answered: &[WireBoard],
	) -> Result<BoardColumns> {
		let Some(found) = answered.first() else {
			return Err(Self::missing(
				document,
				format!("there is no board `{board}`"),
			));
		};
		if !found.is_tasks() {
			bevybail!("`{board}` is a {}, not a board of tasks", found.kind);
		}
		if found.is_multi_level() {
			bevybail!(
				"`{board}` is a multi-level board, whose items take their \
				 statuses from those within them"
			);
		}
		BoardColumns::new(found, &self.columns)
	}

	pub async fn board(&self, board: &TaskBoardId) -> Result<BoardColumns> {
		let board = MondayId::check("board", board.as_str())?;
		let answer = self
			.ask::<WireBoards>(
				documents::READ_BOARD,
				value!({ "board": board }),
				Resend::Safe,
			)
			.await?;
		self.columns_of(documents::READ_BOARD, board, &answer.boards)
	}

	/// A page of the items of a board, with its columns.
	pub async fn items(
		&self,
		query: &TaskQuery,
		page: Option<&PageCursor>,
	) -> Result<(BoardColumns, WirePage<WireItem>)> {
		let board = MondayId::check("board", query.board.as_str())?;
		// 1. from where the last left off
		if let Some(page) = page {
			let answer = self
				.ask::<WireMoreTasks>(
					documents::LIST_MORE_TASKS,
					value!({
						"board": board,
						"limit": (Self::ITEMS),
						"cursor": (page.as_str()),
					}),
					Resend::Safe,
				)
				.await?;
			let columns = self.columns_of(
				documents::LIST_MORE_TASKS,
				board,
				&answer.boards,
			)?;
			return (columns, answer.next_items_page).xok();
		}
		// 2. the first, by the labels that say done
		let rule = match query.open_only {
			true => self.board(&query.board).await?.open_rule(),
			false => None,
		};
		let mut answer = self
			.ask::<WireBoards>(
				documents::LIST_TASKS,
				value!({
					"board": board,
					"limit": (Self::ITEMS),
					"query": (rule.map_or(Value::Null, |rule| {
						value!({ "rules": [rule] })
					})),
				}),
				Resend::Safe,
			)
			.await?;
		let columns =
			self.columns_of(documents::LIST_TASKS, board, &answer.boards)?;
		let items =
			answer.boards.remove(0).items_page.ok_or_else(|| {
				bevyhow!("monday answered a board with no page")
			})?;
		(columns, items).xok()
	}

	/// A task and the columns of its board, `None` where the board has it no
	/// more.
	pub async fn item(
		&self,
		task: &TaskRef,
	) -> Result<Option<(BoardColumns, WireItem)>> {
		let board = MondayId::check("board", task.board().as_str())?;
		let id = MondayId::check("task", task.id().as_str())?;
		let answer = self
			.ask::<WireFoundTask>(
				documents::READ_TASK,
				value!({ "board": board, "item": id }),
				Resend::Safe,
			)
			.await;
		let Some(answer) = Self::found(answer)? else {
			return None.xok();
		};
		let found = answer
			.items
			.into_iter()
			.find(|item| item.board.id == board && item.state == "active");
		let Some(found) = found else {
			return None.xok();
		};
		let columns =
			self.columns_of(documents::READ_TASK, board, &answer.boards)?;
		Some((columns, found)).xok()
	}

	/// Refuse a task its board has not got, which a write would otherwise
	/// change where it is.
	pub async fn require_item(
		&self,
		task: &TaskRef,
	) -> Result<(BoardColumns, WireItem)> {
		self.item(task)
			.await?
			.ok_or_else(|| bevyhow!("there is no task `{task}`"))
	}

	/// Write `values` over those of a task, each the id of a column and what it
	/// is to hold, answering it as it now is. It lands the same however often it
	/// is asked.
	pub async fn change(
		&self,
		task: &TaskRef,
		values: impl IntoIterator<Item = (SmolStr, Json)>,
	) -> Result<WireItem> {
		self.ask::<WireWritten>(
			documents::CHANGE_TASK,
			value!({
				"board": (task.board().as_str()),
				"item": (task.id().as_str()),
				"values": (Self::values(values)),
			}),
			Resend::Safe,
		)
		.await?
		.task
		.ok_or_else(|| bevyhow!("monday answered no task for `{task}`"))
	}

	/// The values of several columns, as a write takes them.
	pub fn values(values: impl IntoIterator<Item = (SmolStr, Json)>) -> String {
		values
			.into_iter()
			.map(|(column, value)| (column.to_string(), value))
			.collect::<serde_json::Map<_, _>>()
			.xmap(Json::Object)
			.to_string()
	}

	/// What everybody `items` are assigned to is called, an item naming them by
	/// id alone. Nobody at all is not asked for.
	pub async fn names(
		&self,
		columns: &BoardColumns,
		items: &[WireItem],
	) -> Result<AssigneeNames> {
		let ids = |is_team: bool| {
			items
				.iter()
				.flat_map(|item| columns.people_of(item))
				.filter(|person| person.is_team() == is_team)
				.map(|person| person.id.clone())
				.collect::<HashSet<_>>()
				.into_iter()
				.map(Value::from)
				.collect::<Vec<_>>()
		};
		let (users, teams) = (ids(false), ids(true));
		if users.is_empty() && teams.is_empty() {
			return AssigneeNames::default().xok();
		}
		// the most users one request may name
		const LIMIT: i64 = 1_000;
		let answer = self
			.ask::<WireNames>(
				documents::NAME_ASSIGNEES,
				value!({
					"has_users": (!users.is_empty()),
					"has_teams": (!teams.is_empty()),
					"users": (Value::List(users)),
					"teams": (Value::List(teams)),
					"limit": LIMIT,
				}),
				Resend::Safe,
			)
			.await?;
		let named = |people: Vec<WireNamed>| {
			people
				.into_iter()
				.map(|person| (person.id, person.name))
				.collect()
		};
		AssigneeNames {
			users: named(answer.users),
			teams: named(answer.teams),
		}
		.xok()
	}

	/// The one task `item` is.
	pub async fn tracked(
		&self,
		columns: &BoardColumns,
		item: WireItem,
	) -> Result<TrackedTask> {
		let names = self.names(columns, core::slice::from_ref(&item)).await?;
		columns.tracked(&item, |person| names.of(person))
	}

	/// What is written of a task, without its formatting.
	pub async fn description_of(&self, task: &TaskRef) -> Result<String> {
		let id = MondayId::check("task", task.id().as_str())?;
		self.ask::<WireDescribedItems>(
			documents::READ_DESCRIPTION,
			value!({ "item": id }),
			Resend::Safe,
		)
		.await?
		.items
		.into_iter()
		.find(|item| item.board.id == task.board().as_str())
		.ok_or_else(|| bevyhow!("there is no task `{task}`"))?
		.description
		.map(|description| description.text())
		.unwrap_or_default()
		.xok()
	}

	/// Write a task's description in place of any there was, by
	/// [set item description content](https://developer.monday.com/api-reference/reference/items#set-item-description-content),
	/// which reads it as Markdown.
	pub async fn describe_item(&self, id: &str, text: &str) -> Result {
		let outcome = self
			.ask::<WireDescribeAnswer>(
				documents::DESCRIBE_TASK,
				value!({ "item": id, "markdown": text }),
				Resend::Safe,
			)
			.await?
			.set_item_description_content;
		match outcome.success {
			true => OK,
			false => bevybail!(
				"the task `{id}` is made and its description is not: {}",
				outcome.error.unwrap_or_default()
			),
		}
	}

	/// A page of the items of `board` changed at or after `since`, by no more
	/// than when they were. Every one for `None`.
	///
	/// monday filters by when an item changed only by whole days in the user's
	/// own zone, so it is asked for the newest and no more once one is older.
	/// It sorts within each group, so each is followed by a cursor of its own,
	/// the next page holding those not yet read, a line each.
	pub async fn changed(
		&self,
		board: &str,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		// 1. the next page of one group, or the first of each
		let (answers, mut cursors) = match page {
			Some(page) => {
				let mut cursors = page
					.as_str()
					.split('\n')
					.map(SmolStr::new)
					.collect::<Vec<_>>();
				let cursor = cursors.remove(0);
				let answer = self
					.ask::<WireMoreChanged>(
						documents::LIST_MORE_CHANGED,
						value!({
							"limit": (Self::ITEMS),
							"cursor": (cursor.as_str()),
						}),
						Resend::Safe,
					)
					.await?;
				(vec![answer.next_items_page], cursors)
			}
			None => {
				let groups = self
					.ask::<WireChangedBoards>(
						documents::LIST_CHANGED,
						value!({
							"board": board,
							"limit": (Self::ITEMS),
							"query": { "order_by": [{
								"column_id": "__last_updated__",
								"direction": "desc",
							}] },
						}),
						Resend::Safe,
					)
					.await?
					.boards
					.into_iter()
					.next()
					.ok_or_else(|| {
						Self::missing(
							documents::LIST_CHANGED,
							format!("there is no board `{board}`"),
						)
					})?
					.groups
					.into_iter()
					.map(|group| group.items_page)
					.collect::<Vec<_>>();
				(groups, Vec::new())
			}
		};
		// 2. those new enough, going on in a group whose whole page was
		let mut items = Vec::new();
		for answer in answers {
			let mut is_all_new = true;
			for item in answer.items {
				let modified = WireTime::read(&item.updated_at)?;
				match since.is_none_or(|since| modified >= since) {
					true => items.push(ModifiedItem {
						id: format!("{board}:{}", item.id).into(),
						modified,
					}),
					false => is_all_new = false,
				}
			}
			cursors.extend(answer.cursor.filter(|_| is_all_new));
		}
		Paged {
			next: (!cursors.is_empty())
				.then(|| PageCursor::new(cursors.join("\n"))),
			items,
		}
		.xok()
	}
}
