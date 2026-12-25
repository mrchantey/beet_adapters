//! [`GoogleTasksMock`], answering as the
//! [reference](https://developers.google.com/workspace/tasks/reference/rest)
//! has each method. What it does where no page says is marked `assumed`, and is
//! the worst an adapter could meet. No page shows a refusal, so each has the
//! form of Google's other apis
//! ([Calendar's](https://developers.google.com/workspace/calendar/api/guides/errors)).
use super::api::*;
use super::types::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// A pottery's lists.
#[derive(Clone)]
struct GoogleTasksMock(Arc<Mutex<TasksState>>);

struct TasksState {
	lists: Vec<Json>,
	/// Each task, and the id of its list.
	tasks: Vec<(String, Json)>,
	/// How many ids were ever given.
	made: usize,
	/// Drop the status and the day of whatever is written, and say nothing.
	is_forgetful: bool,
}

#[derive(Debug, Clone, Copy)]
struct TasksRefusal(u16, &'static str, &'static str);

type Answered = Result<Json, TasksRefusal>;

impl TasksRefusal {
	const NOT_FOUND: Self = Self(404, "notFound", "Not Found");
	const INVALID: Self = Self(400, "invalid", "Invalid Value");

	fn respond(&self) -> Response {
		let Self(code, reason, message) = self;
		Response::with_json(&json!({"error": {
			"code": code,
			"message": message,
			"errors": [{
				"message": message, "domain": "global", "reason": reason,
			}],
		}}))
		.unwrap()
		.with_status(StatusCode::new(*code))
	}
}

impl TasksState {
	/// The most on a page, `maxResults` being the most and no promise of it.
	const PAGE: usize = 3;
	/// "Maximum length allowed", counted as its apps do.
	const TITLE: usize = 1024;
	const NOTES: usize = 8192;

	fn now() -> Json { Timestamp::now().format_iso8601().into() }

	fn next_id(&mut self, prefix: &str) -> String {
		self.made += 1;
		format!("{prefix}{}", self.made)
	}

	fn has(task: &Json, flag: &str) -> bool { task[flag] == json!(true) }

	/// The id of a list, `@default` assumed to name the first.
	fn list(&self, id: &str) -> Result<String, TasksRefusal> {
		let mut lists = self.lists.iter();
		match id {
			"@default" => lists.next(),
			id => lists.find(|list| list["id"] == id),
		}
		.map(|list| list["id"].as_str().unwrap().to_string())
		.ok_or(TasksRefusal::NOT_FOUND)
	}

	/// Where a task is, assumed to be found after it was removed too.
	fn index(&self, list: &str, id: &str) -> Result<usize, TasksRefusal> {
		self.tasks
			.iter()
			.position(|(held, task)| held == list && task["id"] == id)
			.ok_or(TasksRefusal::NOT_FOUND)
	}

	fn task(&mut self, list: &str, id: &str) -> &mut Json {
		let index = self.index(list, id).unwrap();
		&mut self.tasks[index].1
	}

	/// Put a task of these fields in a list, by
	/// [Task](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks).
	fn insert(&mut self, list: &str, fields: Json) -> Json {
		let id = self.next_id("TaskOf");
		let mut task = json!({
			"kind": "tasks#task",
			"id": id,
			"etag": "\"LTE4\"",
			"title": "",
			"updated": Self::now(),
			"selfLink": format!(
				"https://www.googleapis.com/tasks/v1/lists/{list}/tasks/{id}"
			),
			"position": format!("{:020}", self.made),
			"status": WireTask::OPEN,
			"links": [],
			"webViewLink": format!("https://tasks.google.com/task/{id}"),
		});
		Self::write(&mut task, fields);
		self.tasks.push((list.into(), task.clone()));
		task
	}

