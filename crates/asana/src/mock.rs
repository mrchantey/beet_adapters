//! [`MockAsana`], a user's projects at Asana, and the suites run over it.
//!
//! Written from Asana's
//! [OpenAPI schema](https://raw.githubusercontent.com/Asana/openapi/master/defs/asana_oas.yaml),
//! named below as the schema, and the pages of its
//! [guides](https://developers.asana.com/docs/overview) cited where each is
//! followed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const WORKSPACE: &str = "14916";
/// A second, holding [`ELSEWHERE`] alone.
const ANOTHER: &str = "14917";
const BOARD: &str = "1331";
/// A second, with nothing in it.
const EMPTY: &str = "1332";
const ELSEWHERE: &str = "1333";
const TODO: &str = "7001";
const DOING: &str = "7002";
/// Of [`EMPTY`].
const THERE: &str = "7003";
const USER: &str = "5001";
const OTHER: &str = "5002";
/// How many tasks make three pages of a hundred.
const MANY: usize = 205;
/// The project's own task, in [`EMPTY`] alone.
const AWAY: &str = "9001";
/// A task of the first task's.
const WITHIN: &str = "9002";

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockAsana(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// As the schema has one, `project` and `section` told by `memberships`.
	tasks: Vec<Json>,
	/// Each with the project it is of beside it.
	events: Vec<(SmolStr, Json)>,
	webhooks: Vec<Json>,
	/// How many ids and times have been made.
	made: i64,
}

type MockAnswer = (StatusCode, Json);

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

fn data(value: Json) -> MockAnswer {
	(StatusCode::OK, json!({ "data": value }))
}

/// By [errors](https://developers.asana.com/docs/errors).
fn refused(status: StatusCode, message: &str) -> MockAnswer {
	(status, json!({ "errors": [{ "message": message }] }))
}

fn not_found() -> MockAnswer {
	refused(StatusCode::NOT_FOUND, "task: Unknown object")
}

fn invalid(message: &str) -> MockAnswer {
	refused(StatusCode::BAD_REQUEST, message)
}

/// By [getting events](https://developers.asana.com/reference/getevents), "the
/// response will be the same as for an expired sync token".
fn expired(sync: usize) -> MockAnswer {
	(
		StatusCode::new(412),
		json!({
			"errors": [{ "message": "Sync token invalid or too old. If you are attempting to keep resources in sync, you must fetch the full dataset for this query now and use the new sync token for the next sync." }],
			"sync": format!("sync{sync}"),
		}),
	)
}

fn named(kind: &str, gid: &str, name: &str) -> Json {
	json!({ "gid": gid, "resource_type": kind, "name": name })
}

fn sections(project: &str) -> Vec<Json> {
	match project {
		BOARD => vec![
			named("section", TODO, "To do"),
			named("section", DOING, "Doing"),
		],
		EMPTY => vec![named("section", THERE, "Untitled section")],
		_ => Vec::new(),
	}
}

/// The section of this id, with its project.
fn section(gid: &str) -> Option<(&'static str, Json)> {
	[BOARD, EMPTY].into_iter().find_map(|project| {
		sections(project)
			.into_iter()
			.find(|section| text(section, "gid") == gid)
			.map(|section| (project, section))
	})
}

fn users() -> Vec<Json> {
	vec![
		named("user", USER, "Wren Example"),
		named("user", OTHER, "Robin Example"),
	]
}

fn membership(section_gid: &str) -> Json {
	let (project, section) = section(section_gid).unwrap();
	json!({ "project": named("project", project, "Garden"), "section": section })
}

