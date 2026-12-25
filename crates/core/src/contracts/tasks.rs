//! Tasks: the boards of a tracker, ie Trello, Asana, Jira, monday or Notion.
use crate::prelude::*;
use beet::prelude::*;

vendor_ids! {
	pub struct TaskBoardId;
	pub struct TaskId;
	pub struct TaskStatusId;
	pub struct AssigneeId;
}

/// The boards one account reaches.
pub trait TaskProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: TaskAbility) -> Option<&'static str>;

	/// The boards this account reaches that hold tasks.
	fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>>;
	/// In the board's order.
	fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>>;
	/// In no promised order, archived ones left out.
	fn tasks(
		&self,
		query: TaskQuery,
		page: Option<PageCursor>,
	) -> Reply<Paged<TrackedTask>>;
	fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>>;
	fn create(&self, task: NewTask, token: CallToken) -> Reply<TrackedTask>;
	/// Apply one change, answering the task as it now is.
	fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask>;

	// by ability

	fn assignees(&self, board: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
		let _ = board;
		Unsupported::reply(self, TaskAbility::Assign)
	}
	/// Plain text, its formatting dropped.
	fn description(&self, task: TaskRef) -> Reply<String> {
		let _ = task;
		Unsupported::reply(self, TaskAbility::Description)
	}
	/// Put it where its tracker can still restore it from.
	fn remove(&self, task: TaskRef) -> Reply {
		let _ = task;
		Unsupported::reply(self, TaskAbility::Remove)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum TaskAbility {
	/// Done is kept on the task, apart from its status.
	DoneFlag,
	/// Given to somebody, which a list of one person's own has nobody for.
	Assign,
	/// Given to several at once.
	ManyAssignees,
	/// Due on a day, which a tracker may keep none of.
	Due,
	/// Due at a time, not only on a day.
	DueTime,
	/// Read, and written at create.
	Description,
	Remove,
	/// The vendor itself honors the token of a create.
	Keyed,
}

/// A Trello board, an Asana or Jira project, a monday board, a Notion data
/// source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TaskBoard {
	pub id: TaskBoardId,
	pub name: String,
}

/// In a route, `<board>:<id>`, so a board id holds no `:`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(try_from = "TaskRefFields")]
pub struct TaskRef {
	board: TaskBoardId,
	id: TaskId,
}