	/// "To delete a field, specify the field and set it to `null`", by
	/// [Improve performance](https://developers.google.com/workspace/tasks/performance#patch).
	/// One reopened is assumed to stay `hidden`, which only the service writes.
	fn write(task: &mut Json, fields: Json) {
		let held = task.as_object_mut().unwrap();
		for (name, value) in fields.as_object().unwrap() {
			match value {
				Json::Null => held.remove(name),
				value => held.insert(name.clone(), value.clone()),
			};
		}
		// "omitted if the task has not been completed"
		match task["status"] == WireTask::COMPLETED {
			true => task["completed"] = Self::now(),
			false => drop(task.as_object_mut().unwrap().remove("completed")),
		}
		task["updated"] = Self::now();
	}

	/// What a body asks to write, refused for a field that is not there or is
	/// "Output only", and for a text longer than is allowed.
	fn fields(body: &Json) -> Answered {
		let mut fields = body.clone();
		for (name, value) in body.as_object().ok_or(TasksRefusal::INVALID)? {
			let is_text = |most: usize| {
				value
					.as_str()
					.is_some_and(|text| text.encode_utf16().count() <= most)
			};
			let is_valid = match name.as_str() {
				"title" => is_text(Self::TITLE),
				"notes" => value.is_null() || is_text(Self::NOTES),
				"status" => {
					value == WireTask::OPEN || value == WireTask::COMPLETED
				}
				// "the time portion of the timestamp is discarded"
				"due" => {
					let due = value.as_str().map(Timestamp::parse_rfc3339);
					if let Some(Some(due)) = due {
						let day = Date::from(due);
						fields["due"] = format!("{day}T00:00:00.000Z").into();
					}
					value.is_null() || due.flatten().is_some()
				}
				_ => false,
			};
			if !is_valid {
				return Err(TasksRefusal::INVALID);
			}
		}
		fields.xok()
	}

	/// A page of `items`, refusing a token that is none of its own and more
	/// than `maxResults` may be.
	fn page(items: Vec<Json>, parts: &RequestParts) -> Answered {
		let start = match parts.get_param("pageToken") {
			Some(token) => token
				.strip_prefix("page-")
				.and_then(|token| token.parse::<usize>().ok())
				.ok_or(TasksRefusal::INVALID)?,
			None => 0,
		};
		let most = match parts.get_param("maxResults") {
			Some(most) => most
				.parse::<usize>()
				.ok()
				.filter(|most| (1..=100).contains(most))
				.ok_or(TasksRefusal::INVALID)?,
			None => 20,
		};
		let page = items
			.iter()
			.skip(start)
			.take(most.min(Self::PAGE))
			.cloned()
			.collect::<Vec<_>>();
		let end = start + page.len();
		let mut answer = json!({ "etag": "\"LTE4\"" });
		// assumed to leave out an empty list, as Google's apis do a default
		if !page.is_empty() {
			answer["items"] = page.into();
		}
		if end < items.len() {
			answer["nextPageToken"] = format!("page-{end}").into();
		}
		answer.xok()
	}

	/// By [tasks.list](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/list).
	fn listed(&self, list: &str, parts: &RequestParts) -> Answered {
		let flag = |name: &str, default: bool| match parts.get_param(name) {
			Some("true") => Ok(true),
			Some("false") => Ok(false),
			Some(_) => Err(TasksRefusal::INVALID),
			None => Ok(default),
		};
		let is_completed_shown = flag("showCompleted", true)?;
		// true by the page of parameters
		let is_hidden_shown = flag("showHidden", false)?;
		let is_deleted_shown = flag("showDeleted", false)?;
		let is_assigned_shown = flag("showAssigned", false)?;
		let since = match parts.get_param("updatedMin") {
			Some(since) => Timestamp::parse_rfc3339(since)
				.ok_or(TasksRefusal::INVALID)?
				.millis(),
			None => i64::MIN,
		};
		let found = self
			.tasks
			.iter()
			.filter(|(held, _)| held == list)
			.map(|(_, task)| task)
			.filter(|task| {
				let is = |flag| Self::has(task, flag);
				let updated = task["updated"].as_str().unwrap();
				let updated = Timestamp::parse_rfc3339(updated).unwrap();
				(is_completed_shown || task["status"] != WireTask::COMPLETED)
					&& (is_hidden_shown || !is("hidden"))
					&& (is_deleted_shown || !is("deleted"))
					&& (is_assigned_shown || task["assignmentInfo"].is_null())
					// assumed to leave out the instant itself
					&& updated.millis() > since
			})
			.cloned()
			.collect();
		Self::page(found, parts)
	}