fn task(gid: &str, name: &str, memberships: Json) -> Json {
	json!({
		"gid": gid,
		"resource_type": "task",
		"resource_subtype": "default_task",
		"name": name,
		"notes": "",
		"completed": false,
		"due_on": null,
		"due_at": null,
		"assignee": null,
		"memberships": memberships,
		"modified_at": "2026-02-03T04:05:06.789Z",
		"permalink_url": format!("https://app.asana.com/1/{WORKSPACE}/task/{gid}"),
	})
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut tasks = (1..=MANY)
			.map(|index| {
				let mut task = task(
					&format!("{}", 2_000 + index),
					&format!("Task {index}"),
					json!([membership(TODO)]),
				);
				task["completed"] = json!(index % 5 == 0);
				if index == 1 {
					// of two projects, the other listed first
					task["memberships"] =
						json!([membership(THERE), membership(DOING)]);
					task["due_on"] = json!("2026-07-01");
					task["due_at"] = json!("2026-07-01T09:00:00.000Z");
				}
				task
			})
			.collect::<Vec<_>>();
		// neither of these is a task of the board
		tasks.push(task(AWAY, "Elsewhere", json!([membership(THERE)])));
		tasks.push(task(WITHIN, "A part of it", json!([])));
		Self {
			tasks,
			events: default(),
			webhooks: default(),
			made: 0,
		}
	}
}

impl MockAccount {
	fn id(&mut self) -> String {
		self.made += 1;
		format!("{}", 100_000 + self.made)
	}

	/// A time after every other it has given.
	fn time(&mut self) -> String {
		self.made += 1;
		Timestamp::from_millis(Timestamp::now().millis() + self.made)
			.format_iso8601()
	}

	/// Tell each project `index` is in what happened to it.
	fn tell(&mut self, index: usize, action: &str, parent: Json) {
		let projects = self.tasks[index]["memberships"]
			.as_array()
			.unwrap()
			.iter()
			.map(|held| SmolStr::from(text(&held["project"], "gid")))
			.collect::<Vec<_>>();
		let resource = json!({
			"gid": self.tasks[index]["gid"],
			"resource_type": "task",
			"name": self.tasks[index]["name"],
		});
		let created = self.time();
		let mut event = json!({
			"user": named("user", USER, "Wren Example"),
			"created_at": created,
			"type": "task",
			"action": action,
			"resource": resource,
			"parent": parent,
		});
		if action == "changed" {
			event["change"] = json!({ "field": "name", "action": "changed" });
		}
		// what people read of it, which is no task
		let mut story = event.clone();
		story["resource"] =
			json!({ "gid": self.id(), "resource_type": "story" });
		story["action"] = json!("added");
		story["parent"] = event["resource"].clone();
		for project in projects {
			self.events.push((project.clone(), event.clone()));
			self.events.push((project, story.clone()));
		}
	}

	/// The page a request asks for, by
	/// [pagination](https://developers.asana.com/docs/pagination).
	fn page(items: Vec<Json>, params: &RequestParams) -> MockAnswer {
		let limit = params
			.get("limit")
			.and_then(|limit| limit.parse::<usize>().ok())
			.filter(|limit| (1..=100).contains(limit));
		let Some(limit) = limit else {
			return invalid("limit: Must be between 1 and 100");
		};
		let start = match params.get("offset") {
			None => 0,
			Some(offset) => match offset
				.strip_prefix("eyJ")
				.and_then(|offset| offset.parse::<usize>().ok())
			{
				Some(start) => start,
				None => {
					return invalid("offset: Your pagination token is invalid");
				}
			},
		};
		let end = start + limit;
		let next = (end < items.len()).then(|| {
			json!({
				"offset": format!("eyJ{end}"),
				"path": "/tasks",
				"uri": "https://app.asana.com/api/1.0/tasks",
			})
		});
		(
			StatusCode::OK,
			json!({
				"data": items
					.into_iter()
					.skip(start)
					.take(limit)
					.collect::<Vec<_>>(),
				"next_page": next,
			}),
		)
	}

	/// `value` with no field but its id and those asked for, by
	/// [output options](https://developers.asana.com/docs/inputoutput-options).
	fn select(value: &Json, paths: &[Vec<&str>]) -> Json {
		match value {
			Json::Array(items) => {
				items.iter().map(|item| Self::select(item, paths)).collect()
			}
			Json::Object(fields) => fields
				.iter()
				.filter_map(|(key, value)| {
					let within = paths
						.iter()
						.filter(|path| path.first() == Some(&key.as_str()))
						.map(|path| path[1..].to_vec())
						.collect::<Vec<_>>();
					let is_asked = key == "gid" || !within.is_empty();
					is_asked
						.then(|| (key.clone(), Self::select(value, &within)))
				})
				.collect::<serde_json::Map<_, _>>()
				.into(),
			value => value.clone(),
		}
	}