/// A Trello list, an Asana section, a monday label, a Jira status, a Notion
/// option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TaskStatus {
	pub id: TaskStatusId,
	pub name: SmolStr,
	/// Whether a task here is done, `None` where the task says so itself.
	pub done: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TrackedTask {
	pub task: TaskRef,
	pub title: String,
	pub status: Option<TaskStatus>,
	pub done: bool,
	pub due: Option<PrecisionDate>,
	pub assignees: Vec<TaskAssignee>,
	pub modified: Timestamp,
	pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TaskAssignee {
	pub id: AssigneeId,
	pub name: SmolStr,
	pub kind: AssigneeKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum AssigneeKind {
	Person,
	Agent,
	Team,
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TaskQuery {
	pub board: TaskBoardId,
	pub open_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NewTask {
	pub board: TaskBoardId,
	pub title: String,
	#[serde(default)]
	pub description: Option<String>,
	/// The board's own first where `None`.
	#[serde(default)]
	pub status: Option<TaskStatusId>,
	#[serde(default)]
	pub due: Option<PrecisionDate>,
	#[serde(default)]
	pub assignees: Vec<AssigneeId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TaskOp {
	SetTitle(String),
	SetStatus(TaskStatusId),
	SetDone(bool),
	/// `None` clears it.
	SetDue(Option<PrecisionDate>),
	/// Replaces everyone assigned.
	SetAssignees(Vec<AssigneeId>),
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TaskError {
	#[error(
		"the task cannot go straight to status `{wanted}`, only to: {}",
		TaskStatus::names(.reachable)
	)]
	StatusUnreachable {
		wanted: TaskStatusId,
		reachable: Vec<TaskStatus>,
	},
	/// Several statuses mean done, or not done.
	#[error("name one status, several fit: {}", TaskStatus::names(.choices))]
	AmbiguousStatus { choices: Vec<TaskStatus> },
	#[error("the board also requires: {}", .fields.join(", "))]
	FieldsRequired { fields: Vec<SmolStr> },
}

contract_handle! {
	/// The task tracker of the product it was landed by.
	pub struct TaskTracker(TaskProvider, TaskAbility);
	fn boards(page: Option<PageCursor>) -> Paged<TaskBoard>;
	fn statuses(board: TaskBoardId) -> Vec<TaskStatus>;
	fn assignees(board: TaskBoardId) -> Vec<TaskAssignee>, needs Assign;
	fn tasks(query: TaskQuery, page: Option<PageCursor>) -> Paged<TrackedTask>;
	fn task(task: TaskRef) -> Option<TrackedTask>;
	fn description(task: TaskRef) -> String, needs Description;
	fn remove(task: TaskRef) -> (), needs Remove;
}

impl TaskTracker {
	/// [`TaskProvider::create`], once for each token.
	pub fn create(
		&self,
		task: NewTask,
		token: CallToken,
	) -> Reply<TrackedTask> {
		if let Err(err) = self.require_fields(
			task.description.is_some(),
			&task.due,
			&task.assignees,
		) {
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"tasks/create",
			token,
			task.clone(),
			move |token| provider.create(task, token),
			|created| {
				vec![
					created.task.board().clone().into(),
					created.task.id().clone().into(),
				]
			},
			move |ids| {
				Box::pin(async move {
					let [board, id] = ids.as_slice() else {
						bevybail!("the receipt names no task");
					};
					let task = TaskRef::new(
						TaskBoardId::parse(board)?,
						TaskId::parse(id)?,
					)?;
					reader.task(task.clone()).await?.ok_or_else(|| {
						bevyhow!("task `{task}` was created and is now gone")
					})
				})
			},
		)
	}

	/// [`TaskProvider::apply`].
	pub fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
		let fits = match &op {
			// none too, which would answer that a day kept elsewhere is gone
			TaskOp::SetDue(due) => self
				.require(TaskAbility::Due)
				.and_then(|_| self.require_fields(false, due, &[])),
			// nobody too, which would answer that anyone assigned is not
			TaskOp::SetAssignees(assignees) => self
				.require(TaskAbility::Assign)
				.and_then(|_| self.require_fields(false, &None, assignees)),
			TaskOp::SetTitle(_) | TaskOp::SetStatus(_) | TaskOp::SetDone(_) => {
				Ok(())
			}
		};
		if let Err(err) = fits {
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider.apply(task, op)
	}

	/// To the status of this name on its board, ignoring case.
	///
	/// # Errors
	/// Errors where the board has no such status, or several.
	pub async fn move_to(
		&self,
		task: TaskRef,
		name: &str,
	) -> Result<TrackedTask> {
		let statuses = self.statuses(task.board().clone()).await?;
		let mut found = statuses
			.iter()
			.filter(|status| status.name.to_lowercase() == name.to_lowercase())
			.cloned()
			.collect::<Vec<_>>();
		match found.len() {
			0 => bevybail!(
				"no status here is named `{name}`, only: {}",
				TaskStatus::names(&statuses)
			),
			1 => {
				self.apply(task, TaskOp::SetStatus(found.remove(0).id))
					.await
			}
			_ => Err(TaskError::AmbiguousStatus { choices: found }.into()),
		}
	}

	/// To the one assignable person of this name, in place of anyone assigned.
	///
	/// # Errors
	/// Errors where nobody assignable has the name, or several do.
	pub async fn assign(
		&self,
		task: TaskRef,
		name: &str,
	) -> Result<TrackedTask> {
		let assignees = self.assignees(task.board().clone()).await?;
		let mut found = assignees
			.iter()
			.filter(|assignee| {
				assignee.name.to_lowercase() == name.to_lowercase()
			})
			.map(|assignee| assignee.id.clone())
			.collect::<Vec<_>>();
		match found.len() {
			0 => bevybail!("nobody assignable here is named `{name}`"),
			1 => {
				self.apply(task, TaskOp::SetAssignees(vec![found.remove(0)]))
					.await
			}
			count => bevybail!(
				"{count} are named `{name}` here: assign one by their id"
			),
		}
	}

	/// Refuse a field the product would drop.
	fn require_fields(
		&self,
		has_description: bool,
		due: &Option<PrecisionDate>,
		assignees: &[AssigneeId],
	) -> Result<(), Unsupported> {
		if has_description {
			self.require(TaskAbility::Description)?;
		}
		if due.is_some() {
			self.require(TaskAbility::Due)?;
		}
		if due.is_some_and(|due| {
			due.precision() == DatePrecision::YearMonthDayTime
		}) {
			self.require(TaskAbility::DueTime)?;
		}
		if !assignees.is_empty() {
			self.require(TaskAbility::Assign)?;
		}
		if assignees.len() > 1 {
			self.require(TaskAbility::ManyAssignees)?;
		}
		Ok(())
	}
}

impl TaskRef {
	/// The task `id` of `board`.
	///
	/// # Errors
	/// Errors where the board's id holds a `:`, which would read back as
	/// another task.
	pub fn new(board: TaskBoardId, id: TaskId) -> Result<Self> {
		if board.as_str().contains(':') {
			bevybail!(
				"board `{board}` holds a `:`, which parts a board from its \
				 task in `<board>:<id>`"
			);
		}
		Self { board, id }.xok()
	}

	/// The board it is on.
	pub fn board(&self) -> &TaskBoardId { &self.board }

	/// Its id there.
	pub fn id(&self) -> &TaskId { &self.id }

	/// Parse `<board>:<id>`.
	pub fn parse(text: &str) -> Result<Self> {
		let (board, id) = text.split_once(':').ok_or_else(|| {
			bevyhow!("`{text}` is no task: write `<board>:<id>`")
		})?;
		Self::new(TaskBoardId::parse(board)?, TaskId::parse(id)?)
	}
}

/// A [`TaskRef`] as it is deserialized, before it is checked.
#[derive(Deserialize)]
struct TaskRefFields {
	board: TaskBoardId,
	id: TaskId,
}

impl TryFrom<TaskRefFields> for TaskRef {
	type Error = BevyError;
	fn try_from(fields: TaskRefFields) -> Result<Self> {
		Self::new(fields.board, fields.id)
	}
}

impl core::fmt::Display for TaskRef {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}:{}", self.board, self.id)
	}
}

impl TaskStatus {
	/// Their names, for an error listing them.
	fn names(statuses: &[Self]) -> String {
		statuses
			.iter()
			.map(|status| status.name.as_str())
			.collect::<Vec<_>>()
			.join(", ")
	}
}

impl Contract for TaskTracker {
	const PREFIX: &'static str = "tasks";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<TasksBoards>("tasks/boards"),
			Verb::read::<TasksStatuses>("tasks/statuses"),
			Verb::read::<TasksAssignees>("tasks/assignees"),
			Verb::read::<TasksList>("tasks/list"),
			Verb::read::<TasksGet>("tasks/get"),
			// a tracker tells people of each of these
			Verb::shared::<TasksCreate>("tasks/create")
				.shows(describe_new_task),
			Verb::shared::<TasksSetTitle>("tasks/set-title")
				.shows(describe_task),
			Verb::shared::<TasksSetStatus>("tasks/set-status")
				.shows(describe_status),
			Verb::shared::<TasksSetDone>("tasks/set-done").shows(describe_task),
			Verb::shared::<TasksSetDue>("tasks/set-due").shows(describe_task),
			Verb::shared::<TasksSetAssignees>("tasks/set-assignees")
				.shows(describe_assignees),
			Verb::shared::<TasksRemove>("tasks/remove").shows(describe_task),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn offers(&self, verb: &Verb) -> bool {
		match verb.name() {
			"tasks/assignees" | "tasks/set-assignees" => {
				self.supports(TaskAbility::Assign)
			}
			"tasks/set-due" => self.supports(TaskAbility::Due),
			"tasks/remove" => self.supports(TaskAbility::Remove),
			_ => true,
		}
	}
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The boards that hold tasks, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksBoards(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let boards = TaskTracker::of(&cx.caller)
		.await?
		.boards(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &boards)
}

/// The statuses of a board, in its order.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksStatuses(
	/// The board's id.
	#[param(path)]
	board: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let statuses = TaskTracker::of(&cx.caller)
		.await?
		.statuses(TaskBoardId::parse(&board)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &statuses)
}

/// Who a board's tasks can be assigned to.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksAssignees(
	/// The board's id.
	#[param(path)]
	board: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let assignees = TaskTracker::of(&cx.caller)
		.await?
		.assignees(TaskBoardId::parse(&board)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &assignees)
}

/// The tasks of a board, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksList(
	/// The board's id.
	#[param(path)]
	board: SmolStr,
	/// Leave out those done.
	#[param]
	open_only: bool,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let query = TaskQuery {
		board: TaskBoardId::parse(&board)?,
		open_only,
	};
	let tasks = TaskTracker::of(&cx.caller)
		.await?
		.tasks(query, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &tasks)
}