	/// By [tasks.move](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/move).
	fn moved(
		&mut self,
		list: &str,
		id: &str,
		parts: &RequestParts,
	) -> Answered {
		let index = self.index(list, id)?;
		let to = match parts.get_param("destinationTasklist") {
			Some(to) => self.list(to)?,
			None => list.into(),
		};
		let is_assigned = |task: &Json| !task["assignmentInfo"].is_null();
		// "must exist in the task list and can not be hidden"
		let beside = |name: &str| match parts.get_param(name) {
			None => Ok(None),
			Some(id) => {
				let (_, found) = &self.tasks
					[self.index(&to, id).map_err(|_| TasksRefusal::INVALID)?];
				match Self::has(found, "hidden") || Self::has(found, "deleted")
				{
					true => Err(TasksRefusal::INVALID),
					false => Ok(Some(found)),
				}
			}
		};
		let parent = beside("parent")?;
		beside("previous")?;
		let (_, task) = &self.tasks[index];
		// "Tasks that are both completed and hidden" take no `parent` and no
		// `previous`
		if task["status"] == WireTask::COMPLETED
			&& Self::has(task, "hidden")
			&& (parts.get_param("parent").is_some()
				|| parts.get_param("previous").is_some())
		{
			return Err(TasksRefusal::INVALID);
		}
		// "Assigned and repeating tasks cannot be set as parent tasks, or be
		// moved under a parent task"
		if parent.is_some_and(|parent| is_assigned(parent) || is_assigned(task))
		{
			return Err(TasksRefusal::INVALID);
		}
		let parent = parent.map(|parent| parent["id"].clone());
		// "Moving a task also moves its subtasks", by
		// [move_task](https://developers.google.com/workspace/tasks/reference/mcp/tools_list/move_task)
		for (held, task) in &mut self.tasks {
			if held == list && task["parent"] == id {
				*held = to.clone();
			}
		}
		let (held, task) = &mut self.tasks[index];
		*held = to;
		let fields = json!({ "parent": parent });
		match self.is_forgetful {
			true => {}
			false => Self::write(task, fields),
		}
		task.clone().xok()
	}

	/// Whether every parameter is one of a method's own, a misspelled one being
	/// passed over in silence by a vendor.
	fn check_params(parts: &RequestParts, known: &[&str]) {
		for entry in parts.params().entries() {
			let name = &entry.key;
			assert!(known.contains(&name.as_str()), "no parameter `{name}`");
		}
	}