	/// By [events](https://developers.asana.com/reference/getevents), a hundred
	/// for each token.
	fn list_events(&self, params: &RequestParams) -> MockAnswer {
		let events = self
			.events
			.iter()
			.filter(|(project, _)| {
				Some(project.as_str()) == params.get("resource")
			})
			.map(|(_, event)| event.clone())
			.collect::<Vec<_>>();
		let sync = params
			.get("sync")
			.and_then(|sync| sync.strip_prefix("sync"))
			.and_then(|sync| sync.parse::<usize>().ok());
		let Some(sync) = sync else {
			return expired(events.len());
		};
		let end = (sync + 100).min(events.len());
		(
			StatusCode::OK,
			json!({
				"data": events[sync..end],
				"sync": format!("sync{end}"),
				"has_more": end < events.len(),
			}),
		)
	}

	/// Write the fields of a body over the task at `index`, answering what is
	/// wrong with one.
	fn write(&mut self, index: usize, fields: &Json) -> Option<MockAnswer> {
		let fields = fields.as_object().cloned().unwrap_or_default();
		if fields.contains_key("due_on") && fields.contains_key("due_at") {
			return invalid("due_on: Cannot be set with due_at").xsome();
		}
		for (key, value) in fields {
			let task = &mut self.tasks[index];
			match (key.as_str(), value.as_str()) {
				("name" | "notes" | "completed", _) => task[&key] = value,
				("due_on", day) => {
					if day.is_some_and(|day| {
						PrecisionDate::parse(day).ok().is_none_or(|day| {
							day.precision() != DatePrecision::YearMonthDay
						})
					}) {
						return invalid("due_on: Not a date").xsome();
					}
					task["due_at"] = Json::Null;
					task["due_on"] = value;
				}
				("due_at", Some(time)) => {
					let Some(time) = Timestamp::parse_rfc3339(time) else {
						return invalid("due_at: Not a time").xsome();
					};
					let time = time.format_iso8601();
					task["due_on"] = json!(time[..10]);
					task["due_at"] = json!(time);
				}
				("assignee", None) => task["assignee"] = Json::Null,
				("assignee", Some(gid)) => {
					let user = users()
						.into_iter()
						.find(|user| text(user, "gid") == gid);
					let Some(user) = user else {
						return invalid("assignee: Unknown object").xsome();
					};
					task["assignee"] = user;
				}
				_ => {
					return invalid(&format!(
						"{key}: Cannot write this property"
					))
					.xsome();
				}
			}
		}
		let time = self.time();
		self.tasks[index]["modified_at"] = json!(time);
		None
	}

	/// By [create a task](https://developers.asana.com/reference/createtask).
	fn create(&mut self, body: &Json) -> MockAnswer {
		let mut fields = body.clone();
		let Some(fields_held) = fields.as_object_mut() else {
			return invalid("data: Missing input");
		};
		let projects = fields_held.remove("projects").unwrap_or_default();
		let placed = fields_held.remove("memberships").unwrap_or_default();
		let Some(project) = projects[0].as_str().map(SmolStr::new) else {
			return invalid("workspace: Missing input");
		};
		let held = match placed[0]["section"].as_str() {
			None => sections(&project)
				.last()
				.map(|section| text(section, "gid").to_string()),
			Some(gid) => section(gid)
				.filter(|(of, _)| *of == project && placed[0]["project"] == *of)
				.map(|_| gid.to_string()),
		};
		let Some(held) = held else {
			return invalid("section: Not in the project");
		};
		let id = self.id();
		self.tasks.push(task(&id, "", json!([membership(&held)])));
		let index = self.tasks.len() - 1;
		if let Some(answer) = self.write(index, &fields) {
			self.tasks.pop();
			return answer;
		}
		self.tell(index, "added", named("project", &project, "Garden"));
		self.tell(index, "added", named("section", &held, ""));
		(
			StatusCode::CREATED,
			json!({ "data": self.tasks[index].clone() }),
		)
	}

