//! [`MockJira`], a site, and the suites run over it.
//!
//! Written from Jira's
//! [OpenAPI schema](https://developer.atlassian.com/cloud/jira/platform/swagger-v3.v3.json),
//! named below as the schema, each answer in the shape of its examples, and
//! from the pages cited where each is followed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const SITE: &str = "https://your-domain.atlassian.net";
/// Where a token with scopes is asked for.
const GATEWAY: &str = "https://api.atlassian.com/ex/jira/1324a887";

/// A project of tasks and bugs.
const BOARD: &str = "10000";
/// One of stories and incidents, which needs more of each than Jira does.
const STRICT: &str = "10001";
/// One in which this user may make nothing.
const CLOSED: &str = "10002";

const TASK: &str = "10101";
const BUG: &str = "10102";
const SUBTASK: &str = "10103";
const EPIC: &str = "10104";
const STORY: &str = "10105";
const INCIDENT: &str = "10106";

const TODO: &str = "1";
const DOING: &str = "3";
/// Which takes a reason to go to.
const BLOCKED: &str = "10010";
const DONE: &str = "10011";
/// Of a bug alone, as done as the other.
const REFUSED: &str = "10012";

const USER: &str = "5b10a2844c20165700ede21g";
const OTHER: &str = "557058:f58131cb-b67d-43c7-b30d-6b58d40bd077";

/// How many issues the board has, over three pages.
const MANY: usize = 90;
/// An issue of [`STRICT`].
const AWAY: &str = "20001";

/// A clone is the same site.
#[derive(Clone, Default)]
struct MockJira(Arc<Mutex<MockSite>>);

struct MockSite {
	/// As the schema has one, `created` and `updated` in milliseconds.
	issues: Vec<Json>,
	/// How many ids and times have been made.
	made: i64,
	/// Each request, ie `Get issue/20001`.
	asked: Vec<String>,
	/// Whether it does as asked and then says that it could not.
	fails_after_a_move: bool,
}

type MockAnswer = (u16, Json);

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

/// An `ErrorCollection`.
fn refused(status: u16, message: &str) -> MockAnswer {
	(status, json!({ "errorMessages": [message], "errors": {} }))
}

fn field_refused(field: &str, message: &str) -> MockAnswer {
	(
		400,
		json!({ "errorMessages": [], "errors": { field: message } }),
	)
}

fn no_issue() -> MockAnswer {
	refused(
		404,
		"Issue does not exist or you do not have permission to see it.",
	)
}

fn no_project(id: &str) -> MockAnswer {
	refused(404, &format!("No project could be found with id '{id}'."))
}

fn project(id: &str) -> Option<Json> {
	let (key, name) = match id {
		BOARD => ("GAR", "Garden"),
		STRICT => ("SHE", "Shed"),
		CLOSED => ("OLD", "Old garden"),
		_ => return None,
	};
	json!({
		"id": id,
		"key": key,
		"name": name,
		"self": format!("{SITE}/rest/api/3/project/{id}"),
		"simplified": false,
		"style": "classic",
	})
	.xsome()
}

fn status(id: &str) -> Json {
	let (name, key) = match id {
		TODO => ("To Do", "new"),
		DOING => ("In Progress", "indeterminate"),
		BLOCKED => ("Blocked", "indeterminate"),
		DONE => ("Done", "done"),
		_ => ("Won't do", "done"),
	};
	json!({
		"id": id,
		"name": name,
		"description": "",
		"self": format!("{SITE}/rest/api/3/status/{id}"),
		"statusCategory": { "key": key, "name": key },
	})
}

fn kind(id: &str) -> Json {
	let (name, level) = match id {
		TASK => ("Task", 0),
		BUG => ("Bug", 0),
		SUBTASK => ("Subtask", -1),
		EPIC => ("Epic", 1),
		STORY => ("Story", 0),
		_ => ("Incident", 0),
	};
	json!({
		"id": id,
		"name": name,
		"subtask": level < 0,
		"hierarchyLevel": level,
	})
}

fn kinds(project: &str) -> &'static [&'static str] {
	match project {
		BOARD => &[SUBTASK, EPIC, BUG, TASK],
		STRICT => &[EPIC, STORY, INCIDENT],
		_ => &[],
	}
}

/// The statuses of a type, in the order of nothing in particular.
fn workflow(kind: &str) -> &'static [&'static str] {
	match kind {
		BUG => &[REFUSED, DONE, TODO, DOING],
		_ => &[DONE, DOING, TODO, BLOCKED],
	}
}