	fn reply(&mut self, parts: &RequestParts, body: &[u8]) -> Answered {
		let body = match body.is_empty() {
			true => None,
			false => Some(
				serde_json::from_slice::<Json>(body)
					.map_err(|_| TasksRefusal::INVALID)?,
			),
		};
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let method = *parts.method();
		Self::check_params(parts, match (method, path.as_slice()) {
			(HttpMethod::Get, [.., "users", "@me", "lists"]) => {
				&["maxResults", "pageToken"]
			}
			(HttpMethod::Get, ["tasks", "v1", "lists", _, "tasks"]) => &[
				"maxResults",
				"pageToken",
				"showCompleted",
				"showDeleted",
				"showHidden",
				"showAssigned",
				"updatedMin",
			],
			(_, [.., "move"]) => &["parent", "previous", "destinationTasklist"],
			_ => &[],
		});
		match (method, path.as_slice(), body) {
			(HttpMethod::Get, ["oauth2", "v2", "userinfo"], None) => {
				json!({"id": "1100", "email": "ann@example.com"}).xok()
			}
			// v1/tasklists/list
			(
				HttpMethod::Get,
				["tasks", "v1", "users", "@me", "lists"],
				None,
			) => Self::page(self.lists.clone(), parts),
			// v1/tasklists/get
			(
				HttpMethod::Get,
				["tasks", "v1", "users", "@me", "lists", id],
				None,
			) => {
				let id = self.list(id)?;
				self.lists
					.iter()
					.find(|list| list["id"] == *id)
					.unwrap()
					.clone()
					.xok()
			}
			// v1/tasklists/insert
			(
				HttpMethod::Post,
				["tasks", "v1", "users", "@me", "lists"],
				Some(body),
			) => {
				let fields = Self::fields(&body)?;
				let list = json!({
					"kind": "tasks#taskList",
					"id": self.next_id("ListOf"),
					"title": fields["title"],
					"updated": Self::now(),
				});
				self.lists.push(list.clone());
				list.xok()
			}
			// v1/tasks/list
			(
				HttpMethod::Get,
				["tasks", "v1", "lists", list, "tasks"],
				None,
			) => self.listed(&self.list(list)?, parts),
			// v1/tasks/insert
			(
				HttpMethod::Post,
				["tasks", "v1", "lists", list, "tasks"],
				Some(body),
			) => {
				let list = self.list(list)?;
				let mut fields = Self::fields(&body)?;
				if self.is_forgetful {
					fields = json!({ "title": fields["title"] });
				}
				self.insert(&list, fields).xok()
			}
			// v1/tasks/get
			(
				HttpMethod::Get,
				["tasks", "v1", "lists", list, "tasks", id],
				None,
			) => {
				let index = self.index(&self.list(list)?, id)?;
				self.tasks[index].1.clone().xok()
			}
			// v1/tasks/patch
			(
				HttpMethod::Patch,
				["tasks", "v1", "lists", list, "tasks", id],
				Some(body),
			) => {
				let index = self.index(&self.list(list)?, id)?;
				let fields = Self::fields(&body)?;
				if !self.is_forgetful {
					Self::write(&mut self.tasks[index].1, fields);
				}
				self.tasks[index].1.clone().xok()
			}
			// v1/tasks/delete, "the response body is empty", and assumed to
			// find one once
			(
				HttpMethod::Delete,
				["tasks", "v1", "lists", list, "tasks", id],
				None,
			) => {
				let index = self.index(&self.list(list)?, id)?;
				let task = &mut self.tasks[index].1;
				if Self::has(task, "deleted") {
					return Err(TasksRefusal::NOT_FOUND);
				}
				Self::write(task, json!({ "deleted": true }));
				Json::Null.xok()
			}
			// v1/tasks/move, "the request body must be empty"
			(
				HttpMethod::Post,
				["tasks", "v1", "lists", list, "tasks", id, "move"],
				None,
			) => self.moved(&self.list(list)?, id, parts),
			_ => Err(TasksRefusal::NOT_FOUND),
		}
	}
}

impl GoogleTasksMock {
	const LIST: &'static str = "ListOfThePottery";
	const OTHER: &'static str = "ListOfTheShop";