	/// By [add a task to a section](https://developers.asana.com/reference/addtaskforsection),
	/// which "will remove the task from other sections of the project".
	fn add_to_section(&mut self, gid: &str, body: &Json) -> MockAnswer {
		let (Some((project, _)), Some(index)) =
			(section(gid), self.index(text(body, "task")))
		else {
			return not_found();
		};
		let left = self.tasks[index]["memberships"]
			.as_array()
			.unwrap()
			.iter()
			.find(|held| held["project"]["gid"] == project)
			.map(|held| held["section"].clone());
		if let Some(left) = left {
			self.tell(index, "removed", left);
		}
		let held = self.tasks[index]["memberships"].as_array_mut().unwrap();
		held.retain(|held| held["project"]["gid"] != project);
		held.push(membership(gid));
		self.tell(index, "added", named("section", gid, ""));
		data(json!({}))
	}

	fn index(&self, gid: &str) -> Option<usize> {
		self.tasks.iter().position(|task| text(task, "gid") == gid)
	}

	fn remove(&mut self, index: usize) -> MockAnswer {
		self.tell(index, "deleted", Json::Null);
		self.tasks.remove(index);
		data(json!({}))
	}

	/// By
	/// [the webhook handshake](https://developers.asana.com/docs/webhooks-guide#the-webhook-handshake),
	/// taken to have gone well.
	fn add_webhook(&mut self, body: &Json) -> MockAnswer {
		let is_held = self.webhooks.iter().any(|held| {
			held["target"] == body["target"]
				&& held["resource"]["gid"] == body["resource"]
		});
		if is_held {
			return refused(
				StatusCode::FORBIDDEN,
				"This webhook is already registered",
			);
		}
		let gid = self.id();
		let webhook = json!({
			"gid": gid,
			"resource_type": "webhook",
			"active": true,
			"resource": { "gid": body["resource"], "resource_type": "project" },
			"target": body["target"],
			"filters": body["filters"],
		});
		self.webhooks.push(webhook.clone());
		(
			StatusCode::CREATED,
			json!({ "data": webhook, "X-Hook-Secret": format!("key{gid}") }),
		)
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let body = &body["data"];
		match (method, path) {
			(HttpMethod::Get, ["users", "me"]) => data(users()[0].clone()),
			(HttpMethod::Get, ["users"]) => match params.get("workspace") {
				Some(WORKSPACE) => Self::page(users(), params),
				_ => invalid("workspace: Missing input"),
			},
			(HttpMethod::Get, ["workspaces"]) => Self::page(
				vec![
					named("workspace", WORKSPACE, "Workshop"),
					named("workspace", ANOTHER, "Home"),
				],
				params,
			),
			(HttpMethod::Get, ["projects"]) => {
				if params.get("archived") != Some("false") {
					return invalid("archived: one is archived");
				}
				match params.get("workspace") {
					Some(WORKSPACE) => Self::page(
						vec![
							named("project", BOARD, "Garden"),
							named("project", EMPTY, "Kitchen"),
						],
						params,
					),
					Some(ANOTHER) => Self::page(
						vec![named("project", ELSEWHERE, "Attic")],
						params,
					),
					_ => invalid("workspace: Missing input"),
				}
			}
			(HttpMethod::Get, ["projects", BOARD | EMPTY]) => data(json!({
				"gid": path[1],
				"resource_type": "project",
				"workspace": named("workspace", WORKSPACE, "Workshop"),
			})),
			(
				HttpMethod::Get,
				["projects", project @ (BOARD | EMPTY), "sections"],
			) => Self::page(sections(project), params),
			(
				HttpMethod::Get,
				["projects", project @ (BOARD | EMPTY), "tasks"],
			) => {
				let is_open_only = params.get("completed_since") == Some("now");
				let tasks = self
					.tasks
					.iter()
					.filter(|task| {
						task["memberships"]
							.as_array()
							.unwrap()
							.iter()
							.any(|held| held["project"]["gid"] == *project)
							&& !(is_open_only && task["completed"] == true)
					})
					.cloned()
					.collect();
				Self::page(tasks, params)
			}
			(HttpMethod::Post, ["sections", section, "addTask"]) => {
				self.add_to_section(section, body)
			}
			(HttpMethod::Post, ["tasks"]) => self.create(body),
			(method, ["tasks", gid]) => match (method, self.index(gid)) {
				(HttpMethod::Get, Some(index)) => {
					data(self.tasks[index].clone())
				}
				(HttpMethod::Put, Some(index)) => {
					match self.write(index, body) {
						Some(answer) => answer,
						None => {
							self.tell(index, "changed", Json::Null);
							data(self.tasks[index].clone())
						}
					}
				}
				(HttpMethod::Delete, Some(index)) => self.remove(index),
				_ => not_found(),
			},
			(HttpMethod::Get, ["events"]) => self.list_events(params),
			(HttpMethod::Get, ["webhooks"]) => {
				if params.get("workspace") != Some(WORKSPACE) {
					return invalid("workspace: Missing input");
				}
				let held = self
					.webhooks
					.iter()
					.filter(|webhook| {
						params
							.get("resource")
							.is_none_or(|of| webhook["resource"]["gid"] == *of)
					})
					.cloned()
					.collect();
				Self::page(held, params)
			}
			(HttpMethod::Post, ["webhooks"]) => self.add_webhook(body),
			(HttpMethod::Delete, ["webhooks", gid]) => {
				let index = self
					.webhooks
					.iter()
					.position(|webhook| text(webhook, "gid") == *gid);
				match index {
					Some(index) => {
						self.webhooks.remove(index);
						data(json!({}))
					}
					None => not_found(),
				}
			}
			_ => not_found(),
		}
	}
}