/// One task, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksGet(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let task = TaskTracker::of(&cx.caller)
		.await?
		.task(TaskRef::parse(&task)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &task)
}

/// What [`TasksCreate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksCreateInput {
	pub task: NewTask,
	/// Names this act, so asking again creates once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Create a task.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksCreate(
	cx: ActionContext<TasksCreateInput>,
) -> Result<MediaBytes> {
	let tracker = TaskTracker::of(&cx.caller).await?;
	let TasksCreateInput { task, token } = cx.input;
	let token = token.map_or_else(CallToken::mint, CallToken::new);
	let created = tracker.create(task, token).await?;
	MediaBytes::serialize(MediaType::Json, &created)
}

/// Retitle a task.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksSetTitle(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	/// Its new title.
	#[param]
	title: String,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	apply(&cx.caller, &task, TaskOp::SetTitle(title)).await
}

/// Move a task to another status.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksSetStatus(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	/// The status's id, as `tasks/statuses` lists it.
	#[param]
	status: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let op = TaskOp::SetStatus(TaskStatusId::parse(&status)?);
	apply(&cx.caller, &task, op).await
}

/// Mark a task done, or open again.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksSetDone(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	/// `false` opens it again (default `true`).
	#[param]
	done: Option<bool>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	apply(&cx.caller, &task, TaskOp::SetDone(done.unwrap_or(true))).await
}