	/// Tasks open, completed and hidden once completed, assigned, removed,
	/// beneath another, and with all left out that may be.
	fn new() -> Self {
		let list = |id: &str, title: &str| {
			json!({
				"kind": "tasks#taskList", "id": id, "title": title,
				"updated": "2026-03-01T09:00:00.000Z",
			})
		};
		let mut state = TasksState {
			lists: vec![
				list(Self::LIST, "Pottery"),
				list(Self::OTHER, "Shop"),
				list("ListThree", "Garden"),
				// more than a page
				list("ListFour", "Home"),
			],
			tasks: Vec::new(),
			made: 0,
			is_forgetful: false,
		};
		let completed = json!({
			"title": "Order clay", "status": WireTask::COMPLETED,
		});
		state.insert(
			Self::LIST,
			json!({
				"title": "Fire the kiln",
				"notes": "Cone 6.\nLeave a gap.",
				"due": "2027-03-05T00:00:00.000Z",
			}),
		);
		state.insert(Self::LIST, completed.clone());
		// completed in Google's own apps, by `showCompleted`
		let mut hidden = completed;
		hidden["hidden"] = true.into();
		state.insert(Self::LIST, hidden);
		state.insert(
			Self::LIST,
			json!({
				"title": "Send the photos",
				"assignmentInfo": {
					"linkToTask": "https://docs.google.com/document/d/1Notes",
					"surfaceType": "DOCUMENT",
					"driveResourceInfo": { "driveFileId": "1Notes" },
				},
			}),
		);
		state.insert(
			Self::LIST,
			json!({
				"title": "Buy cones", "parent": "TaskOf1",
			}),
		);
		state.insert(
			Self::LIST,
			json!({
				"title": "Never mind", "deleted": true,
			}),
		);
		state.insert(
			Self::LIST,
			json!({
				"title": null, "status": null, "webViewLink": null,
				"position": null, "etag": null, "links": null, "kind": null,
			}),
		);
		state.insert(Self::LIST, json!({ "title": "Glaze the bowls" }));
		state.insert(Self::OTHER, json!({ "title": "Sweep" }));
		for (_, task) in &mut state.tasks {
			task["updated"] = "2026-03-01T09:00:00.000Z".into();
		}
		Self(Arc::new(Mutex::new(state)))
	}

	fn state(&self) -> MutexGuard<'_, TasksState> { self.0.lock().unwrap() }

	fn board(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	/// The task of this number in the pottery's list.
	fn task(number: usize) -> TaskRef {
		TaskRef::parse(&format!("{}:TaskOf{number}", Self::LIST)).unwrap()
	}
}

impl VendorMock for GoogleTasksMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.state().reply(&parts, &body) {
				Ok(Json::Null) => Response::from_status(StatusCode::NO_CONTENT),
				Ok(reply) => Response::with_json(&reply)?,
				Err(refusal) => refusal.respond(),
			}
			.xok()
		})
	}

	/// By [Calendar's](https://developers.google.com/workspace/calendar/api/guides/errors),
	/// assumed to be this api's too.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => {
				TasksRefusal(401, "authError", "Invalid Credentials")
			}
			MockRefusal::Forbidden => {
				TasksRefusal(403, "forbidden", "Forbidden")
			}
			MockRefusal::RefusedScope => TasksRefusal(
				403,
				"ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Throttled { .. } => {
				TasksRefusal(403, "rateLimitExceeded", "Rate Limit Exceeded")
			}
			MockRefusal::QuotaSpent => {
				TasksRefusal(403, "quotaExceeded", "Quota exceeded.")
			}
			MockRefusal::NotFound => TasksRefusal::NOT_FOUND,
			MockRefusal::Unavailable => {
				TasksRefusal(503, "backendError", "Backend Error")
			}
			// a time is all that is sent
			MockRefusal::CursorExpired => return None,
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		match event {
			MockEvent::Arrives { .. } => {
				state.insert(Self::LIST, json!({ "title": "Newcomer" }));
			}
			MockEvent::Changes { .. } => TasksState::write(
				state.task(Self::LIST, "TaskOf1"),
				json!({ "title": "Fire the big kiln" }),
			),
			MockEvent::Vanishes { .. } => TasksState::write(
				state.task(Self::LIST, "TaskOf1"),
				json!({ "deleted": true }),
			),
		}
	}
}