impl MockAsana {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}
}

impl VendorMock for MockAsana {
	fn install(&self, app: &mut App) { app.add_plugins(AsanaPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			if parts.headers.first_raw("authorization")
				!= Some(format!("Bearer {TOKEN}")).as_deref()
			{
				let status = StatusCode::UNAUTHORIZED;
				return Self::response(refused(status, "Not Authorized")).xok();
			}
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				// `api/1.0`
				.skip(2)
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let params = parts.url().params();
			let (status, mut body) =
				this.account().answer(*parts.method(), &path, params, body);
			if let Some(fields) = params.get("opt_fields") {
				let paths = fields
					.split(',')
					.map(|path| path.split('.').collect::<Vec<_>>())
					.collect::<Vec<_>>();
				let selected = MockAccount::select(&body["data"], &paths);
				if !body["data"].is_null() {
					body["data"] = selected;
				}
			}
			Self::response((status, body)).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => {
				refused(StatusCode::UNAUTHORIZED, "Not Authorized")
			}
			MockRefusal::Forbidden => refused(
				StatusCode::FORBIDDEN,
				"You do not have access to this project",
			),
			// by its rate limits
			MockRefusal::Throttled { wait } => {
				return Self::response(refused(
					StatusCode::TOO_MANY_REQUESTS,
					"You've made too many requests and hit a rate limit. Please retry after the given amount of time.",
				))
				.with_header("retry-after", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::NotFound => not_found(),
			MockRefusal::CursorExpired => expired(0),
			MockRefusal::Unavailable => (
				StatusCode::INTERNAL_SERVER_ERROR,
				json!({ "errors": [{
					"message": "Server Error",
					"phrase": "6 sad squid snuggle softly",
				}] }),
			),
			// a personal access token has no scopes, and no quota is
			// documented but by the minute
			MockRefusal::RefusedScope | MockRefusal::QuotaSpent => return None,
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				account.create(&json!({
					"name": "Newcomer", "projects": [BOARD],
				}));
			}
			MockEvent::Changes { .. } => {
				account.write(1, &json!({ "name": "Changed" }));
				account.tell(1, "changed", Json::Null);
			}
			MockEvent::Vanishes { .. } => {
				account.remove(2);
			}
		}
	}
}

/// The token, as [`MockTransport`] is given it.
const TOKEN: &str = "2/5001/9999:exampletoken";
const HOOK_URL: &str = "https://example.com/changes/hook/asana";

mod test {
	use super::*;

