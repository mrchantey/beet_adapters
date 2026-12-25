//! The suite of [`TaskTracker`], and the model for every other: its test holds
//! a vendor, its adapter and its mock, whole.
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

/// What a mock holds for the suite of [`TaskTracker`].
#[derive(Debug, Clone)]
pub struct TaskMockIds {
	/// A board of at least three pages of tasks, and two assignable people where
	/// it has [`TaskAbility::Assign`].
	/// Where the adapter itself drops the tasks that are done, those of one
	/// page before the last are all done, so it answers an empty page.
	pub board: TaskBoardId,
	/// Every task of the board, at least one done and one open, in any order.
	pub tasks: Vec<TaskRef>,
	/// A status of the board that a new task can go straight to, and is not
	/// made in.
	pub status: TaskStatusId,
	/// Somebody a task of the board can be assigned to, `None` where the product
	/// lacks [`TaskAbility::Assign`].
	pub assignee: Option<AssigneeId>,
}

impl ContractSuite for TaskTracker {
	type MockIds = TaskMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = TaskSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.listings().await?;
			suite.reads().await?;
			suite.creates().await?;
			suite.changes().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct TaskSuite {
	checks: ContractChecks,
	handle: TaskTracker,
	ids: TaskMockIds,
}

impl TaskSuite {
	/// Everything the mock holds is listed once, over all its pages.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. the boards
		let boards =
			checks.listing("boards", |page| handle.boards(page)).await?;
		if !boards.iter().any(|board| board.id == ids.board) {
			bevybail!("`boards` leaves out `{}`", ids.board);
		}
		// 2. every task, once
		let all = checks
			.pages("tasks", |page| handle.tasks(self.query(false), page))
			.await?;
		let is_whole = all.len() == ids.tasks.len()
			&& ids
				.tasks
				.iter()
				.all(|task| all.iter().any(|listed| listed.task == *task));
		if !is_whole {
			bevybail!(
				"`tasks` listed {} of the {} tasks its mock holds, or others",
				all.len(),
				ids.tasks.len()
			);
		}
		// 3. those that are open alone
		let open = checks
			.listing("tasks", |page| handle.tasks(self.query(true), page))
			.await?;
		let expected = all.iter().filter(|task| !task.done).count();
		if expected == 0 || expected == all.len() {
			bevybail!("give the board of the mock a task done and one open");
		}
		if open.len() != expected || open.iter().any(|task| task.done) {
			bevybail!(
				"`tasks` of `open_only` listed {} of the {expected} open",
				open.len()
			);
		}
		OK
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		let Some(first) = ids.tasks.first() else {
			bevybail!("the board of the mock holds no task");
		};
		checks.read("boards", || handle.boards(None)).await?;
		checks
			.read("tasks", || handle.tasks(self.query(false), None))
			.await?;
		checks.read("task", || handle.task(first.clone())).await?;
		checks
			.missing("task", || handle.task(first.clone()))
			.await?;
		checks
			.missing_parent("tasks", || handle.tasks(self.query(false), None))
			.await?;
		// what a new task goes in, and to whom
		let statuses = handle.statuses(ids.board.clone());
		let statuses = checks.ok("statuses", statuses.await)?;
		if !statuses.iter().any(|status| status.id == ids.status) {
			bevybail!("`statuses` leaves out `{}`", ids.status);
		}
		if handle.supports(TaskAbility::Assign) != ids.assignee.is_some() {
			bevybail!("name an assignee of the mock where one can be assigned");
		}
		let assignees = self.assignees().await?;
		if let Some(assignee) = &ids.assignee
			&& !assignees.contains(assignee)
		{
			bevybail!("`assignees` leaves out `{assignee}`");
		}
		OK
	}