/// Run `test` with the lists, their account and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleTasksMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleTasks account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn conforms() {
	let ids = TaskMockIds {
		board: GoogleTasksMock::board(GoogleTasksMock::LIST),
		// all but the one that was removed
		tasks: [1, 2, 3, 4, 5, 7, 8].map(GoogleTasksMock::task).to_vec(),
		status: TaskStatusId::parse(WireTask::COMPLETED).unwrap(),
		assignee: None,
	};
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		TaskTracker::run(tasks, scene.mock.clone(), ids).await
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn its_feed_conforms() {
	let tag = r#"watch=["tasks"]"#;
	with_scene(&GoogleTasksMock::new(), tag, |scene| async move {
		let feed = scene.feed("tasks").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A task as Google has it, one that says next to nothing among them.
#[beet::test]
async fn reads_a_task() {
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let task = |number| tasks.task(GoogleTasksMock::task(number));
		let first = task(1).await?.unwrap();
		first.title.as_str().xpect_eq("Fire the kiln");
		first.due.xpect_eq(PrecisionDate::parse("2027-03-05").ok());
		first.done.xpect_false();
		first
			.url
			.to_string()
			.xpect_eq("https://tasks.google.com/task/TaskOf1");
		tasks
			.description(GoogleTasksMock::task(1))
			.await?
			.as_str()
			.xpect_eq("Cone 6.\nLeave a gap.");
		task(2).await?.unwrap().done.xpect_true();

		let bare = task(7).await?.unwrap();
		bare.title.as_str().xpect_eq("");
		bare.status.xpect_none();
		bare.url.to_string().xpect_ends_with("/tasks/TaskOf7");
		tasks
			.description(GoogleTasksMock::task(7))
			.await?
			.as_str()
			.xpect_eq("");
		OK
	})
	.await;
}

/// One that was removed is gone to every verb, though Google still answers it.
#[beet::test]
async fn a_removed_task_is_gone() {
	let mock = GoogleTasksMock::new();
	let held = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let api = scene.own::<GoogleTasksApi>().await?;
		let task = GoogleTasksMock::task(6);
		let before =
			held.state().task(GoogleTasksMock::LIST, "TaskOf6").clone();
		tasks.task(task.clone()).await?.xpect_none();
		for answer in [
			tasks.description(task.clone()).await.map(drop),
			tasks
				.apply(task.clone(), TaskOp::SetDone(true))
				.await
				.map(drop),
			tasks.remove(task.clone()).await,
			api.move_task(task, default()).await.map(drop),
		] {
			answer
				.unwrap_err()
				.to_string()
				.xpect_contains("there is no task");
		}
		held.state()
			.task(GoogleTasksMock::LIST, "TaskOf6")
			.clone()
			.xpect_eq(before);
		OK
	})
	.await;
}

/// The original of one assigned in a document would go with it.
#[beet::test]
async fn leaves_an_assigned_task() {
	let mock = GoogleTasksMock::new();
	let held = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		tasks
			.remove(GoogleTasksMock::task(4))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("unassign it there");
		TasksState::has(
			held.state().task(GoogleTasksMock::LIST, "TaskOf4"),
			"deleted",
		)
		.xpect_false();
		OK
	})
	.await;
}

/// What Google cannot hold is never sent.
#[beet::test]
async fn refuses_what_would_not_fit() {
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let new = |title: &str| NewTask {
			board: GoogleTasksMock::board("@default"),
			title: title.into(),
			description: None,
			status: None,
			due: None,
			assignees: Vec::new(),
		};
		let refused = async |task: NewTask, why: &str| {
			tasks
				.create(task, CallToken::mint())
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(why);
		};
		// an emoji is two
		refused(new(&"🏺".repeat(513)), "1026 characters").await;
		refused(
			NewTask {
				description: Some("a".repeat(8193)),
				..new("Glaze")
			},
			"8192 is the most",
		)
		.await;
		refused(
			NewTask {
				due: PrecisionDate::parse("2027-03").ok(),
				..new("Glaze")
			},
			"due on a day",
		)
		.await;
		refused(
			NewTask {
				status: TaskStatusId::parse("doing").ok(),
				..new("Glaze")
			},
			"only to: Needs action, Completed",
		)
		.await;
		scene.mock.calls().len().xpect_eq(0);
		// as long as may be
		tasks
			.create(new(&"🏺".repeat(512)), CallToken::mint())
			.await?
			.task
			.board()
			.as_str()
			.xpect_eq("@default");
		OK
	})
	.await;
}