	fn transport(mock: &MockAsana) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("asana", TOKEN)
	}

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<AsanaAccount bx:ref="asana" name="workshop" secret="asana"/>
			<Asana account=$entity:asana {product}/>"#
		)
	}

	fn board(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	fn task(id: &str) -> TaskRef {
		TaskRef::new(board(BOARD), TaskId::parse(id).unwrap()).unwrap()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks() {
		let mock = MockAsana::default();
		let ids = TaskMockIds {
			board: board(BOARD),
			tasks: mock.account().tasks[..MANY]
				.iter()
				.map(|held| task(text(held, "gid")))
				.collect(),
			status: TaskStatusId::parse(DOING).unwrap(),
			assignee: AssigneeId::parse(OTHER).unwrap(),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				TaskTracker::run(tasks, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// The projects of each workspace are listed, an id at a time.
	#[beet::test]
	async fn lists_every_workspace() {
		transport(&MockAsana::default())
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				let first = tasks.boards(None).await?;
				first.items.len().xpect_eq(2);
				let second = tasks.boards(first.next).await?;
				second.items[0].name.as_str().xpect_eq("Attic");
				second.next.xpect_none();
				OK
			})
			.await
			.unwrap();
	}

	/// A task is read as the project asked for has it, and what is not in it is
	/// no task of it, however it is asked for.
	#[beet::test]
	async fn reads_a_task_as_its_project_has_it() {
		let mock = MockAsana::default();
		let account = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				let first = tasks.task(task("2001")).await?.unwrap();
				first.status.unwrap().name.as_str().xpect_eq("Doing");
				first.due.xpect_eq(
					PrecisionDate::parse("2026-07-01T09:00:00Z").ok(),
				);
				first
					.modified
					.format_iso8601()
					.xpect_eq("2026-02-03T04:05:06.789Z");

				for id in [AWAY, WITHIN] {
					tasks.task(task(id)).await?.xpect_none();
					let before = account.account().tasks.clone();
					// which would put it in the project
					let status = TaskStatusId::parse(DOING)?;
					tasks
						.apply(task(id), TaskOp::SetStatus(status))
						.await
						.xpect_err();
					tasks.remove(task(id)).await.xpect_err();
					account.account().tasks.clone().xpect_eq(before);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// What Asana would do elsewhere, or answer otherwise, is refused before it
	/// is asked.
	#[beet::test]
	async fn refuses_what_is_not_its_projects() {
		transport(&MockAsana::default())
			.run(&scene(r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				tasks
					.apply(
						task("2001"),
						TaskOp::SetStatus(TaskStatusId::parse(THERE)?),
					)
					.await
					.unwrap_err()
					.downcast_ref::<TaskError>()
					.cloned()
					.unwrap()
					.to_string()
					.xpect_contains("To do, Doing");
				tasks
					.task(task("external"))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("which is digits");
				OK
			})
			.await
			.unwrap();
	}

	fn watched() -> String {
		scene(&format!(r#"projects=["{BOARD}"] watch=["tasks"]"#))
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		transport(&MockAsana::default())
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// More events than a token gives are all read, a task changed often within
	/// one page of them being told of once.
	#[beet::test(timeout_ms = 30_000)]
	async fn follows_a_busy_project() {
		let mock = MockAsana::default();
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				feed.pass().await?.landed.xpect_eq(0);
				// four events each, twenty five to a page
				for _ in 0..60 {
					account.happen(MockEvent::Arrives {
						resource: "tasks".into(),
					});
				}
				feed.pass().await?.landed.xpect_eq(60);
				for _ in 0..10 {
					account.happen(MockEvent::Changes {
						resource: "tasks".into(),
					});
				}
				feed.pass().await?.landed.xpect_eq(61);
				feed.pass().await?.landed.xpect_eq(61);
				OK
			})
			.await
			.unwrap();
	}

	/// `body` as Asana posts it, by
	/// [receiving events](https://developers.asana.com/docs/webhooks-guide#receiving-events),
	/// the signature in hex as its
	/// [example](https://github.com/Asana/devrel-examples/blob/master/javascript/webhooks-nodejs/index.js)
	/// checks it.
	fn delivery(target: &str, key: &str, body: Json) -> Request {
		let body = body.to_string();
		let mac = HmacSha256::sign(key.as_bytes(), body.as_bytes());
		Request::post(target)
			.with_header_raw("x-hook-signature", &digest_ext::to_hex(&mac))
			.with_body(body)
	}

	/// The key of the webhook at `index`, as the mock makes one.
	fn key(webhook: &Json) -> String { format!("key{}", text(webhook, "gid")) }

	/// A handshake is said back, and a delivery taken by the key of the project
	/// its address names and no other.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockAsana::default();
		let account = mock.clone();
		let scene = scene(&format!(
			r#"projects=["{BOARD}", "{EMPTY}"] watch=["tasks"]"#
		));
		transport(&mock)
			.run(&scene, async move |scene| {
				let hook = scene.hook().await?;
				let deliver = async |request: Request| {
					let (parts, body) = request.into_parts();
					let body = body.into_bytes().await?;
					hook.deliver(&parts, &body, Timestamp::now()).await
				};
				// 1. asked before the webhook is made
				let target = format!("{HOOK_URL}?project={BOARD}");
				let handshake = Request::post(&target)
					.with_header_raw("x-hook-secret", "b537207f20cbfa02");
				let answer = deliver(handshake).await?.unwrap();
				answer.status().xpect_eq(StatusCode::OK);
				answer
					.parts
					.headers
					.first_raw("x-hook-secret")
					.unwrap()
					.xpect_eq("b537207f20cbfa02");

				// 2. then what happens
				hook.register(Url::parse("https://example.com")?).await?;
				let held = account.account().webhooks.clone();
				held.len().xpect_eq(2);
				text(&held[0], "target").xpect_eq(target.as_str());
				account.happen(MockEvent::Arrives {
					resource: "tasks".into(),
				});
				let event = account.account().events[0].1.clone();
				let body = json!({ "events": [event] });
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: delivery(&target, &key(&held[0]), body.clone()),
						old: None,
					})
					.await?;

				// 3. by another project's key, or for one not watched
				deliver(delivery(&target, &key(&held[1]), body.clone()))
					.await?
					.xpect_none();
				let elsewhere = format!("{HOOK_URL}?project={ELSEWHERE}");
				deliver(delivery(&elsewhere, &key(&held[0]), body.clone()))
					.await?
					.xpect_none();

				// 4. a heartbeat wakes nothing
				let read = async |request: Request| {
					let (parts, body) = request.into_parts();
					hook.hook.read(parts, body.into_bytes().await?).await
				};
				let beat = json!({ "events": [] });
				let beat = delivery(&target, &key(&held[0]), beat);
				matches!(
					read(beat).await?,
					HookDelivery::Changes(changes) if changes.is_empty()
				)
				.xpect_true();
				let good = delivery(&target, &key(&held[0]), body);
				matches!(read(good).await?, HookDelivery::Wake).xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	/// One on each project however often it is asked for, proven by the key of
	/// the last, and none but those at the address ended.
	#[beet::test]
	async fn keeps_one_webhook_a_project() {
		let mock = MockAsana::default();
		mock.account().webhooks.push(json!({
			"gid": "8001", "active": true, "resource": { "gid": BOARD },
			"target": "https://another.example.com/changes/hook/asana",
		}));
		let account = mock.clone();
		transport(&mock)
			.run(&watched(), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				hook.register(base.clone()).await?;
				hook.register(base).await?;
				let held = account.account().webhooks.clone();
				held.len().xpect_eq(2);
				let request = delivery(
					text(&held[1], "target"),
					&key(&held[1]),
					json!({ "events": [] }),
				);
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				hook.deliver(&parts, &body, Timestamp::now())
					.await?
					.xpect_some();
				hook.unregister().await?.xpect_true();
				let left = account.account().webhooks.clone();
				left.len().xpect_eq(1);
				text(&left[0], "gid").xpect_eq("8001");
				OK
			})
			.await
			.unwrap();
	}
}