/// The ways out of a status: each transition's id, and where it goes.
fn ways(from: &str) -> &'static [(&'static str, &'static str)] {
	match from {
		// two to one place, the first of which asks for a reason
		TODO => &[("21", DOING), ("31", DOING), ("41", DONE), ("51", BLOCKED)],
		DOING => &[("41", DONE), ("51", BLOCKED), ("61", TODO)],
		_ => &[("71", TODO)],
	}
}

/// The fields of a transition's screen, by the schema's `FieldMetadata`.
fn screen(way: &str) -> Json {
	let field = |key: &str, name: &str, has_default: bool| {
		json!({
			"key": key,
			"name": name,
			"required": true,
			"hasDefaultValue": has_default,
			"operations": ["set"],
			"schema": { "type": "string" },
		})
	};
	match way {
		"21" | "51" => {
			json!({ "customfield_10020": field("customfield_10020", "Reason", false) })
		}
		"41" => {
			json!({ "resolution": field("resolution", "Resolution", true) })
		}
		_ => json!({}),
	}
}

/// Everybody at the site, whether they can be assigned an issue beside each.
fn users() -> Vec<(bool, Json)> {
	let user = |id: &str, name: &str, kind: &str| {
		json!({
			"accountId": id,
			"accountType": kind,
			"displayName": name,
			"active": true,
		})
	};
	vec![
		(false, user("qm:1", "Lark Example", "customer")),
		(true, user(USER, "Wren Example", "atlassian")),
		(false, user("5b10", "Finch Example", "atlassian")),
		(true, user(OTHER, "Robin Example", "atlassian")),
		(true, user("712020:1", "Helper", "app")),
	]
}

/// A time as Jira tells it to somebody ten hours ahead of UTC.
fn time(millis: &Json) -> Json {
	let millis = millis.as_i64().unwrap() + 10 * 60 * 60 * 1_000;
	let time = Timestamp::from_millis(millis).format_iso8601();
	json!(time.replace('Z', "+1000"))
}

impl Default for MockSite {
	fn default() -> Self {
		let mut site = Self {
			issues: default(),
			made: 0,
			asked: default(),
			fails_after_a_move: false,
		};
		for index in 1..=MANY {
			site.add(BOARD, TASK, &format!("{}", 10_000 + index), "Water");
			let fields = &mut site.issues[index - 1]["fields"];
			fields["summary"] = json!(format!("Task {index}"));
			if index % 5 == 0 {
				fields["status"] = status(DONE);
			}
		}
		site.issues[0]["fields"]["duedate"] = json!("2026-07-01");
		site.issues[0]["fields"]["assignee"] = users()[1].1.clone();
		site.add(STRICT, STORY, AWAY, "Elsewhere");
		// from here on it is now
		site.made = 0;
		for issue in &mut site.issues {
			issue["fields"]["updated"] = json!(1_767_225_600_000_i64);
		}
		site
	}
}

impl MockSite {
	/// A time after every other it has given.
	fn now(&mut self) -> Json {
		self.made += 1;
		json!(Timestamp::now().millis() + self.made)
	}

	/// An issue as one is made, in the first status of its workflow.
	fn add(&mut self, of: &str, kind_id: &str, id: &str, summary: &str) {
		let now = self.now();
		let project = project(of).unwrap();
		self.issues.push(json!({
			"id": id,
			"key": format!("{}-{id}", text(&project, "key")),
			"self": format!("{SITE}/rest/api/3/issue/{id}"),
			"expand": "",
			"fields": {
				"summary": summary,
				"description": null,
				"status": status(TODO),
				"project": project,
				"issuetype": kind(kind_id),
				"duedate": null,
				"assignee": null,
				"created": now,
				"updated": now,
			},
		}));
	}

	/// By its id, else its key whatever its case.
	fn index(&self, id: &str) -> Option<usize> {
		self.issues.iter().position(|issue| {
			text(issue, "id") == id
				|| text(issue, "key").eq_ignore_ascii_case(id)
		})
	}

	/// `issue` with the fields asked for and no others.
	fn select(issue: &Json, fields: &[&str]) -> Json {
		let mut selected = issue.clone();
		selected["fields"] = issue["fields"]
			.as_object()
			.unwrap()
			.iter()
			.filter(|(name, _)| fields.contains(&name.as_str()))
			.map(|(name, value)| {
				let value = match name.as_str() {
					"created" | "updated" => time(value),
					_ => value.clone(),
				};
				(name.clone(), value)
			})
			.collect::<serde_json::Map<_, _>>()
			.into();
		selected
	}