/// Set when a task is due.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksSetDue(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	/// The day or time, ie `2026-07-01`. With none its due date is cleared.
	#[param]
	due: Option<PrecisionDate>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	apply(&cx.caller, &task, TaskOp::SetDue(due)).await
}

/// What [`TasksSetAssignees`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksSetAssigneesInput {
	pub task: TaskRef,
	/// Empty to assign nobody.
	pub assignees: Vec<AssigneeId>,
}

/// Assign a task to these and nobody else.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksSetAssignees(
	cx: ActionContext<TasksSetAssigneesInput>,
) -> Result<MediaBytes> {
	let tracker = TaskTracker::of(&cx.caller).await?;
	let TasksSetAssigneesInput { task, assignees } = cx.input;
	let task = tracker.apply(task, TaskOp::SetAssignees(assignees)).await?;
	MediaBytes::serialize(MediaType::Json, &task)
}

/// Remove a task to where its tracker can restore it from.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TasksRemove(
	/// The task, as `<board>:<id>`.
	#[param(path)]
	task: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	TaskTracker::of(&cx.caller)
		.await?
		.remove(TaskRef::parse(&task)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The board a call would create a task on and whom it would assign, for
/// whoever is asked to consent to it.
async fn describe_new_task(cx: ActionContext<Request>) -> Result<String> {
	let TasksCreateInput { task, .. } = cx.input.body.into_json().await?;
	let tracker = TaskTracker::of(&cx.caller).await?;
	let mut page = None;
	let board = loop {
		let boards = tracker.boards(page).await?;
		let found = boards
			.items
			.into_iter()
			.find(|board| board.id == task.board)
			.map(|board| board.name);
		if found.is_some() || boards.next.is_none() {
			break found;
		}
		page = boards.next;
	}
	.ok_or_else(|| bevyhow!("there is no board `{}`", task.board))?;
	let mut line = format!("`{}`, on the board `{board}`", task.title);
	if !task.assignees.is_empty() {
		let names =
			assignee_names(&tracker, &task.board, &task.assignees).await?;
		line.push_str(&format!(", assigned to {names}"));
	}
	line.xok()
}

/// The title of the task a call names, and where it now stands.
async fn describe_task(cx: ActionContext<Request>) -> Result<String> {
	let task = TaskRef::parse(&Verb::argument(&cx.input, "task")?)?;
	task_line(&TaskTracker::of(&cx.caller).await?, task).await
}

/// [`describe_task`], and the status it would move to.
async fn describe_status(cx: ActionContext<Request>) -> Result<String> {
	let task = TaskRef::parse(&Verb::argument(&cx.input, "task")?)?;
	let wanted = TaskStatusId::parse(&Verb::argument(&cx.input, "status")?)?;
	let tracker = TaskTracker::of(&cx.caller).await?;
	let statuses = tracker.statuses(task.board().clone()).await?;
	let status = statuses
		.iter()
		.find(|status| status.id == wanted)
		.ok_or_else(|| {
			bevyhow!(
				"no status here has the id `{wanted}`, only: {}",
				TaskStatus::names(&statuses)
			)
		})?;
	let line = task_line(&tracker, task).await?;
	format!("{line}, moved to `{}`", status.name).xok()
}

/// [`describe_task`], and whom it would be assigned to.
async fn describe_assignees(cx: ActionContext<Request>) -> Result<String> {
	let TasksSetAssigneesInput { task, assignees } =
		cx.input.body.into_json().await?;
	let tracker = TaskTracker::of(&cx.caller).await?;
	let names = match assignees.is_empty() {
		true => "nobody".into(),
		false => assignee_names(&tracker, task.board(), &assignees).await?,
	};
	let line = task_line(&tracker, task).await?;
	format!("{line}, assigned to {names}").xok()
}

/// A task by its title and its status.
async fn task_line(tracker: &TaskTracker, task: TaskRef) -> Result<String> {
	let found = tracker
		.task(task.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no task `{task}`"))?;
	match found.status {
		Some(status) => format!("`{}`, now `{}`", found.title, status.name),
		None => format!("`{}`", found.title),
	}
	.xok()
}

/// Those of `ids` by name, one the board does not list by its id.
async fn assignee_names(
	tracker: &TaskTracker,
	board: &TaskBoardId,
	ids: &[AssigneeId],
) -> Result<String> {
	let known = tracker.assignees(board.clone()).await?;
	ids.iter()
		.map(|id| match known.iter().find(|found| found.id == *id) {
			Some(found) => found.name.to_string(),
			None => format!("`{id}`"),
		})
		.collect::<Vec<_>>()
		.join(", ")
		.xok()
}

/// One change to `task`, answered as it now is.
async fn apply(
	caller: &AsyncEntity,
	task: &str,
	op: TaskOp,
) -> Result<MediaBytes> {
	let task = TaskTracker::of(caller)
		.await?
		.apply(TaskRef::parse(task)?, op)
		.await?;
	MediaBytes::serialize(MediaType::Json, &task)
}

#[cfg(test)]
mod test {
	use super::*;

	/// One board of one task, which keeps no time of day and one assignee.
	struct OneBoard;

	impl OneBoard {
		fn status(id: &str, name: &str) -> TaskStatus {
			TaskStatus {
				id: TaskStatusId::parse(id).unwrap(),
				name: name.into(),
				done: Some(id == "done"),
			}
		}
		fn reply<T: 'static + Send>(value: T) -> Reply<T> {
			Box::pin(async move { Ok(value) })
		}
		fn task(op: Option<TaskOp>) -> TrackedTask {
			TrackedTask {
				task: TaskRef::parse("garden:1").unwrap(),
				title: "Water the beds".into(),
				status: match op {
					Some(TaskOp::SetStatus(id)) => {
						Some(Self::status(id.as_str(), id.as_str()))
					}
					_ => None,
				},
				done: false,
				due: None,
				assignees: default(),
				modified: Timestamp::from_secs(0),
				url: Url::parse("https://example.com/garden/1").unwrap(),
			}
		}
	}

	impl ProductProvider for OneBoard {
		fn id(&self) -> &'static str { "one_board" }
		fn describe(&self) -> String { "one_board(test)".into() }
	}

	impl TaskProvider for OneBoard {
		fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
			match ability {
				TaskAbility::DueTime | TaskAbility::ManyAssignees => {
					Some("a test board")
				}
				_ => None,
			}
		}
		fn boards(&self, _: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
			Self::reply(Paged::whole(vec![]))
		}
		fn statuses(&self, _: TaskBoardId) -> Reply<Vec<TaskStatus>> {
			Self::reply(vec![
				Self::status("todo", "To do"),
				Self::status("done", "Done"),
				Self::status("done-2", "done"),
			])
		}
		fn assignees(&self, _: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
			Self::reply(vec![])
		}
		fn tasks(
			&self,
			_: TaskQuery,
			_: Option<PageCursor>,
		) -> Reply<Paged<TrackedTask>> {
			Self::reply(Paged::whole(vec![Self::task(None)]))
		}
		fn task(&self, _: TaskRef) -> Reply<Option<TrackedTask>> {
			Self::reply(Some(Self::task(None)))
		}
		fn create(&self, _: NewTask, _: CallToken) -> Reply<TrackedTask> {
			Self::reply(Self::task(None))
		}
		fn apply(&self, _: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
			Self::reply(Self::task(Some(op)))
		}
	}

	/// [`OneBoard`], with nobody to assign and no day a task is due.
	struct BareBoard;

	impl ProductProvider for BareBoard {
		fn id(&self) -> &'static str { "bare_board" }
		fn describe(&self) -> String { "bare_board(test)".into() }
	}

	impl TaskProvider for BareBoard {
		fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
			matches!(ability, TaskAbility::Assign | TaskAbility::Due)
				.then_some("a list of one's own")
		}
		fn boards(&self, page: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
			OneBoard.boards(page)
		}
		fn statuses(&self, board: TaskBoardId) -> Reply<Vec<TaskStatus>> {
			OneBoard.statuses(board)
		}
		fn tasks(
			&self,
			query: TaskQuery,
			page: Option<PageCursor>,
		) -> Reply<Paged<TrackedTask>> {
			OneBoard.tasks(query, page)
		}
		fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
			OneBoard.task(task)
		}
		fn create(
			&self,
			task: NewTask,
			token: CallToken,
		) -> Reply<TrackedTask> {
			OneBoard.create(task, token)
		}
		fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
			OneBoard.apply(task, op)
		}
	}

	/// What a board has none of is refused before it is asked, and has no verb.
	#[beet::test]
	async fn offers_only_what_a_board_has() {
		let tracker = TaskTracker::new(BareBoard);
		let task = TaskRef::parse("garden:1").unwrap();
		let new = NewTask {
			board: task.board().clone(),
			title: "Water the beds".into(),
			description: None,
			status: None,
			due: None,
			assignees: Vec::new(),
		};
		let day = PrecisionDate::parse("2026-07-01").ok();
		for refused in [
			tracker.assignees(task.board().clone()).await.map(drop),
			tracker
				.apply(task.clone(), TaskOp::SetAssignees(Vec::new()))
				.await
				.map(drop),
			tracker.apply(task, TaskOp::SetDue(None)).await.map(drop),
			tracker
				.create(
					NewTask {
						assignees: AssigneeId::parse("wren")
							.into_iter()
							.collect(),
						..new.clone()
					},
					CallToken::mint(),
				)
				.await
				.map(drop),
			tracker
				.create(NewTask { due: day, ..new }, CallToken::mint())
				.await
				.map(drop),
		] {
			refused.unwrap_err().is::<Unsupported>().xpect_true();
		}
		TaskTracker::verbs()
			.iter()
			.filter(|verb| !tracker.offers(verb))
			.map(Verb::name)
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"tasks/assignees",
				"tasks/set-due",
				"tasks/set-assignees",
			]);
	}

	#[beet::test]
	fn a_task_is_written_with_its_board() {
		let task = TaskRef::parse("garden:1").unwrap();
		task.board().as_str().xpect_eq("garden");
		task.to_string().xpect_eq("garden:1");
		TaskRef::parse("1").xpect_err();
	}

	/// Whatever a tracker's ids hold, a task written is the task read back.
	#[beet::test]
	fn a_task_reads_back_as_written() {
		let task = |board: &str, id: &str| {
			TaskRef::new(
				TaskBoardId::parse(board).unwrap(),
				TaskId::parse(id).unwrap(),
			)
		};
		let colon = task("garden", "bed:1").unwrap();
		TaskRef::parse(&colon.to_string())
			.unwrap()
			.xpect_eq(colon.clone());
		serde_json::to_value(&colon)
			.unwrap()
			.xmap(serde_json::from_value::<TaskRef>)
			.unwrap()
			.xpect_eq(colon);

		task("site:garden", "1")
			.unwrap_err()
			.to_string()
			.xpect_contains("board `site:garden` holds a `:`");
		serde_json::json!({ "board": "site:garden", "id": "1" })
			.xmap(serde_json::from_value::<TaskRef>)
			.xpect_err();
	}

	#[beet::test]
	async fn moves_by_name() {
		let tracker = TaskTracker::new(OneBoard);
		let task = TaskRef::parse("garden:1").unwrap();
		tracker
			.move_to(task.clone(), "to do")
			.await
			.unwrap()
			.status
			.unwrap()
			.id
			.as_str()
			.xpect_eq("todo");
		tracker
			.move_to(task.clone(), "DONE")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("several fit");
		tracker
			.move_to(task, "Shipped")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("only: To do");
	}

	/// A time the board would drop is refused, a day is not.
	#[beet::test]
	async fn refuses_what_would_be_dropped() {
		let tracker = TaskTracker::new(OneBoard);
		let due = |due: &str| {
			tracker.apply(
				TaskRef::parse("garden:1").unwrap(),
				TaskOp::SetDue(Some(PrecisionDate::parse(due).unwrap())),
			)
		};
		due("2026-07-01").await.xpect_ok();
		due("2026-07-01T09:00:00Z")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("DueTime");
	}
}