	/// A task is created as asked, once for each token, whatever becomes of
	/// the reply.
	async fn creates(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
		} = self;
		// 1. read back as it was asked for
		let day = match handle.supports(TaskAbility::Due) {
			true => Some(PrecisionDate::parse("2030-07-01")?),
			false => None,
		};
		let title = Self::title(checks.next_act());
		let created = checks.ok(
			"create",
			handle
				.create(
					NewTask {
						due: day,
						assignees: ids.assignee.iter().cloned().collect(),
						status: Some(ids.status.clone()),
						..self.new_task(&title)
					},
					CallToken::mint(),
				)
				.await,
		)?;
		let task = self.read_back("create", &created).await?;
		self.expect("create", "title", task.title == title)?;
		self.expect("create", "due date", task.due == day)?;
		self.expect("create", "status", self.is_in_status(&task))?;
		self.expect("create", "assignee", self.is_assigned(&task))?;
		// 2. once
		checks
			.act(
				"create",
				handle.supports(TaskAbility::Keyed),
				|act, token| {
					handle.create(self.new_task(&Self::title(act)), token)
				},
				|act| self.count(Self::title(act)),
			)
			.await
	}

	/// Each change is read back, and leaves the rest as it was.
	async fn changes(&self) -> Result {
		let ids = &self.ids;
		let task = self.create().await?;
		// 1. its title
		let title = Self::title(self.checks.next_act());
		let changed = self
			.apply("set title", &task, TaskOp::SetTitle(title.clone()))
			.await?;
		self.expect("set title", "title", changed.title == title)?;
		// 2. its status
		let op = TaskOp::SetStatus(ids.status.clone());
		let changed = self.apply("set status", &task, op).await?;
		self.expect("set status", "status", self.is_in_status(&changed))?;
		self.expect("set status", "title", changed.title == title)?;
		// 3. its day, and none
		let day = PrecisionDate::parse("2030-07-02")?;
		if self.handle.supports(TaskAbility::Due) {
			for due in [Some(day), None] {
				let changed =
					self.apply("set due", &task, TaskOp::SetDue(due)).await?;
				self.expect("set due", "due date", changed.due == due)?;
			}
		}
		// 4. who does it, and nobody
		let Some(assignee) = &ids.assignee else {
			return OK;
		};
		let op = TaskOp::SetAssignees(vec![assignee.clone()]);
		let changed = self.apply("set assignees", &task, op).await?;
		self.expect("set assignees", "assignee", self.is_assigned(&changed))?;
		let op = TaskOp::SetAssignees(Vec::new());
		let changed = self.apply("set assignees", &task, op).await?;
		self.expect("set assignees", "assignees", changed.assignees.is_empty())
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let has = |ability| handle.supports(ability);
		let task = self.create().await?;

		// 1. done and open again, its status staying where done is kept apart
		for done in [true, false] {
			let op = TaskOp::SetDone(done);
			let answer = handle.apply(task.task.clone(), op).await;
			if let Err(err) = &answer
				&& !has(TaskAbility::DoneFlag)
				&& matches!(
					err.downcast_ref::<TaskError>(),
					Some(TaskError::AmbiguousStatus { .. })
				) {
				// its statuses alone say what is done, and several do
				break;
			}
			let changed = checks.ok("set done", answer)?;
			let changed = self.read_back("set done", &changed).await?;
			self.expect("set done", "done", changed.done == done)?;
			if has(TaskAbility::DoneFlag) {
				let is_kept = changed.status.map(|status| status.id)
					== task.status.as_ref().map(|status| status.id.clone());
				self.expect("set done", "status", is_kept)?;
			}
		}

		// 2. due on a day, and at a time
		let day = PrecisionDate::parse("2030-07-01")?;
		checks
			.ability(
				"set due",
				has(TaskAbility::Due),
				handle.apply(task.task.clone(), TaskOp::SetDue(Some(day))),
			)
			.await?;
		let time = PrecisionDate::parse("2030-07-01T09:00:00Z")?;
		let op = TaskOp::SetDue(Some(time));
		let changed = checks
			.ability(
				"set due to a time",
				has(TaskAbility::Due) && has(TaskAbility::DueTime),
				handle.apply(task.task.clone(), op),
			)
			.await?;
		if let Some(changed) = changed {
			let changed = self.read_back("set due", &changed).await?;
			self.expect("set due", "time", changed.due == Some(time))?;
		}

		// 3. of several people
		let people = match has(TaskAbility::Assign) {
			true => self.assignees().await?.into_iter().take(2).collect(),
			false => vec![AssigneeId::parse("somebody")?],
		};
		if has(TaskAbility::Assign) && people.len() < 2 {
			bevybail!("give the board of the mock two assignable people");
		}
		let changed = checks
			.ability(
				"set assignees to two",
				has(TaskAbility::ManyAssignees),
				handle.apply(task.task.clone(), TaskOp::SetAssignees(people)),
			)
			.await?;
		if let Some(changed) = changed {
			let changed = self.read_back("set assignees", &changed).await?;
			let is_both = changed.assignees.len() == 2;
			self.expect("set assignees", "assignees", is_both)?;
		}

		// 4. described
		let text = "Before noon.";
		let described = checks
			.ability(
				"create with a description",
				has(TaskAbility::Description),
				handle.create(
					NewTask {
						description: Some(text.into()),
						..self.new_task(&Self::title(checks.next_act()))
					},
					CallToken::mint(),
				),
			)
			.await?;
		let of = described.as_ref().unwrap_or(&task).task.clone();
		let description = checks
			.ability(
				"description",
				has(TaskAbility::Description),
				handle.description(of),
			)
			.await?;
		if let Some(description) = description {
			let is_same = description.trim() == text;
			self.expect("description", "text", is_same)?;
		}

		// 5. removed
		let removed = checks
			.ability(
				"remove",
				has(TaskAbility::Remove),
				handle.remove(task.task.clone()),
			)
			.await?;
		if removed.is_some() {
			let left = checks
				.listing("tasks", |page| handle.tasks(self.query(false), page))
				.await?;
			let is_gone = left.iter().all(|left| left.task != task.task);
			self.expect("remove", "absence from the list", is_gone)?;
		}
		OK
	}

	// ---- what the checks are made of ----

	fn query(&self, open_only: bool) -> TaskQuery {
		TaskQuery {
			board: self.ids.board.clone(),
			open_only,
		}
	}

	/// The title of the act of this number, unlike any the mock holds.
	fn title(act: usize) -> String { format!("Conformance task {act}") }

	/// A task with nothing but a title.
	fn new_task(&self, title: &str) -> NewTask {
		NewTask {
			board: self.ids.board.clone(),
			title: title.into(),
			description: None,
			status: None,
			due: None,
			assignees: Vec::new(),
		}
	}

	async fn create(&self) -> Result<TrackedTask> {
		let title = Self::title(self.checks.next_act());
		let created =
			self.handle.create(self.new_task(&title), CallToken::mint());
		self.checks.ok("create", created.await)
	}

	/// Apply `op`, answering the task as it reads afterwards.
	async fn apply(
		&self,
		what: &str,
		task: &TrackedTask,
		op: TaskOp,
	) -> Result<TrackedTask> {
		let changed = self.handle.apply(task.task.clone(), op).await;
		let changed = self.checks.ok(what, changed)?;
		self.read_back(what, &changed).await
	}

	/// The task `answered` is as it reads now, which the act must have
	/// answered.
	async fn read_back(
		&self,
		what: &str,
		answered: &TrackedTask,
	) -> Result<TrackedTask> {
		let read = self.handle.task(answered.task.clone()).await;
		let Some(read) = self.checks.ok("task", read)? else {
			bevybail!("`{what}` answered a task that is not there");
		};
		let is_same = read.title == answered.title
			&& read.done == answered.done
			&& read.due == answered.due
			&& read.status == answered.status
			&& read.assignees == answered.assignees;
		self.expect(what, "task as it then reads", is_same)?;
		read.xok()
	}

	/// Nobody where nobody can be assigned, which it must then say.
	async fn assignees(&self) -> Result<Vec<AssigneeId>> {
		self.checks
			.ability(
				"assignees",
				self.handle.supports(TaskAbility::Assign),
				self.handle.assignees(self.ids.board.clone()),
			)
			.await?
			.unwrap_or_default()
			.into_iter()
			.map(|assignee| assignee.id)
			.collect::<Vec<_>>()
			.xok()
	}

	/// How many tasks have this title.
	fn count(&self, title: String) -> Reply<usize> {
		let (handle, query) = (self.handle.clone(), self.query(false));
		Box::pin(async move {
			let mut tasks = Box::pin(Paged::stream(move |page| {
				handle.tasks(query.clone(), page)
			}));
			let mut count = 0;
			while let Some(task) = tasks.next().await {
				if task?.title == title {
					count += 1;
				}
			}
			count.xok()
		})
	}

	fn is_in_status(&self, task: &TrackedTask) -> bool {
		task.status
			.as_ref()
			.is_some_and(|status| status.id == self.ids.status)
	}

	fn is_assigned(&self, task: &TrackedTask) -> bool {
		task.assignees
			.iter()
			.map(|assignee| &assignee.id)
			.eq(&self.ids.assignee)
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	// ---- the adapter ----

	/// An account of a vendor that keeps gardens.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = VendorAccount::on_insert::<GardenAccount>)]
	struct GardenAccount {
		name: SmolStr,
		secret: SmolStr,
		/// The app a person signs in through, a pasted key where absent.
		#[reflect(default)]
		client_id: Option<SmolStr>,
	}

	impl VendorAccountProvider for GardenAccount {
		fn vendor(&self) -> &'static str { "garden" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.secret }
		fn sign_in(&self, _secrets: &SecretStore) -> Result<VendorSignIn> {
			let Some(client_id) = &self.client_id else {
				return VendorSignIn::Key(KeyPlacement::Bearer).xok();
			};
			VendorSignIn::Person {
				client: OAuthClient {
					client_id: client_id.clone(),
					client_auth: ClientAuth::Public,
					authorize: Some(Url::parse(
						"https://garden.example.com/authorize",
					)?),
					token: Url::parse("https://garden.example.com/token")?,
					revoke: None,
					device: None,
					refresh: RefreshRule::Rolls {
						grace: Duration::ZERO,
					},
					idle: None,
					pkce: PkceUse::S256,
					redirect: default(),
					authorize_params: default(),
					json_body: false,
					placement: KeyPlacement::Bearer,
					facts: default(),
					dialect: default(),
				},
				methods: vec![SignInMethod::PastedRedirect],
				scopes: default(),
			}
			.xok()
		}
		fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
			ApiClient::new("garden", base()?, auth, StatusReader).xok()
		}
		fn identity(&self, _: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async { VendorAccountIdentity::default().xok() })
		}
	}

	fn base() -> Result<Url> { Url::parse("https://garden.example.com/v1") }

	/// Its jobs as tasks, and a feed of them.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<Garden>)]
	struct Garden {
		#[entities]
		account: Entity,
		/// How a job is created.
		#[reflect(default)]
		creates: GardenCreate,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
		#[reflect(default)]
		watch: Vec<SmolStr>,
	}

	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum GardenCreate {
		/// Once, a lost reply being unknown.
		#[default]
		Once,
		/// Under a key the vendor honors.
		Keyed,
		/// Again whenever a reply is lost, which creates two.
		Carelessly,
	}

	impl ProductTag for Garden {
		const ID: &'static str = "garden";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn watch(&self) -> &[SmolStr] { &self.watch }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(base()?, Audience::Account, StatusReader)?;
			mount.contract(TaskTracker::new(GardenTasks {
				api: api.clone(),
				creates: self.creates,
			}))?;
			mount.feed(GardenFeed { api });
			OK
		}
	}

	/// A job as the vendor writes one.
	#[derive(Debug, Default, Clone, Serialize, Deserialize)]
	struct Job {
		#[serde(default)]
		id: String,
		title: String,
		#[serde(default)]
		note: String,
		#[serde(default)]
		bed: String,
		#[serde(default)]
		done: bool,
		#[serde(default)]
		due: Option<String>,
		#[serde(default)]
		people: Vec<String>,
	}

	#[derive(Serialize, Deserialize)]
	struct JobPage {
		jobs: Vec<Job>,
		next: Option<String>,
	}

	/// A bed or a person.
	#[derive(Serialize, Deserialize)]
	struct Named {
		id: String,
		name: String,
	}

	#[derive(Clone)]
	struct GardenTasks {
		api: ApiClient,
		creates: GardenCreate,
	}

	impl GardenTasks {
		async fn named(&self, what: &'static str) -> Result<Vec<Named>> {
			self.api
				.send(what, Request::get(what), Resend::Safe)
				.await?
				.json()
		}

		fn task(job: Job) -> Result<TrackedTask> {
			TrackedTask {
				task: TaskRef::new(
					TaskBoardId::parse("home")?,
					TaskId::parse(&job.id)?,
				)?,
				title: job.title,
				status: Some(TaskStatus {
					id: TaskStatusId::parse(&job.bed)?,
					name: job.bed.as_str().into(),
					done: None,
				}),
				done: job.done,
				due: job
					.due
					.map(|due| PrecisionDate::parse(&due))
					.transpose()?,
				assignees: job
					.people
					.iter()
					.map(|person| {
						TaskAssignee {
							id: AssigneeId::parse(person)?,
							name: person.as_str().into(),
							kind: AssigneeKind::Person,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?,
				modified: Timestamp::from_secs(0),
				url: Url::parse(format!(
					"https://garden.example.com/jobs/{}",
					job.id
				))?,
			}
			.xok()
		}
	}

	impl ProductProvider for GardenTasks {
		fn id(&self) -> &'static str { "garden" }
		fn describe(&self) -> String { "garden".into() }
	}

	impl TaskProvider for GardenTasks {
		fn lacks(&self, ability: TaskAbility) -> Option<&'static str> {
			match ability {
				TaskAbility::Keyed if self.creates != GardenCreate::Keyed => {
					Some("no request key is documented")
				}
				TaskAbility::DueTime => Some("a job is due on a day"),
				_ => None,
			}
		}
		fn boards(&self, _: Option<PageCursor>) -> Reply<Paged<TaskBoard>> {
			let this = self.clone();
			Box::pin(async move {
				this.named("gardens")
					.await?
					.into_iter()
					.map(|garden| {
						TaskBoard {
							id: TaskBoardId::parse(&garden.id)?,
							name: garden.name,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?
					.xmap(Paged::whole)
					.xok()
			})
		}
		fn statuses(&self, _: TaskBoardId) -> Reply<Vec<TaskStatus>> {
			let this = self.clone();
			Box::pin(async move {
				this.named("beds")
					.await?
					.into_iter()
					.map(|bed| {
						TaskStatus {
							id: TaskStatusId::parse(&bed.id)?,
							name: bed.name.into(),
							done: None,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()
			})
		}
		fn assignees(&self, _: TaskBoardId) -> Reply<Vec<TaskAssignee>> {
			let this = self.clone();
			Box::pin(async move {
				this.named("people")
					.await?
					.into_iter()
					.map(|person| {
						TaskAssignee {
							id: AssigneeId::parse(&person.id)?,
							name: person.name.into(),
							kind: AssigneeKind::Person,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()
			})
		}
		/// The vendor has no filter, so what is done is dropped here and a page
		/// may be left empty.
		fn tasks(
			&self,
			query: TaskQuery,
			page: Option<PageCursor>,
		) -> Reply<Paged<TrackedTask>> {
			let api = self.api.clone();
			Box::pin(async move {
				let mut request = Request::get("jobs");
				if let Some(page) = page {
					request = request.with_param("after", page.as_str());
				}
				let page = api
					.send("list jobs", request, Resend::Safe)
					.await?
					.json::<JobPage>()?;
				Paged {
					items: page
						.jobs
						.into_iter()
						.filter(|job| !(query.open_only && job.done))
						.map(Self::task)
						.collect::<Result<Vec<_>>>()?,
					next: page.next.map(PageCursor::new),
				}
				.xok()
			})
		}
		fn task(&self, task: TaskRef) -> Reply<Option<TrackedTask>> {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::get(format!("jobs/{}", task.id()));
				match api.send("get job", request, Resend::Safe).await {
					Ok(response) => {
						Self::task(response.json::<Job>()?)?.xsome().xok()
					}
					Err(err)
						if err.downcast_ref::<ApiError>().is_some_and(
							|err| err.failure.kind == ApiFailureKind::NotFound,
						) =>
					{
						None.xok()
					}
					Err(err) => Err(err),
				}
			})
		}
		fn create(
			&self,
			task: NewTask,
			token: CallToken,
		) -> Reply<TrackedTask> {
			let (api, creates) = (self.api.clone(), self.creates);
			Box::pin(async move {
				let job = Job {
					title: task.title,
					note: task.description.unwrap_or_default(),
					bed: task
						.status
						.map(|bed| bed.to_string())
						.unwrap_or_default(),
					due: task.due.map(|due| due.to_string()),
					people: task
						.assignees
						.iter()
						.map(ToString::to_string)
						.collect(),
					..default()
				};
				let request = Request::post("jobs").with_json_body(&job)?;
				let (request, resend) = match creates {
					GardenCreate::Once => (request, Resend::Once {
						look: "look in the garden",
					}),
					GardenCreate::Keyed => (
						request.with_header_raw(
							"idempotency-key",
							&token.vendor_key().to_string(),
						),
						Resend::Keyed {
							until: Timestamp::now()
								+ Duration::from_secs(24 * 60 * 60),
						},
					),
					GardenCreate::Carelessly => (request, Resend::Safe),
				};
				api.send("create job", request, resend)
					.await?
					.json::<Job>()?
					.xmap(Self::task)
			})
		}
		fn apply(&self, task: TaskRef, op: TaskOp) -> Reply<TrackedTask> {
			let api = self.api.clone();
			Box::pin(async move {
				let change = match op {
					TaskOp::SetTitle(title) => {
						serde_json::json!({ "title": title })
					}
					TaskOp::SetStatus(bed) => {
						serde_json::json!({ "bed": bed.as_str() })
					}
					TaskOp::SetDone(done) => {
						serde_json::json!({ "done": done })
					}
					TaskOp::SetDue(due) => serde_json::json!({
						"due": due.map(|due| due.to_string())
					}),
					TaskOp::SetAssignees(people) => serde_json::json!({
						"people": people
							.iter()
							.map(ToString::to_string)
							.collect::<Vec<_>>()
					}),
				};
				let request = Request::patch(format!("jobs/{}", task.id()))
					.with_json_body(&change)?;
				api.send("change job", request, Resend::Safe)
					.await?
					.json::<Job>()?
					.xmap(Self::task)
			})
		}
		fn description(&self, task: TaskRef) -> Reply<String> {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::get(format!("jobs/{}", task.id()));
				api.send("get job", request, Resend::Safe)
					.await?
					.json::<Job>()?
					.note
					.xok()
			})
		}
		fn remove(&self, task: TaskRef) -> Reply {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::delete(format!("jobs/{}", task.id()));
				api.send("remove job", request, Resend::Safe).await?;
				OK
			})
		}
	}

	/// What happened after an id, the last of which is the cursor.
	struct GardenFeed {
		api: ApiClient,
	}

	#[derive(Serialize, Deserialize)]
	struct Happened {
		/// The job each event is about, the oldest first.
		jobs: Vec<String>,
		/// How many events there have been.
		last: usize,
	}

	impl GardenFeed {
		fn after(api: ApiClient, after: Option<SmolStr>) -> Reply<Happened> {
			Box::pin(async move {
				let mut request = Request::get("events");
				if let Some(after) = after {
					request = request.with_param("after", &after);
				}
				api.send("list events", request, Resend::Safe)
					.await?
					.json::<Happened>()
			})
		}
	}

	impl ProductProvider for GardenFeed {
		fn id(&self) -> &'static str { "garden" }
		fn describe(&self) -> String { "garden events".into() }
	}

	impl ChangeFeedProvider for GardenFeed {
		fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
			match ability {
				ChangeAbility::PollsBesideHook => None,
				_ => Some("its events are all it tells"),
			}
		}
		fn resource(&self) -> SmolStr { "tasks".into() }
		fn scope(&self) -> Reply<SmolStr> {
			Box::pin(async { SmolStr::new("home").xok() })
		}
		fn interval(&self) -> Duration { Duration::from_secs(60) }
		fn start(&self) -> Reply<ChangeCursor> {
			let happened = Self::after(self.api.clone(), None);
			Box::pin(async move {
				ChangeCursor::new(happened.await?.last.to_string()).xok()
			})
		}
		fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
			let after = SmolStr::new(cursor.as_str());
			let happened = Self::after(self.api.clone(), Some(after));
			Box::pin(async move {
				let Happened { jobs, last } = happened.await?;
				let first = last - jobs.len();
				let changes = jobs
					.into_iter()
					.enumerate()
					.map(|(i, job)| Change::changed("tasks", job, first + i))
					.collect();
				ChangePoll::last(changes, ChangeCursor::new(last.to_string()))
					.xok()
			})
		}
	}

	// ---- its mock ----

	/// A garden of two beds, two people and seven jobs, three to a page.
	#[derive(Clone)]
	struct GardenMock(Arc<Mutex<GardenState>>);

	struct GardenState {
		jobs: BTreeMap<usize, Job>,
		/// How many jobs there have ever been.
		made: usize,
		/// The job each event is about.
		events: Vec<String>,
		/// The job each request key made.
		keys: HashMap<String, usize>,
	}

	impl GardenState {
		fn make(&mut self, job: Job) -> usize {
			self.made += 1;
			let id = self.made;
			let bed = match job.bed.is_empty() {
				true => "roses".into(),
				false => job.bed.clone(),
			};
			self.jobs.insert(id, Job {
				id: id.to_string(),
				bed,
				..job
			});
			id
		}
	}

	impl Default for GardenMock {
		fn default() -> Self {
			let mut state = GardenState {
				jobs: default(),
				made: 0,
				events: Vec::new(),
				keys: default(),
			};
			for i in 1..=7 {
				state.make(Job {
					title: format!("Water {i}"),
					// the whole second page
					done: (4..=6).contains(&i),
					..default()
				});
			}
			Self(Arc::new(Mutex::new(state)))
		}
	}

	impl GardenMock {
		fn ids(&self) -> TaskMockIds {
			TaskMockIds {
				board: TaskBoardId::parse("home").unwrap(),
				tasks: (1..=7)
					.map(|i| TaskRef::parse(&format!("home:{i}")).unwrap())
					.collect(),
				status: TaskStatusId::parse("herbs").unwrap(),
				assignee: AssigneeId::parse("wren").ok(),
			}
		}

		fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
			let mut state = self.0.lock().unwrap();
			let state = &mut *state;
			let named = |names: &[(&str, &str)]| {
				names
					.iter()
					.map(|(id, name)| Named {
						id: id.to_string(),
						name: name.to_string(),
					})
					.collect::<Vec<_>>()
			};
			let after = parts
				.get_param("after")
				.and_then(|after| after.parse::<usize>().ok());
			let path = parts
				.url()
				.path()
				.iter()
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			match (*parts.method(), path.as_slice()) {
				(HttpMethod::Get, ["v1", "gardens"]) => {
					Response::with_json(&named(&[("home", "Home")]))
				}
				(HttpMethod::Get, ["v1", "beds"]) => {
					Response::with_json(&named(&[
						("roses", "Roses"),
						("herbs", "Herbs"),
					]))
				}
				(HttpMethod::Get, ["v1", "people"]) => {
					Response::with_json(&named(&[
						("wren", "Wren"),
						("robin", "Robin"),
					]))
				}
				(HttpMethod::Get, ["v1", "jobs"]) => {
					let mut jobs = state
						.jobs
						.range(after.unwrap_or_default() + 1..)
						.map(|(_, job)| job.clone())
						.collect::<Vec<_>>();
					let has_more = jobs.len() > 3;
					jobs.truncate(3);
					let next = jobs
						.last()
						.filter(|_| has_more)
						.map(|job| job.id.clone());
					Response::with_json(&JobPage { jobs, next })
				}
				(HttpMethod::Post, ["v1", "jobs"]) => {
					let key = parts
						.headers
						.first_raw("idempotency-key")
						.map(ToString::to_string);
					let made = key
						.as_ref()
						.and_then(|key| state.keys.get(key))
						.copied();
					let id = match made {
						Some(id) => id,
						None => state.make(serde_json::from_slice(body)?),
					};
					if let Some(key) = key {
						state.keys.insert(key, id);
					}
					Response::with_json(&state.jobs[&id])
				}
				(HttpMethod::Get, ["v1", "events"]) => {
					let last = state.events.len();
					let jobs = state.events[after.unwrap_or(last).min(last)..]
						.to_vec();
					Response::with_json(&Happened { jobs, last })
				}
				(method, ["v1", "jobs", id]) => {
					let id = id.parse::<usize>()?;
					let Some(job) = state.jobs.get_mut(&id) else {
						return Response::not_found().xok();
					};
					match method {
						HttpMethod::Delete => {
							state.jobs.remove(&id);
							return Response::ok().xok();
						}
						HttpMethod::Patch => {
							// what is named is set, a null clearing it
							let mut whole = serde_json::to_value(&*job)?;
							let change = serde_json::from_slice::<
								serde_json::Map<String, serde_json::Value>,
							>(body)?;
							for (name, value) in change {
								whole[name.as_str()] = value;
							}
							*job = serde_json::from_value(whole)?;
						}
						_ => {}
					}
					Response::with_json(&*job)
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for GardenMock {
		fn install(&self, app: &mut App) {
			app.register_type::<GardenAccount>()
				.register_type::<Garden>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let is_known =
					parts.headers.first_raw("authorization").is_some_and(
						|sent| sent.contains(MockTransport::CREDENTIAL),
					);
				if !is_known {
					return Response::from_status(StatusCode::UNAUTHORIZED)
						.xok();
				}
				let body = body.into_bytes().await?;
				this.reply(&parts, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			match refusal {
				MockRefusal::LapsedToken => StatusCode::UNAUTHORIZED,
				MockRefusal::RefusedScope | MockRefusal::Forbidden => {
					StatusCode::FORBIDDEN
				}
				MockRefusal::NotFound => StatusCode::NOT_FOUND,
				MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
				MockRefusal::Throttled { wait } => {
					return Response::from_status(
						StatusCode::TOO_MANY_REQUESTS,
					)
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
				}
				// neither is in its documentation
				MockRefusal::CursorExpired | MockRefusal::QuotaSpent => {
					return None;
				}
			}
			.xmap(Response::from_status)
			.xsome()
		}
		fn happen(&self, _: MockEvent) {
			let mut state = self.0.lock().unwrap();
			let id = state.make(Job {
				title: "Weed".into(),
				..default()
			});
			state.events.push(id.to_string());
		}
	}

	// ---- its suite ----

	/// Run `test` with a garden, its account and its tag declaring `account`
	/// and `tag` too.
	async fn with_scene<Fut>(
		account: &str,
		tag: &str,
		test: impl 'static + FnOnce(MockScene, TaskMockIds) -> Fut,
	) -> Result
	where
		Fut: 'static + Future<Output = Result>,
	{
		let mock = GardenMock::default();
		let ids = mock.ids();
		let scene = format!(
			r#"
<GardenAccount bx:ref="home" name="home" secret="GARDEN" {account}/>
<Router>
	<Garden account=$entity:home {tag}/>
</Router>
"#
		);
		MockTransport::new(mock)
			.run(&scene, move |scene| test(scene, ids))
			.await
	}

	async fn run(account: &str, tag: &str) -> Result {
		with_scene(account, tag, |scene, ids| async move {
			let tracker = scene.handle::<TaskTracker>().await?;
			TaskTracker::run(tracker, scene.mock.clone(), ids).await
		})
		.await
	}

	/// A pasted key, and a vendor with no request key.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_with_a_key() { run("", "").await.unwrap(); }

	/// A person signed in, and a vendor that honors a request key.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_signed_in() {
		run(r#"client_id="app-1""#, "creates=Keyed").await.unwrap();
	}

	/// One that creates again when its reply is lost is found out.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_careless_adapter() {
		run("", "creates=Carelessly")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("happened 2 times");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn its_feed_conforms() {
		with_scene("", r#"watch=["tasks"]"#, |scene, _| async move {
			let feed = scene.feed("tasks").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
		.unwrap();
	}

	/// A scene that misspells a tag says which.
	#[beet::test]
	async fn refuses_an_unknown_tag() {
		MockTransport::new(GardenMock::default())
			.run("<Gardn/>", |_| async { OK })
			.await
			.err()
			.unwrap()
			.to_string()
			.xpect_contains("Gardn");
	}
}