/// A write that Google took and did not keep is no success.
#[beet::test]
async fn says_what_was_not_kept() {
	let mock = GoogleTasksMock::new();
	mock.state().is_forgetful = true;
	with_scene(&mock, "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let api = scene.own::<GoogleTasksApi>().await?;
		let task = GoogleTasksMock::task(1);
		let day = PrecisionDate::parse("2030-07-01").ok();
		let new = |status: Option<&str>, due| NewTask {
			board: GoogleTasksMock::board(GoogleTasksMock::LIST),
			title: "Glaze".into(),
			description: None,
			status: status.map(|status| TaskStatusId::parse(status).unwrap()),
			due,
			assignees: Vec::new(),
		};
		let place = TaskPlace {
			parent: Some("TaskOf2".into()),
			..default()
		};
		let create = |new| tasks.create(new, CallToken::mint());
		for answer in [
			create(new(Some(WireTask::COMPLETED), None)).await,
			create(new(None, day)).await,
			tasks.apply(task.clone(), TaskOp::SetDone(true)).await,
			tasks.apply(task.clone(), TaskOp::SetDue(day)).await,
			api.move_task(task, place).await,
		] {
			answer.unwrap_err().to_string().xpect_contains("Google");
		}
		OK
	})
	.await;
}

/// A removal is told as one, and what was hidden or assigned is told too.
#[beet::test(timeout_ms = 30_000)]
async fn tells_of_every_change() {
	let mock = GoogleTasksMock::new();
	let held = mock.clone();
	let tag = r#"watch=["tasks"] lists=["ListOfThePottery"]"#;
	with_scene(&mock, tag, |scene| async move {
		let api = scene.own::<GoogleTasksApi>().await?;
		let feed = super::feed::GoogleTasksFeed::new(
			api,
			GoogleTasksMock::board(GoogleTasksMock::LIST),
			FeedScope::Known(GoogleTasksMock::LIST.into()),
		);
		let events = async || {
			let now = Timestamp::now().millis().to_string();
			let cursor = ChangeCursor::new(now);
			let ChangePoll::Changes { changes, .. } = feed.poll(cursor).await?
			else {
				panic!("a listing never expires")
			};
			changes
				.into_iter()
				.map(|change| change.event)
				.collect::<Vec<_>>()
				.xok::<BevyError>()
		};
		events().await?.len().xpect_eq(0);
		for id in ["TaskOf3", "TaskOf4"] {
			TasksState::write(
				held.state().task(GoogleTasksMock::LIST, id),
				json!({}),
			);
		}
		held.happen(MockEvent::Vanishes {
			resource: "tasks".into(),
		});
		let item =
			|number| SmolStr::from(GoogleTasksMock::task(number).to_string());
		events().await?.xpect_eq(vec![
			ChangeEvent::Removed { item: item(1) },
			ChangeEvent::Changed { item: item(3) },
			ChangeEvent::Changed { item: item(4) },
		]);
		// and a listing has it no more
		let mut listed = Vec::new();
		let mut page = None;
		loop {
			let found = feed.list(page).await?;
			listed.extend(found.items);
			match found.next {
				Some(next) => page = Some(next),
				None => break,
			}
		}
		listed.xpect_eq([2, 3, 4, 5, 7, 8].map(item).to_vec());
		OK
	})
	.await;
}

/// One reopened after it was cleared from its list is open, hidden or not.
#[beet::test]
async fn lists_a_reopened_task() {
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let task = GoogleTasksMock::task(3);
		tasks.apply(task.clone(), TaskOp::SetDone(false)).await?;
		let mut listed = Vec::new();
		let mut page = None;
		loop {
			let query = TaskQuery {
				board: task.board().clone(),
				open_only: true,
			};
			let found = tasks.tasks(query, page).await?;
			listed.extend(found.items.into_iter().map(|found| found.task));
			match found.next {
				Some(next) => page = Some(next),
				None => break,
			}
		}
		listed.contains(&task).xpect_true();
		OK
	})
	.await;
}