	/// Whether `issue` answers a clause of
	/// [JQL](https://support.atlassian.com/jira-software-cloud/docs/jql-fields/),
	/// `None` for one that is not known here.
	fn meets(issue: &Json, clause: &str) -> Option<bool> {
		let fields = &issue["fields"];
		if let Some(project) = clause.strip_prefix("project = ") {
			return (text(&fields["project"], "id") == project).xsome();
		}
		if let Some(since) = clause.strip_prefix("updated >= ") {
			let since = since.parse::<i64>().ok()?;
			return (fields["updated"].as_i64()? >= since).xsome();
		}
		(clause == "statusCategory != Done")
			.then(|| text(&fields["status"]["statusCategory"], "key") != "done")
	}

	/// By the schema's `/rest/api/3/search/jql`, where "API may return fewer
	/// items per page where a large number of fields or properties are
	/// requested".
	fn search(&self, body: &Json) -> MockAnswer {
		let invalid = || refused(400, "Error in the JQL Query");
		let Some((clauses, order)) = text(body, "jql").split_once(" ORDER BY ")
		else {
			return invalid();
		};
		let Some(order @ ("created" | "updated")) = order.strip_suffix(" ASC")
		else {
			return invalid();
		};
		let clauses = clauses.split(" AND ").collect::<Vec<_>>();
		let known = clauses
			.iter()
			.find_map(|clause| clause.strip_prefix("project = "));
		match known {
			Some(id) if project(id).is_none() => {
				return refused(
					400,
					&format!(
						"The value '{id}' does not exist for the field 'project'."
					),
				);
			}
			Some(_) => {}
			None => {
				return refused(
					400,
					"Unbounded JQL queries are not allowed here.",
				);
			}
		}
		let mut found = Vec::new();
		for issue in &self.issues {
			let mut is_met = true;
			for clause in &clauses {
				match Self::meets(issue, clause) {
					Some(meets) => is_met &= meets,
					None => return invalid(),
				}
			}
			if is_met {
				found.push(issue);
			}
		}
		found.sort_by_key(|issue| issue["fields"][order].as_i64());
		// ids alone, where nothing says otherwise
		let fields = body["fields"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(Json::as_str)
			.collect::<Vec<_>>();
		let limit = body["maxResults"].as_u64().unwrap_or(50) as usize;
		let limit = limit.min(if fields.len() > 1 { 40 } else { 5_000 });
		let start = match body["nextPageToken"].as_str() {
			None => 0,
			Some(token) => match token
				.strip_prefix("page")
				.and_then(|start| start.parse::<usize>().ok())
			{
				Some(start) => start,
				None => return refused(400, "The page token is invalid."),
			},
		};
		let end = start + limit;
		let mut answer = json!({
			"isLast": end >= found.len(),
			"issues": found
				.iter()
				.skip(start)
				.take(limit)
				.map(|issue| Self::select(issue, &fields))
				.collect::<Vec<_>>(),
		});
		if end < found.len() {
			answer["nextPageToken"] = json!(format!("page{end}"));
		}
		(200, answer)
	}

	/// Write the fields of a body over the issue at `index`, answering what is
	/// wrong with one.
	fn write(&mut self, index: usize, fields: &Json) -> Option<MockAnswer> {
		for (name, value) in fields.as_object().cloned().unwrap_or_default() {
			let value = match (name.as_str(), value.as_str()) {
				("summary", Some(summary)) => match summary.trim().is_empty() {
					true => {
						return field_refused(
							"summary",
							"You must specify a summary of the issue.",
						)
						.xsome();
					}
					false => value,
				},
				("description", None) if Self::is_document(&value) => value,
				("duedate", day) => match day.map(PrecisionDate::parse) {
					None | Some(Ok(PrecisionDate::YearMonthDay(_))) => value,
					_ => {
						return field_refused("duedate", "Not a date").xsome();
					}
				},
				("assignee", None) => match Self::user(text(&value, "id")) {
					Some(user) => user,
					None => {
						return field_refused(
							"assignee",
							"User cannot be assigned issues.",
						)
						.xsome();
					}
				},
				_ => {
					return field_refused(
						&name,
						&format!(
							"Field '{name}' cannot be set. It is not on the \
							 appropriate screen, or unknown."
						),
					)
					.xsome();
				}
			};
			self.issues[index]["fields"][&name] = value;
		}
		let now = self.now();
		self.issues[index]["fields"]["updated"] = now;
		None
	}

	/// By the
	/// [structure](https://developer.atlassian.com/cloud/jira/platform/apis/document/structure/)
	/// of a document, whose text is never empty.
	fn is_document(value: &Json) -> bool {
		fn is_node(node: &Json) -> bool {
			let is_text = match text(node, "type") {
				"" => false,
				"text" => !text(node, "text").is_empty(),
				_ => true,
			};
			is_text
				&& node["content"]
					.as_array()
					.is_none_or(|within| within.iter().all(is_node))
		}
		text(value, "type") == "doc" && value["version"] == 1 && is_node(value)
	}

	fn user(id: &str) -> Option<Json> {
		users()
			.into_iter()
			.find(|(is_assignable, user)| {
				*is_assignable && text(user, "accountId") == id
			})
			.map(|(_, user)| user)
	}

	fn create(&mut self, body: &Json) -> MockAnswer {
		let mut fields = body["fields"].clone();
		let Some(held) = fields.as_object_mut() else {
			return refused(400, "Field 'summary' is required");
		};
		let of = held.remove("project").unwrap_or_default();
		let of = text(&of, "id");
		let kind_id = held.remove("issuetype").unwrap_or_default();
		let kind_id = text(&kind_id, "id");
		if project(of).is_none() {
			return field_refused(
				"project",
				"Specify a valid project ID or key",
			);
		}
		if !kinds(of).contains(&kind_id) || kind_id == SUBTASK {
			return field_refused("issuetype", "Specify a valid issue type");
		}
		if of == STRICT {
			return field_refused("customfield_10030", "Team is required.");
		}
		let id = format!("{}", 30_000 + self.issues.len());
		self.add(of, kind_id, &id, "");
		let index = self.issues.len() - 1;
		if let Some(answer) = self.write(index, &fields) {
			self.issues.pop();
			return answer;
		}
		let issue = &self.issues[index];
		(
			201,
			json!({ "id": issue["id"], "key": issue["key"], "self": issue["self"] }),
		)
	}

	/// By the schema, "The fields that can be set are determined using Get
	/// create issue metadata".
	fn create_fields(of: &str) -> MockAnswer {
		let field = |key: &str, name: &str, required: bool| {
			json!({
				"fieldId": key,
				"key": key,
				"name": name,
				"required": required,
				"hasDefaultValue": false,
				"operations": ["set"],
			})
		};
		let mut fields = vec![
			field("project", "Project", true),
			field("issuetype", "Issue Type", true),
			field("summary", "Summary", true),
			field("reporter", "Reporter", true),
			field("duedate", "Due date", false),
		];
		if of == STRICT {
			fields.push(field("customfield_10030", "Team", true));
		}
		(
			200,
			json!({ "startAt": 0, "maxResults": 200, "total": fields.len(), "fields": fields }),
		)
	}

	/// By transition issue, one of the ways out of where it is.
	fn transition(&mut self, index: usize, body: &Json) -> MockAnswer {
		let way = text(&body["transition"], "id");
		let from = text(&self.issues[index]["fields"]["status"], "id");
		let to = ways(from).iter().find(|(id, _)| *id == way);
		let is_filled = screen(way)
			.as_object()
			.unwrap()
			.values()
			.all(|field| field["hasDefaultValue"] == true);
		match to {
			Some((_, to)) if is_filled => {
				self.issues[index]["fields"]["status"] = status(to);
				let now = self.now();
				self.issues[index]["fields"]["updated"] = now;
				match self.fails_after_a_move {
					true => refused(502, "Bad gateway"),
					false => (204, Json::Null),
				}
			}
			Some(_) => {
				field_refused("customfield_10020", "Reason is required.")
			}
			None => refused(
				400,
				&format!("Transition id '{way}' is not valid for this issue."),
			),
		}
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> MockAnswer {
		let number = |name: &str| {
			params
				.get(name)
				.and_then(|value| value.parse::<usize>().ok())
		};
		match (method, path) {
			(HttpMethod::Get, ["myself"]) => (200, users()[1].1.clone()),
			// two at a time, "the maximum number" being no promise of it
			(HttpMethod::Get, ["project", "search"]) => {
				let all = [BOARD, STRICT, CLOSED];
				let start = number("startAt").unwrap_or_default();
				let values = all
					.into_iter()
					.skip(start)
					.take(number("maxResults").unwrap_or(50).min(2))
					.filter_map(project)
					.collect::<Vec<_>>();
				(
					200,
					json!({
						"startAt": start,
						"maxResults": 2,
						"total": all.len(),
						"isLast": start + values.len() >= all.len(),
						"values": values,
					}),
				)
			}
			(HttpMethod::Get, ["project", id, rest @ ..]) => {
				let Some(found) = project(id) else {
					return no_project(id);
				};
				match rest {
					[] => (200, found),
					["statuses"] => kinds(id)
						.iter()
						.map(|kind_id| {
							let mut kind = kind(kind_id);
							kind["statuses"] = workflow(kind_id)
								.iter()
								.map(|id| status(id))
								.collect();
							kind
						})
						.collect::<Json>()
						.xmap(|kinds| (200, kinds)),
					_ => refused(404, "null for uri"),
				}
			}
			// of the users in the range, those that can be assigned
			(HttpMethod::Get, ["user", "assignable", "search"]) => {
				if params.get("query").or(params.get("accountId")).is_none() {
					return refused(400, "`query` or `accountId` is missing");
				}
				match params.get("project").map(project) {
					None => refused(400, "`project` is missing"),
					Some(None) => no_project("0"),
					Some(Some(_)) => users()
						.into_iter()
						.skip(number("startAt").unwrap_or_default())
						.take(number("maxResults").unwrap_or(50))
						.filter(|(is_assignable, _)| *is_assignable)
						.map(|(_, user)| user)
						.collect::<Json>()
						.xmap(|users| (200, users)),
				}
			}
			(HttpMethod::Post, ["search", "jql"]) => self.search(body),
			(HttpMethod::Post, ["issue"]) => self.create(body),
			(HttpMethod::Get, ["issue", "createmeta", of, "issuetypes"]) => {
				let types =
					kinds(of).iter().map(|id| kind(id)).collect::<Vec<_>>();
				(
					200,
					json!({ "startAt": 0, "maxResults": 200, "total": types.len(), "issueTypes": types }),
				)
			}
			(HttpMethod::Get, ["issue", "createmeta", of, "issuetypes", _]) => {
				Self::create_fields(of)
			}
			(method, ["issue", id, rest @ ..]) => {
				let Some(index) = self.index(id) else {
					return no_issue();
				};
				self.answer_issue(method, index, rest, params, body)
			}
			_ => refused(404, "null for uri"),
		}
	}

	fn answer_issue(
		&mut self,
		method: HttpMethod,
		index: usize,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> MockAnswer {
		match (method, path) {
			(HttpMethod::Get, []) => {
				let fields = params
					.get("fields")
					.unwrap_or_default()
					.split(',')
					.collect::<Vec<_>>();
				(200, Self::select(&self.issues[index], &fields))
			}
			(HttpMethod::Put, []) => self
				.write(index, &body["fields"])
				.unwrap_or((204, Json::Null)),
			(HttpMethod::Put, ["assignee"]) => {
				let user = match &body["accountId"] {
					Json::Null => Json::Null,
					id => match Self::user(id.as_str().unwrap_or_default()) {
						Some(user) => user,
						None => return refused(400, "The user is not found"),
					},
				};
				self.issues[index]["fields"]["assignee"] = user;
				let now = self.now();
				self.issues[index]["fields"]["updated"] = now;
				(204, Json::Null)
			}
			(HttpMethod::Get, ["transitions"]) => {
				let has_fields =
					params.get("expand") == Some("transitions.fields");
				let from = text(&self.issues[index]["fields"]["status"], "id");
				let transitions = ways(from)
					.iter()
					.map(|(id, to)| {
						let mut way = json!({
							"id": id,
							"name": format!("Way {id}"),
							"to": status(to),
							"isAvailable": true,
						});
						if has_fields {
							way["fields"] = screen(id);
						}
						way
					})
					.collect::<Vec<_>>();
				(200, json!({ "transitions": transitions }))
			}
			(HttpMethod::Post, ["transitions"]) => self.transition(index, body),
			_ => refused(404, "null for uri"),
		}
	}
}

impl MockJira {
	fn site(&self) -> MutexGuard<'_, MockSite> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		let response = Response::from_status(StatusCode::new(status))
			.with_header("content-type", "application/json;charset=UTF-8");
		match body {
			Json::Null => response,
			body => response.with_body(body.to_string()),
		}
	}
}

impl VendorMock for MockJira {
	fn install(&self, app: &mut App) { app.add_plugins(JiraPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.starts_with("Basic "));
			if !is_known {
				return Self::response(refused(
					401,
					"Client must be authenticated to access this resource.",
				))
				.xok();
			}
			let address = parts.url().to_string();
			let path = [SITE, GATEWAY]
				.into_iter()
				.find_map(|base| address.strip_prefix(base))
				.and_then(|path| path.strip_prefix("/rest/api/3/"))
				.map(|path| path.split('?').next().unwrap_or_default());
			let Some(path) = path else {
				return Self::response(refused(404, "null for uri")).xok();
			};
			let bytes = body.into_bytes().await?;
			let body = match bytes.is_empty() {
				true => Json::Null,
				false => serde_json::from_slice(&bytes)?,
			};
			let mut site = this.site();
			site.asked.push(format!("{} {path}", parts.method()));
			site.answer(
				*parts.method(),
				&path.split('/').collect::<Vec<_>>(),
				parts.url().params(),
				&body,
			)
			.xmap(Self::response)
			.xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			// answered as if nobody had asked, but for the header
			MockRefusal::LapsedToken => {
				return Self::response((
					200,
					json!({ "issues": [], "values": [], "isLast": true }),
				))
				.with_header("x-seraph-loginreason", "AUTHENTICATED_FAILED")
				.xsome();
			}
			// by the gateway, before Jira is asked
			MockRefusal::RefusedScope => (
				401,
				json!({ "code": 401, "message": "Unauthorized; scope does not match" }),
			),
			MockRefusal::Forbidden => {
				refused(403, "You do not have the permission to do this.")
			}
			// by
			// [rate limiting](https://developer.atlassian.com/cloud/jira/platform/rate-limiting/#burst-api-rate-limit-response)
			MockRefusal::Throttled { wait } => {
				return Self::response((429, json!({})))
					.with_header("retry-after", &wait.as_secs().to_string())
					.with_header("ratelimit-reason", "jira-burst-based")
					.xsome();
			}
			// a search for what is not there is no search, which is told apart
			// by a second request, see `says_which_project_is_gone`
			MockRefusal::NotFound
				if request.request_parts().path_string().ends_with("jql") =>
			{
				return None;
			}
			MockRefusal::NotFound => no_issue(),
			MockRefusal::Unavailable => {
				refused(503, "Service temporarily unavailable")
			}
			// a token spends no quota, and what a search's token is answered
			// past its week is told nowhere
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xmap(Self::response)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut site = self.site();
		match event {
			MockEvent::Arrives { .. } => {
				let id = format!("{}", 30_000 + site.issues.len());
				site.add(BOARD, TASK, &id, "Newcomer");
			}
			MockEvent::Changes { .. } => {
				site.write(1, &json!({ "summary": "Changed" }));
			}
			MockEvent::Vanishes { .. } => {
				site.issues.remove(2);
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(account: &str, product: &str) -> String {
		format!(
			r#"<JiraAccount bx:ref="jira" name="workshop" site="your-domain.atlassian.net" email="me@example.com" secret="jira" {account}/>
			<Jira account=$entity:jira {product}/>"#
		)
	}

	fn board_id(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	fn status_id(id: &str) -> TaskStatusId { TaskStatusId::parse(id).unwrap() }

	fn task_of(board: &str, id: &str) -> TaskRef {
		TaskRef::new(board_id(board), TaskId::parse(id).unwrap()).unwrap()
	}

	fn task(id: &str) -> TaskRef { task_of(BOARD, id) }

	fn new_task(board: &str) -> NewTask {
		NewTask {
			board: board_id(board),
			title: "Weed".into(),
			description: None,
			status: None,
			due: None,
			assignees: default(),
		}
	}

	fn names(statuses: &[TaskStatus]) -> Vec<&str> {
		statuses.iter().map(|status| status.name.as_str()).collect()
	}

	/// Run `func` over the tasks of `mock`, its tag saying `product` as well.
	async fn with_tasks(
		mock: &MockJira,
		product: &str,
		func: impl 'static + Send + AsyncFnOnce(TaskTracker) -> Result,
	) {
		MockTransport::new(mock.clone())
			.run(
				&scene("", &format!(r#"verbs=["tasks"] {product}"#)),
				async move |scene| {
					func(scene.handle::<TaskTracker>().await?).await
				},
			)
			.await
			.unwrap();
	}

	async fn conforms(account: &'static str) {
		let mock = MockJira::default();
		let ids = TaskMockIds {
			board: board_id(BOARD),
			tasks: mock.site().issues[..MANY]
				.iter()
				.map(|issue| task(text(issue, "id")))
				.collect(),
			status: status_id(DOING),
			assignee: AssigneeId::parse(OTHER).unwrap(),
		};
		MockTransport::new(mock)
			.run(&scene(account, r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				TaskTracker::run(tasks, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks() { conforms("").await; }

	/// With a token that has scopes, which only the gateway takes.
	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks_through_the_gateway() {
		conforms(r#"cloud_id="1324a887""#).await;
	}

	/// What a project has, each status once whichever types share it.
	#[beet::test]
	async fn reads_a_project() {
		with_tasks(&MockJira::default(), "", async |tasks| {
			let statuses = tasks.statuses(board_id(BOARD)).await?;
			statuses
				.iter()
				.map(|status| (status.name.as_str(), status.done))
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					("In Progress", Some(false)),
					("To Do", Some(false)),
					("Blocked", Some(false)),
					("Done", Some(true)),
					("Won't do", Some(true)),
				]);
			tasks
				.assignees(board_id(BOARD))
				.await?
				.into_iter()
				.map(|assignee| (assignee.name.to_string(), assignee.kind))
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					("Wren Example".into(), AssigneeKind::Person),
					("Robin Example".into(), AssigneeKind::Person),
					("Helper".into(), AssigneeKind::Agent),
				]);
			let first = tasks.task(task("10001")).await?.unwrap();
			first
				.url
				.to_string()
				.xpect_eq("https://your-domain.atlassian.net/browse/GAR-10001");
			first
				.modified
				.format_iso8601_secs()
				.xpect_eq("2026-01-01T00:00:00Z");
			// by the key people know it by, and the same task
			tasks
				.task(task("gar-10001"))
				.await?
				.unwrap()
				.xpect_eq(first);
			OK
		})
		.await;
	}

	/// A task goes only where its workflow has a way to, by the way that asks
	/// for nothing, and stays where it already is.
	#[beet::test]
	async fn follows_a_workflow() {
		let mock = MockJira::default();
		let site = mock.clone();
		with_tasks(&mock, "", async move |tasks| {
			let move_to = |id: &str| {
				tasks.apply(task("10001"), TaskOp::SetStatus(status_id(id)))
			};
			move_to(BLOCKED)
				.await
				.unwrap_err()
				.downcast_ref::<TaskError>()
				.unwrap()
				.xpect_eq(TaskError::FieldsRequired {
					fields: vec!["Reason".into()],
				});
			move_to(DOING)
				.await?
				.status
				.unwrap()
				.id
				.xpect_eq(status_id(DOING));
			move_to(DONE).await?.done.xpect_true();
			let Some(TaskError::StatusUnreachable { reachable, .. }) =
				move_to(DOING).await.unwrap_err().downcast_ref().cloned()
			else {
				bevybail!("it went where there is no way to");
			};
			names(&reachable).xpect_eq(vec!["To Do"]);
			site.site().asked.clear();
			move_to(DONE).await?.done.xpect_true();
			site.site()
				.asked
				.clone()
				.xpect_eq(vec!["Get issue/10001".to_string()]);
			OK
		})
		.await;
	}

	/// Done is a status, taken where one of its type means it and asked for
	/// where several do.
	#[beet::test]
	async fn marks_done_by_its_status() {
		let mock = MockJira::default();
		mock.site().issues[1]["fields"]["issuetype"] = kind(BUG);
		with_tasks(&mock, "", async |tasks| {
			let set_done =
				|id: &str, done| tasks.apply(task(id), TaskOp::SetDone(done));
			let done = set_done("10001", true).await?;
			done.status.unwrap().id.xpect_eq(status_id(DONE));
			let choices = |err: BevyError| match err.downcast_ref() {
				Some(TaskError::AmbiguousStatus { choices }) => choices.clone(),
				_ => Vec::new(),
			};
			let of_bug = choices(set_done("10002", true).await.unwrap_err());
			names(&of_bug).xpect_eq(vec!["Won't do", "Done"]);
			let of_task = choices(set_done("10001", false).await.unwrap_err());
			names(&of_task).xpect_eq(vec!["In Progress", "To Do", "Blocked"]);
			// one that says so already stays
			let open = set_done("10003", false).await?;
			open.status.unwrap().id.xpect_eq(status_id(TODO));
			OK
		})
		.await;
	}

	/// A task is made as a `Task`, as the type the tag names, or as the first
	/// that needs no other.
	#[beet::test]
	async fn makes_an_issue_of_a_type() {
		for (product, board, expected) in [
			("", BOARD, "Task"),
			(r#"issue_type="bug""#, BOARD, "Bug"),
			(r#"issue_type="10104""#, BOARD, "Epic"),
		] {
			let mock = MockJira::default();
			with_tasks(&mock, product, async move |tasks| {
				tasks
					.create(new_task(board), CallToken::mint())
					.await
					.xpect_ok();
				OK
			})
			.await;
			let site = mock.site();
			let made = site.issues.last().unwrap();
			text(&made["fields"]["issuetype"], "name").xpect_eq(expected);
		}
		let fails = async |product: &str, board: &'static str| {
			let said = Arc::new(Mutex::new(String::new()));
			let held = said.clone();
			with_tasks(&MockJira::default(), product, async move |tasks| {
				let made = tasks.create(new_task(board), CallToken::mint());
				*held.lock().unwrap() = made.await.unwrap_err().to_string();
				OK
			})
			.await;
			let said = said.lock().unwrap().clone();
			said
		};
		// a story, refused for want of a team and not of a reporter
		fails("", STRICT)
			.await
			.xpect_contains("the board also requires: Team");
		fails(r#"issue_type="Subtask""#, BOARD)
			.await
			.xpect_contains("only: Epic, Bug, Task");
		fails("", CLOSED)
			.await
			.xpect_contains("can make no issue in the project");
	}

	/// One that was made and could not be moved says that it was made.
	#[beet::test]
	async fn says_what_it_made() {
		let mock = MockJira::default();
		let site = mock.clone();
		with_tasks(&mock, "", async move |tasks| {
			let before = site.site().issues.len();
			let ask = || {
				tasks.create(
					NewTask {
						status: Some(status_id(BLOCKED)),
						..new_task(BOARD)
					},
					CallToken::new("one"),
				)
			};
			let made = format!("`{BOARD}:{}` was made", 30_000 + before);
			ask().await.unwrap_err().to_string().xpect_contains(&made);
			// and asked again is not made twice
			ask().await.unwrap_err().to_string().xpect_contains(&made);
			site.site().issues.len().xpect_eq(before + 1);
			OK
		})
		.await;
	}

	/// A move whose reply was lost is looked for before it is called unknown.
	#[beet::test]
	async fn finds_a_move_it_heard_nothing_of() {
		let mock = MockJira::default();
		let site = mock.clone();
		site.site().fails_after_a_move = true;
		with_tasks(&mock, "", async move |tasks| {
			let op = TaskOp::SetStatus(status_id(DOING));
			let moved = tasks.apply(task("10001"), op).await?;
			moved.status.unwrap().id.xpect_eq(status_id(DOING));
			site.site()
				.asked
				.iter()
				.filter(|asked| asked.starts_with("Post"))
				.count()
				.xpect_eq(1);
			OK
		})
		.await;
	}

	/// What is not in the project is no task of it, and is left as it was.
	#[beet::test]
	async fn refuses_what_is_not_its_projects() {
		let mock = MockJira::default();
		let site = mock.clone();
		with_tasks(&mock, "", async move |tasks| {
			let before = site.site().issues.clone();
			tasks.task(task(AWAY)).await?.xpect_none();
			let title = TaskOp::SetTitle("Here".into());
			tasks.apply(task(AWAY), title).await.xpect_err();
			tasks.description(task(AWAY)).await.xpect_err();
			// which would be whoever the project assigns
			let default_user = vec![AssigneeId::parse("-1")?];
			tasks
				.apply(task("10001"), TaskOp::SetAssignees(default_user))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no id of a user");
			tasks
				.task(task("10001 OR"))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no id of an issue");
			site.site().issues.clone().xpect_eq(before);
			OK
		})
		.await;
	}

	/// One who may see no project is answered that there is nothing there.
	#[beet::test]
	async fn lists_no_projects() {
		MockTransport::new(MockJira::default())
			.run(&scene("", r#"verbs=["tasks"]"#), async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::NotFound));
				tasks.boards(None).await?.xpect_eq(Paged::whole(Vec::new()));
				OK
			})
			.await
			.unwrap();
	}

	/// A search of a project that is not there is refused as a bad search.
	#[beet::test]
	async fn says_which_project_is_gone() {
		with_tasks(&MockJira::default(), "", async |tasks| {
			let query = |board: &str| TaskQuery {
				board: board_id(board),
				open_only: false,
			};
			let err = tasks.tasks(query("10009"), None).await.unwrap_err();
			err.downcast_ref::<ApiError>()
				.unwrap()
				.failure
				.kind
				.xpect_eq(ApiFailureKind::NotFound);
			tasks
				.tasks(query("GAR"), None)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no id of a project");
			OK
		})
		.await;
	}

	fn watched() -> String {
		scene("", &format!(r#"projects=["{BOARD}"] watch=["tasks"]"#))
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		MockTransport::new(MockJira::default())
			.run(&watched(), async move |scene| {
				let feed = scene.feed("tasks").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}
}