/// A removal and a move within a list may be asked for again, a move to
/// another list may not.
#[beet::test(timeout_ms = 60_000)]
async fn removes_and_moves() {
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let api = scene.own::<GoogleTasksApi>().await?;
		let checks = ContractChecks::new(&scene.mock);
		// 1. a task of its own for each act
		let made = Arc::new(Mutex::new(HashMap::<usize, TaskRef>::default()));
		let ready = |act: usize| -> Reply {
			let (tasks, made) = (tasks.clone(), made.clone());
			Box::pin(async move {
				let task = NewTask {
					board: GoogleTasksMock::board(GoogleTasksMock::LIST),
					title: format!("Act {act}"),
					description: None,
					status: None,
					due: None,
					assignees: Vec::new(),
				};
				let task = tasks.create(task, CallToken::mint()).await?.task;
				made.lock().unwrap().insert(act, task);
				OK
			})
		};
		let of = |act: usize| made.lock().unwrap()[&act].clone();
		// 2. removed
		checks
			.settles(
				"remove",
				ready,
				|act| tasks.remove(of(act)),
				|act| {
					let task = tasks.task(of(act));
					Box::pin(async move { task.await?.is_none().xok() })
				},
			)
			.await?;
		// 3. put beneath another
		let beneath = |act| -> Reply<TrackedTask> {
			let (api, task) = (api.clone(), of(act));
			let place = TaskPlace {
				parent: Some("TaskOf1".into()),
				previous: Some("TaskOf5".into()),
				list: Some(GoogleTasksMock::LIST.into()),
			};
			Box::pin(async move { api.move_task(task, place).await })
		};
		checks
			.settles("move", ready, beneath, |act| {
				let (api, task) = (api.clone(), of(act));
				Box::pin(async move {
					let task = api.task(&task).await?.unwrap();
					(task.parent.as_deref() == Some("TaskOf1")).xok()
				})
			})
			.await?;
		// 4. to another list, once
		let away = || TaskPlace {
			list: Some(GoogleTasksMock::OTHER.into()),
			..default()
		};
		let moved = api.move_task(GoogleTasksMock::task(8), away()).await?;
		moved.task.board().as_str().xpect_eq(GoogleTasksMock::OTHER);
		tasks.task(moved.task).await?.xpect_some();
		tasks.task(GoogleTasksMock::task(8)).await?.xpect_none();
		scene.mock.fail_after(1, MockFault::LoseReply);
		api.move_task(GoogleTasksMock::task(5), away())
			.await
			.unwrap_err()
			.downcast_ref::<ApiError>()
			.unwrap()
			.failure
			.kind
			.xpect_eq(ApiFailureKind::OutcomeUnknown);
		OK
	})
	.await;
}

/// A list is made once for each token.
#[beet::test(timeout_ms = 30_000)]
async fn makes_a_list_once() {
	with_scene(&GoogleTasksMock::new(), "", |scene| async move {
		let tasks = scene.handle::<TaskTracker>().await?;
		let api = scene.own::<GoogleTasksApi>().await?;
		let receipts =
			CallReceipts::new(scene.tables().await?, GoogleTasks::ID, "office");
		let title = |act: usize| format!("List {act}");
		ContractChecks::new(&scene.mock)
			.act(
				"create list",
				false,
				|act, token| api.create_list(&receipts, title(act), token),
				|act| {
					let tasks = tasks.clone();
					Box::pin(async move {
						let mut count = 0;
						let mut page = None;
						loop {
							let boards = tasks.boards(page).await?;
							count += boards
								.items
								.iter()
								.filter(|board| board.name == title(act))
								.count();
							match boards.next {
								Some(next) => page = Some(next),
								None => return Ok(count),
							}
						}
					})
				},
			)
			.await
	})
	.await;
}
