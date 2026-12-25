//! [`MockGithub`], what a user's token reaches at GitHub, and the suites run
//! over it.
//!
//! Written from GitHub's
//! [OpenAPI description](https://docs.github.com/en/rest/about-the-rest-api/about-the-openapi-description-for-the-rest-api),
//! named below as the schema, and the pages cited where each is followed.
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// The user's own, whose fields are the user's.
const GARDEN: &str = "octocat/Hello-World";
const BOARD: &str = "octocat.Hello-World";
/// An organization's, a `.` in its name.
const SITE: &str = "octo-org/site.github.io";
const SITE_BOARD: &str = "octo-org.site.github.io";
/// Somebody else's, which the user works on.
const FRIENDS: &str = "monalisa/smile";
const FRIENDS_BOARD: &str = "monalisa.smile";
/// What [`GARDEN`] was called before.
const RENAMED: &str = "octocat/Hello-Word";
/// How many issues make three pages of a hundred.
const MANY: u64 = 205;
/// An issue moved to another repository.
const TRANSFERRED: u64 = 9001;
/// A pull request, by the last of [`GARDEN`].
const PULL: u64 = MANY;

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockGithub(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// Each with the repository it is of beside it.
	issues: Vec<(SmolStr, Json)>,
	comments: Vec<Json>,
	releases: Vec<Json>,
	hooks: Vec<(SmolStr, Json)>,
	/// Whether the user may push, without which GitHub drops much in silence.
	can_push: bool,
	/// Whether an issue's field values say which field each is of.
	names_fields: bool,
	/// Whether an issue says its field values where it is read, which its schema
	/// does not mark as always there.
	tells_fields: bool,
	/// An issue changed as the next page after the first is asked for.
	restless: Option<usize>,
	/// What each release was asked for with.
	asked_releases: Vec<Json>,
	/// How many ids have been made.
	made: u64,
}

type MockAnswer = (StatusCode, Json);

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

fn ok(value: Json) -> MockAnswer { (StatusCode::OK, value) }

fn made(value: Json) -> MockAnswer { (StatusCode::CREATED, value) }

/// By the schema's `basic-error`.
fn refused(status: StatusCode, message: &str) -> MockAnswer {
	(
		status,
		json!({
			"message": message,
			"documentation_url": "https://docs.github.com/rest",
			"status": status.as_u16().to_string(),
		}),
	)
}

fn not_found() -> MockAnswer { refused(StatusCode::NOT_FOUND, "Not Found") }

/// By [validation failed](https://docs.github.com/en/rest/using-the-rest-api/troubleshooting-the-rest-api#validation-failed).
fn invalid(field: &str, code: &str) -> MockAnswer {
	let (status, mut body) =
		refused(StatusCode::UNPROCESSABLE_CONTENT, "Validation Failed");
	body["errors"] =
		json!([{ "resource": "Issue", "field": field, "code": code }]);
	(status, body)
}

fn user(login: &str, id: u64, kind: &str) -> Json {
	json!({ "login": login, "id": id, "type": kind, "site_admin": false })
}

/// Those that can be assigned, in every repository.
fn users() -> Vec<Json> {
	vec![
		user("octocat", 1, "User"),
		user("hubot", 2, "User"),
		user("sweeper[bot]", 3, "Bot"),
	]
}

fn labels() -> Vec<Json> {
	["bug", "good first issue"]
		.into_iter()
		.map(|name| {
			json!({
				"id": 208_045_946, "name": name, "description": null,
				"color": "f29513", "default": false,
			})
		})
		.collect()
}

fn fields() -> Json {
	json!([
		{ "id": 1, "node_id": "IF_1", "name": "Priority", "data_type": "text" },
		{ "id": 2, "node_id": "IF_2", "name": "Start date", "data_type": "date" },
		{ "id": 3, "node_id": "IF_3", "name": "Target date", "data_type": "date" },
	])
}

fn repositories() -> Vec<Json> {
	let repository = |full_name: &str, owner: Json| {
		json!({
			"id": 1_296_269,
			"name": full_name.split('/').next_back(),
			"full_name": full_name,
			"owner": owner,
			"private": false,
			"description": null,
			"html_url": format!("https://github.com/{full_name}"),
			"default_branch": "master",
			"open_issues_count": 164,
			"stargazers_count": 80,
			"has_issues": true,
			"archived": false,
			"temp_clone_token": "ABLTNPYQ5KXTXPL3KXVLWLTBJG22Q",
		})
	};
	let owned = |full_name| repository(full_name, users().remove(0));
	let mut archived = owned("octocat/archived");
	archived["archived"] = json!(true);
	let mut plain = owned("octocat/no-issues");
	plain["has_issues"] = json!(false);
	vec![
		repository(FRIENDS, user("monalisa", 4, "User")),
		repository(SITE, user("octo-org", 5, "Organization")),
		archived,
		owned(GARDEN),
		plain,
	]
}

/// With no field but those the schema says are always there, and those read.
fn issue(repository: &str, number: u64, title: &str) -> Json {
	json!({
		"id": 1_000_000 + number,
		"number": number,
		"title": title,
		"html_url": format!("https://github.com/{repository}/issues/{number}"),
		"state": "open",
		"locked": false,
		"user": user("octocat", 1, "User"),
		"assignee": null,
		"assignees": [],
		"labels": [],
		"milestone": null,
		"comments": 0,
		"created_at": "2011-04-22T13:33:48Z",
		"updated_at": "2011-04-22T13:33:48Z",
		"closed_at": null,
	})
}

fn as_pull(issue: &mut Json) {
	issue["pull_request"] = json!({
		"url": "", "html_url": "", "diff_url": "", "patch_url": "",
	});
}

/// A field's value, by the schema, which does not mark its name as always
/// there.
fn field_value(id: u64, value: &str) -> Json {
	let field = &fields()[id as usize - 1];
	json!({
		"issue_field_id": id,
		"issue_field_name": field["name"],
		"node_id": "IFT_GDKND",
		"data_type": field["data_type"],
		"value": value,
	})
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut issues = (1..=MANY)
			.map(|number| {
				let title = format!("Issue {number}");
				let mut issue = issue(GARDEN, number, &title);
				if number % 5 == 0 && number != PULL {
					issue["state"] = json!("closed");
					// closed before there were reasons
					issue["state_reason"] = match number % 10 {
						0 => json!("completed"),
						_ => Json::Null,
					};
				}
				issue
			})
			.map(|issue| (GARDEN.into(), issue))
			.collect::<Vec<(SmolStr, _)>>();
		let first = &mut issues[0].1;
		first["issue_field_values"] = json!([
			field_value(1, "High"),
			field_value(2, "2026-07-01"),
			field_value(3, "2026-07-09"),
		]);
		as_pull(&mut issues[PULL as usize - 1].1);
		for repository in [SITE, FRIENDS] {
			issues.push((repository.into(), issue(repository, 1, "Elsewhere")));
		}
		Self {
			issues,
			comments: default(),
			releases: default(),
			hooks: default(),
			can_push: true,
			names_fields: true,
			tells_fields: true,
			restless: None,
			asked_releases: default(),
			made: 0,
		}
	}
}

impl MockAccount {
	fn id(&mut self) -> u64 {
		self.made += 1;
		70_000 + self.made
	}

	fn index(&self, repository: &str, number: &str) -> Option<usize> {
		self.issues.iter().position(|(of, issue)| {
			of == repository && issue["number"].to_string() == number
		})
	}

	/// The page a request asks for with the `link` header that tells of the
	/// next, by
	/// [pagination](https://docs.github.com/en/rest/using-the-rest-api/using-pagination-in-the-rest-api):
	/// no more than a hundred, whatever is asked, and each address by the
	/// repository's number.
	fn page(
		items: Vec<Json>,
		params: &RequestParams,
	) -> (MockAnswer, Option<String>) {
		let number = |key: &str, otherwise: usize| {
			params
				.get(key)
				.and_then(|value| value.parse::<usize>().ok())
				.unwrap_or(otherwise)
		};
		let size = number("per_page", 30).clamp(1, 100);
		let page = number("page", 1).max(1);
		let pages = items.len().div_ceil(size).max(1);
		let mut asked = params.clone();
		asked.remove("page");
		let asked = asked.to_query();
		let link = |page: usize, rel: &str| {
			format!(
				r#"<https://api.github.com/repositories/1296269/issues?{asked}&page={page}>; rel="{rel}""#
			)
		};
		let mut links = Vec::new();
		if page > 1 {
			links.push(link(page - 1, "prev"));
		}
		if page < pages {
			links.push(link(page + 1, "next"));
			links.push(link(pages, "last"));
		}
		let items = items
			.into_iter()
			.skip((page - 1) * size)
			.take(size)
			.collect::<Vec<_>>();
		let links = (!links.is_empty()).then(|| links.join(", "));
		(ok(items.into()), links)
	}

	/// By [list repository issues](https://docs.github.com/en/rest/issues/issues#list-repository-issues),
	/// whose defaults are those open, the newest first.
	fn list_issues(
		&self,
		repository: &str,
		params: &RequestParams,
	) -> Vec<Json> {
		let state = params.get("state").unwrap_or("open");
		let key = match params.get("sort").unwrap_or("created") {
			"updated" => "updated_at",
			_ => "created_at",
		};
		let mut issues = self
			.issues
			.iter()
			.filter(|(of, issue)| {
				of == repository
					&& (state == "all" || text(issue, "state") == state)
					&& params
						.get("since")
						.is_none_or(|since| text(issue, "updated_at") >= since)
			})
			.map(|(_, issue)| self.shown(issue))
			.collect::<Vec<_>>();
		issues.sort_by(|one, other| {
			text(one, key).cmp(text(other, key)).then_with(|| {
				one["number"].as_u64().cmp(&other["number"].as_u64())
			})
		});
		if params.get("direction").unwrap_or("desc") == "desc" {
			issues.reverse();
		}
		issues
	}

	/// As it is answered.
	fn shown(&self, issue: &Json) -> Json {
		let mut issue = issue.clone();
		if let Some(values) = issue["issue_field_values"].as_array_mut()
			&& !self.names_fields
		{
			for value in values {
				value.as_object_mut().unwrap().remove("issue_field_name");
			}
		}
		// one with none need not say so
		if issue["issue_field_values"].is_null() || !self.tells_fields {
			issue.as_object_mut().unwrap().remove("issue_field_values");
		}
		issue
	}

	fn touch(&mut self, index: usize) {
		self.issues[index].1["updated_at"] =
			json!(Timestamp::now().format_iso8601_secs());
	}

	/// The value of each field in a body, answering what is wrong with one.
	fn write_values(
		&mut self,
		index: usize,
		values: &Json,
	) -> Option<MockAnswer> {
		if self.issues[index].1.get("pull_request").is_some() {
			return not_found().xsome();
		}
		for value in values.as_array().into_iter().flatten() {
			let id = value["field_id"].as_u64().unwrap_or_default();
			let is_date = matches!(id, 2 | 3);
			let day = value["value"].as_str().unwrap_or_default();
			if !(1..=3).contains(&id)
				|| is_date
					&& (day.len() != 10 || PrecisionDate::parse(day).is_err())
			{
				return invalid("issue_field_values", "invalid").xsome();
			}
			let mut held = self.issues[index].1["issue_field_values"]
				.as_array()
				.cloned()
				.unwrap_or_default();
			held.retain(|held| held["issue_field_id"] != id);
			held.push(field_value(id, day));
			self.issues[index].1["issue_field_values"] = json!(held);
		}
		None
	}

	/// Whom a body assigns, those who cannot be being left out, and everybody
	/// where the user may not push, in silence either way.
	fn assigned(&self, wanted: &Json) -> Vec<Json> {
		wanted
			.as_array()
			.into_iter()
			.flatten()
			.filter(|_| self.can_push)
			.filter_map(|wanted| {
				users().into_iter().find(|user| {
					text(user, "login").eq_ignore_ascii_case(
						wanted.as_str().unwrap_or_default(),
					)
				})
			})
			.collect()
	}

	/// By [create an issue](https://docs.github.com/en/rest/issues/issues#create-an-issue).
	fn create_issue(&mut self, repository: &str, body: &Json) -> MockAnswer {
		let known =
			["title", "body", "assignees", "labels", "issue_field_values"];
		for key in body.as_object().into_iter().flat_map(|body| body.keys()) {
			if !known.contains(&key.as_str()) {
				return invalid(key, "unprocessable");
			}
		}
		if text(body, "title").is_empty() {
			return invalid("title", "missing_field");
		}
		let number = 1 + self
			.issues
			.iter()
			.filter(|(of, _)| of == repository)
			.filter_map(|(_, issue)| issue["number"].as_u64())
			.max()
			.unwrap_or_default();
		let mut issue = issue(repository, number, text(body, "title"));
		issue["body"] = body["body"].clone();
		issue["assignees"] = self.assigned(&body["assignees"]).into();
		issue["created_at"] = json!(Timestamp::now().format_iso8601_secs());
		self.issues.push((repository.into(), issue));
		let index = self.issues.len() - 1;
		self.touch(index);
		if self.can_push
			&& let Some(answer) =
				self.write_values(index, &body["issue_field_values"])
		{
			self.issues.pop();
			return answer;
		}
		made(self.shown(&self.issues[index].1))
	}

	/// By [update an issue](https://docs.github.com/en/rest/issues/issues#update-an-issue).
	fn update_issue(&mut self, index: usize, body: &Json) -> MockAnswer {
		let assigned = body
			.get("assignees")
			.map(|wanted| self.assigned(wanted))
			.filter(|_| self.can_push);
		let issue = &mut self.issues[index].1;
		if let Some(title) = body.get("title") {
			issue["title"] = title.clone();
		}
		if let Some(state) = body.get("state")
			&& *state != issue["state"]
			// no page says so of this one, which the worst case has as silent
			&& self.can_push
		{
			let reason = body["state_reason"].as_str();
			let is_known = match state.as_str() {
				Some("closed") => {
					// one repeated has to say of which
					matches!(reason, None | Some("completed" | "not_planned"))
				}
				Some("open") => matches!(reason, None | Some("reopened")),
				_ => false,
			};
			if !is_known {
				return invalid("state_reason", "invalid");
			}
			issue["state"] = state.clone();
			issue["state_reason"] = match (state.as_str(), reason) {
				(Some("closed"), None) => json!("completed"),
				_ => body["state_reason"].clone(),
			};
		}
		if let Some(assigned) = assigned {
			issue["assignees"] = assigned.into();
		}
		self.touch(index);
		ok(self.shown(&self.issues[index].1))
	}

	/// By [pull requests](https://docs.github.com/en/rest/pulls/pulls).
	fn answer_pull(
		&mut self,
		method: HttpMethod,
		index: usize,
		body: &Json,
	) -> MockAnswer {
		if self.issues[index].1.get("pull_request").is_none() {
			return not_found();
		}
		if method == HttpMethod::Patch {
			let issue = &mut self.issues[index].1;
			for key in body.as_object().into_iter().flat_map(|body| body.keys())
			{
				match key.as_str() {
					"title" => issue["title"] = body["title"].clone(),
					"state"
						if !issue["pull_request"]["merged_at"].is_null() =>
					{
						return invalid("state", "invalid");
					}
					"state" => issue["state"] = body["state"].clone(),
					key => return invalid(key, "unprocessable"),
				}
			}
			self.touch(index);
		}
		let issue = &self.issues[index].1;
		let merged = issue["pull_request"]["merged_at"].clone();
		ok(json!({
			"id": 1,
			"number": issue["number"],
			"title": issue["title"],
			"html_url": issue["html_url"],
			"state": issue["state"],
			"user": issue["user"],
			"merged": !merged.is_null(),
			"merged_at": merged,
			"mergeable": null,
			"head": { "label": "octocat:new-topic", "ref": "new-topic" },
			"base": { "label": "octocat:master", "ref": "master" },
			"commits": 3,
			"additions": 100,
			"deletions": 3,
			"changed_files": 5,
		}))
	}

	/// By [create an issue comment](https://docs.github.com/en/rest/issues/comments#create-an-issue-comment).
	fn create_comment(
		&mut self,
		repository: &str,
		number: &str,
		body: &Json,
	) -> MockAnswer {
		if text(body, "body").is_empty() {
			return invalid("body", "missing_field");
		}
		let id = self.id();
		let comment = json!({
			"id": id,
			"body": body["body"],
			"user": user("octocat", 1, "User"),
			"created_at": "2011-04-14T16:00:49Z",
			"updated_at": "2011-04-14T16:00:49Z",
			"html_url": format!("https://github.com/{repository}/issues/{number}#issuecomment-{id}"),
			"issue_url": format!("https://api.github.com/repos/{repository}/issues/{number}"),
		});
		self.comments.push(comment.clone());
		made(comment)
	}

	/// By [create a release](https://docs.github.com/en/rest/releases/releases#create-a-release).
	fn create_release(&mut self, repository: &str, body: &Json) -> MockAnswer {
		if !self.can_push {
			return not_found();
		}
		self.asked_releases.push(body.clone());
		let tag = text(body, "tag_name");
		if tag.is_empty() {
			return invalid("tag_name", "missing_field");
		}
		let is_taken = self
			.releases
			.iter()
			.any(|held| held["tag_name"] == tag && held["draft"] == false);
		if is_taken {
			return invalid("tag_name", "already_exists");
		}
		let is_draft = body["draft"] == true;
		if (is_draft || body["prerelease"] == true)
			&& body.get("make_latest").is_some()
		{
			return invalid("make_latest", "invalid");
		}
		let release = json!({
			"id": self.id(),
			"tag_name": tag,
			"target_commitish":
				body["target_commitish"].as_str().unwrap_or("master"),
			"name": body["name"],
			"body": body["body"],
			"draft": is_draft,
			"prerelease": body["prerelease"],
			"created_at": "2013-02-27T19:35:32Z",
			"published_at": match is_draft {
				true => Json::Null,
				false => json!("2013-02-27T19:35:32Z"),
			},
			"author": user("octocat", 1, "User"),
			"html_url": format!("https://github.com/{repository}/releases/{tag}"),
			"assets": [],
		});
		self.releases.insert(0, release.clone());
		made(release)
	}

	/// By [create a repository webhook](https://docs.github.com/en/rest/repos/webhooks#create-a-repository-webhook),
	/// whose secret is never told again.
	fn add_hook(&mut self, repository: &str, body: &Json) -> MockAnswer {
		let is_known = body["events"].as_array().is_some_and(|events| {
			!events.is_empty()
				&& events.iter().all(|event| {
					matches!(
						event.as_str(),
						Some(
							"issues"
								| "issue_comment" | "pull_request"
								| "push" | "release"
						)
					)
				})
		});
		if body["name"] != "web" || !is_known {
			return invalid("events", "invalid");
		}
		let held = self.hooks.iter().any(|(of, held)| {
			of == repository && held["config"]["url"] == body["config"]["url"]
		});
		if held {
			return invalid("url", "already_exists");
		}
		let mut hook = body.clone();
		hook["id"] = json!(self.id());
		self.hooks.push((repository.into(), hook.clone()));
		hook["config"]["secret"] = json!("********");
		made(hook)
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> (MockAnswer, Option<String>) {
		// 1. what is of no repository
		let (owner, name, rest) = match path {
			["user"] => return (ok(users().remove(0)), None),
			["user", "repos"] => return Self::page(repositories(), params),
			// "for the authenticated user", and an organization's own
			["user", "issue-fields"] | ["orgs", "octo-org", "issue-fields"] => {
				return (ok(fields()), None);
			}
			["repos", owner, name, rest @ ..] => (owner, name, rest),
			_ => return (not_found(), None),
		};
		// 2. a repository, by any case of its name
		let asked = format!("{owner}/{name}");
		if asked == RENAMED {
			let status = StatusCode::MOVED_PERMANENTLY;
			return (refused(status, "Moved Permanently"), None);
		}
		let Some(repository) = repositories()
			.into_iter()
			.find(|held| text(held, "full_name").eq_ignore_ascii_case(&asked))
		else {
			return (not_found(), None);
		};
		let full_name = text(&repository, "full_name").to_string();
		// 3. what is in it
		let answer = match (method, rest) {
			(HttpMethod::Get, []) => ok(repository),
			(HttpMethod::Get, ["assignees"]) => {
				return Self::page(users(), params);
			}
			(HttpMethod::Get, ["labels"]) => {
				return Self::page(labels(), params);
			}
			(HttpMethod::Get, ["issues"]) => {
				if params.get("page").is_some()
					&& let Some(index) = self.restless.take()
				{
					self.touch(index);
				}
				let issues = self.list_issues(&full_name, params);
				return Self::page(issues, params);
			}
			(HttpMethod::Post, ["issues"]) => {
				self.create_issue(&full_name, body)
			}
			(HttpMethod::Get, ["issues", "comments", id]) => self
				.comments
				.iter()
				.find(|comment| comment["id"].to_string() == **id)
				.map_or_else(not_found, |comment| ok(comment.clone())),
			(HttpMethod::Get, ["releases"]) => {
				return Self::page(self.releases.clone(), params);
			}
			(HttpMethod::Post, ["releases"]) => {
				self.create_release(&full_name, body)
			}
			// "a public release", so perhaps no draft
			(HttpMethod::Get, ["releases", id]) => self
				.releases
				.iter()
				.find(|release| {
					release["id"].to_string() == **id
						&& release["draft"] == false
				})
				.map_or_else(not_found, |release| ok(release.clone())),
			(HttpMethod::Get, ["hooks"]) => {
				let hooks = self
					.hooks
					.iter()
					.filter(|(of, _)| *of == full_name)
					.map(|(_, hook)| {
						let mut hook = hook.clone();
						hook["config"]["secret"] = json!("********");
						hook
					})
					.collect();
				return Self::page(hooks, params);
			}
			(HttpMethod::Post, ["hooks"]) => self.add_hook(&full_name, body),
			(HttpMethod::Delete, ["hooks", id]) => {
				let before = self.hooks.len();
				self.hooks.retain(|(of, hook)| {
					*of != full_name || hook["id"].to_string() != **id
				});
				match self.hooks.len() == before {
					true => not_found(),
					false => (StatusCode::NO_CONTENT, Json::Null),
				}
			}
			(method, [kind @ ("issues" | "pulls"), number, rest @ ..]) => {
				if *number == TRANSFERRED.to_string() {
					let status = StatusCode::MOVED_PERMANENTLY;
					return (refused(status, "Moved Permanently"), None);
				}
				match self.index(&full_name, number) {
					Some(index) => {
						return self.answer_one(
							method, kind, index, rest, params, body,
						);
					}
					None => not_found(),
				}
			}
			_ => not_found(),
		};
		(answer, None)
	}

	/// What is of one issue or pull request.
	fn answer_one(
		&mut self,
		method: HttpMethod,
		kind: &str,
		index: usize,
		rest: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> (MockAnswer, Option<String>) {
		let repository = self.issues[index].0.clone();
		let number = self.issues[index].1["number"].to_string();
		let answer = match (method, rest) {
			(method, []) if kind == "pulls" => {
				self.answer_pull(method, index, body)
			}
			(HttpMethod::Get, []) => ok(self.shown(&self.issues[index].1)),
			(HttpMethod::Patch, []) => self.update_issue(index, body),
			(HttpMethod::Get, ["comments"]) => {
				let of = format!("{repository}/issues/{number}");
				let comments = self
					.comments
					.iter()
					.filter(|comment| text(comment, "issue_url").ends_with(&of))
					.cloned()
					.collect();
				return Self::page(comments, params);
			}
			(HttpMethod::Post, ["comments"]) => {
				self.create_comment(&repository, &number, body)
			}
			// no page says so of this call, which the worst case has as silent as
			// the others
			(HttpMethod::Put, ["labels"]) if !self.can_push => {
				ok(self.issues[index].1["labels"].clone())
			}
			(HttpMethod::Put, ["labels"]) => {
				let wanted = body["labels"].as_array().unwrap();
				let given = labels()
					.into_iter()
					.filter(|label| {
						wanted.iter().any(|wanted| {
							text(label, "name").eq_ignore_ascii_case(
								wanted.as_str().unwrap_or_default(),
							)
						})
					})
					.collect::<Vec<_>>();
				self.issues[index].1["labels"] = json!(given);
				self.touch(index);
				ok(json!(given))
			}
			(
				HttpMethod::Post | HttpMethod::Delete,
				["issue-field-values", ..],
			) if !self.can_push => refused(
				StatusCode::FORBIDDEN,
				"Must have push access to set issue field values.",
			),
			(HttpMethod::Post, ["issue-field-values"]) => {
				match self.write_values(index, &body["issue_field_values"]) {
					Some(answer) => answer,
					None => {
						self.touch(index);
						ok(self.issues[index].1["issue_field_values"].clone())
					}
				}
			}
			(HttpMethod::Delete, ["issue-field-values", id]) => {
				let values =
					self.issues[index].1["issue_field_values"].as_array_mut();
				let is_held = values.is_some_and(|values| {
					let before = values.len();
					values.retain(|value| {
						value["issue_field_id"].to_string() != **id
					});
					values.len() != before
				});
				match is_held {
					true => (StatusCode::NO_CONTENT, Json::Null),
					false => not_found(),
				}
			}
			_ => not_found(),
		};
		(answer, None)
	}
}

impl MockGithub {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		match body {
			Json::Null => Response::from_status(status),
			body => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
		}
	}
}

impl VendorMock for MockGithub {
	fn install(&self, app: &mut App) { app.add_plugins(GithubPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let header = |name: &str| parts.headers.first_raw(name);
			// 1. what every request has to say
			if header("user-agent").is_none() {
				// by "user agent required"
				let status = StatusCode::FORBIDDEN;
				let message = "Request forbidden by administrative rules.";
				return Self::response(refused(status, message)).xok();
			}
			if header("authorization")
				!= Some(format!("Bearer {TOKEN}")).as_deref()
			{
				let status = StatusCode::UNAUTHORIZED;
				return Self::response(refused(status, "Bad credentials"))
					.xok();
			}
			// 2. what is asked
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let params = parts.url().params();
			let ((status, mut answer), link) =
				this.account().answer(*parts.method(), &path, params, &body);
			// 3. a body as text only where asked for, and never otherwise
			if header("accept") == Some(WireIssue::TEXT)
				&& answer.get("number").is_some()
			{
				answer["body_text"] = answer["body"].clone();
				answer.as_object_mut().unwrap().remove("body");
			}
			let response = Self::response((status, answer));
			match link {
				Some(link) => response.with_header("link", &link),
				None => response,
			}
			.xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => {
				refused(StatusCode::UNAUTHORIZED, "Bad credentials")
			}
			MockRefusal::Forbidden => refused(
				StatusCode::FORBIDDEN,
				"Repository was archived so is read-only.",
			),
			// by troubleshooting's "resource not accessible"
			MockRefusal::RefusedScope => {
				return Self::response(refused(
					StatusCode::FORBIDDEN,
					"Resource not accessible by personal access token",
				))
				.with_header("x-accepted-github-permissions", "issues=read")
				.xsome();
			}
			// by the secondary rate limits
			MockRefusal::Throttled { wait } => {
				return Self::response(refused(
					StatusCode::FORBIDDEN,
					"You have exceeded a secondary rate limit. Please wait a few minutes before you try again.",
				))
				.with_header("retry-after", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => {
				refused(StatusCode::SERVICE_UNAVAILABLE, "Service unavailable")
			}
			// the hour's allowance is a throttle, and a listing by time has no
			// cursor to lapse
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				account.create_issue(GARDEN, &json!({ "title": "Newcomer" }));
			}
			MockEvent::Changes { .. } => {
				account.update_issue(1, &json!({ "title": "Changed" }));
			}
			MockEvent::Vanishes { .. } => {
				account.issues.remove(2);
			}
		}
	}
}

/// The token, as [`MockTransport`] is given it.
const TOKEN: &str = "github_pat_exampletoken";
const HOOK_URL: &str = "https://example.com/changes/hook/github";

mod test {
	use super::*;

	fn transport(mock: &MockGithub) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("github", TOKEN)
	}

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<GithubAccount bx:ref="github" name="octocat" secret="github"/>
			<Github account=$entity:github {product}/>"#
		)
	}

	async fn with_scene<Fut>(
		mock: &MockGithub,
		product: &str,
		test: impl 'static + FnOnce(MockScene) -> Fut,
	) where
		Fut: 'static + Future<Output = Result>,
	{
		transport(mock).run(&scene(product), test).await.unwrap();
	}

	fn board(id: &str) -> TaskBoardId { TaskBoardId::parse(id).unwrap() }

	fn task(number: u64) -> TaskRef {
		TaskRef::parse(&format!("{BOARD}:{number}")).unwrap()
	}

	fn status(id: &str) -> TaskStatusId { TaskStatusId::parse(id).unwrap() }

	fn day(day: &str) -> Option<PrecisionDate> {
		PrecisionDate::parse(day).ok()
	}

	fn failure(err: &BevyError) -> ApiFailure {
		err.downcast_ref::<ApiError>().unwrap().failure.clone()
	}

	fn task_error(err: BevyError) -> String {
		err.downcast_ref::<TaskError>().unwrap().to_string()
	}

	const DUE: &str = r#"due="Target date" verbs=["tasks", "github"]"#;
	const PLAIN: &str = r#"verbs=["tasks", "github"]"#;

	async fn keeps_tasks(product: &str) {
		let ids = TaskMockIds {
			board: board(BOARD),
			tasks: (1..=MANY).map(task).collect(),
			status: status("completed"),
			assignee: AssigneeId::parse("hubot").ok(),
		};
		with_scene(&MockGithub::default(), product, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			TaskTracker::run(tasks, scene.mock.clone(), ids).await
		})
		.await;
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks_that_are_due() { keeps_tasks(DUE).await; }

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tasks_that_are_not() { keeps_tasks(PLAIN).await; }

	#[beet::test]
	async fn lists_what_has_issues() {
		with_scene(&MockGithub::default(), PLAIN, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			let boards = tasks.boards(None).await?;
			boards.next.xpect_none();
			boards
				.items
				.iter()
				.map(|board| (board.id.as_str(), board.name.as_str()))
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					(FRIENDS_BOARD, FRIENDS),
					(SITE_BOARD, SITE),
					(BOARD, GARDEN),
				]);
			let people = tasks.assignees(board(BOARD)).await?;
			people[2].kind.clone().xpect_eq(AssigneeKind::Agent);
			OK
		})
		.await;
	}

	/// What a merged pull request or a closed issue can become, and what to be
	/// done means of each.
	#[beet::test]
	async fn moves_where_it_can() {
		let mock = MockGithub::default();
		let account = mock.clone();
		with_scene(&mock, PLAIN, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			let apply = async |number, op| tasks.apply(task(number), op).await;
			let set = |id: &str| TaskOp::SetStatus(status(id));

			// 1. an issue
			let changed = apply(1, set("not_planned")).await?;
			changed.done.xpect_true();
			changed.status.unwrap().id.xpect_eq(status("not_planned"));
			let calls = scene.mock.calls().len();
			apply(1, set("not_planned")).await?;
			// read, and not written
			scene.mock.calls().len().xpect_eq(calls + 1);
			apply(1, set("completed"))
				.await
				.unwrap_err()
				.xmap(task_error)
				.xpect_contains("Open");
			apply(1, TaskOp::SetDone(false)).await?.done.xpect_false();
			apply(1, TaskOp::SetDone(true))
				.await?
				.status
				.unwrap()
				.id
				.xpect_eq(status("completed"));
			apply(2, set("duplicate"))
				.await
				.unwrap_err()
				.xmap(task_error)
				.xpect_contains("Completed, Not planned");

			// 2. a pull request, which is done in either of two ways
			apply(PULL, TaskOp::SetDone(true))
				.await
				.unwrap_err()
				.xmap(task_error)
				.xpect_contains("Merged, Closed");
			let changed = apply(PULL, set("closed")).await?;
			changed.done.xpect_true();
			apply(PULL, TaskOp::SetDone(false))
				.await?
				.done
				.xpect_false();
			let title = "Renamed".to_string();
			apply(PULL, TaskOp::SetTitle(title.clone()))
				.await?
				.title
				.xpect_eq(title);
			let hubot = AssigneeId::parse("HUBOT")?;
			apply(PULL, TaskOp::SetAssignees(vec![hubot]))
				.await?
				.assignees[0]
				.name
				.as_str()
				.xpect_eq("hubot");

			// 3. merged, which is for good
			{
				let mut account = account.account();
				let pull = &mut account.issues[PULL as usize - 1].1;
				pull["state"] = json!("closed");
				pull["pull_request"]["merged_at"] =
					json!("2011-01-26T19:01:12Z");
			}
			let merged = tasks.task(task(PULL)).await?.unwrap();
			merged.status.unwrap().id.xpect_eq(status("merged"));
			for op in [set("open"), TaskOp::SetDone(false)] {
				matches!(
					apply(PULL, op).await.unwrap_err().downcast_ref(),
					Some(TaskError::StatusUnreachable { .. })
				)
				.xpect_true();
			}
			OK
		})
		.await;
	}

	/// The day is of the field named, whose values may not say so.
	#[beet::test]
	async fn is_due_by_the_field_named() {
		let mock = MockGithub::default();
		let account = mock.clone();
		with_scene(&mock, DUE, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			for names_fields in [true, false] {
				account.account().names_fields = names_fields;
				let first = tasks.task(task(1)).await?.unwrap();
				first.due.xpect_eq(day("2026-07-09"));
			}
			// the others it has are left as they are
			tasks.apply(task(1), TaskOp::SetDue(None)).await?;
			tasks
				.apply(task(1), TaskOp::SetDue(day("2026-07-10")))
				.await?
				.due
				.xpect_eq(day("2026-07-10"));
			account.account().issues[0].1["issue_field_values"]
				.as_array()
				.unwrap()
				.iter()
				.map(|value| text(value, "value").to_string())
				.collect::<Vec<_>>()
				.xpect_eq(vec![
					"High".to_string(),
					"2026-07-01".into(),
					"2026-07-10".into(),
				]);
			// an organization's own, by its own call
			let elsewhere = TaskRef::parse(&format!("{SITE_BOARD}:1"))?;
			tasks
				.apply(elsewhere, TaskOp::SetDue(day("2026-07-10")))
				.await?
				.due
				.xpect_some();
			// another user's, which nobody else can list
			let friends = TaskRef::parse(&format!("{FRIENDS_BOARD}:1"))?;
			tasks
				.apply(friends, TaskOp::SetDue(day("2026-07-10")))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("`monalisa` are theirs alone");
			// nor has a pull request any, nor any a month
			for (number, due, says) in [
				(PULL, "2026-07-10", "it is a pull request"),
				(1, "2026-07", "due on a day"),
			] {
				tasks
					.apply(task(number), TaskOp::SetDue(day(due)))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(says);
			}
			// one that does not say what it has is cleared all the same
			account.account().tells_fields = false;
			tasks.apply(task(1), TaskOp::SetDue(None)).await?;
			// and one that has none is
			tasks.apply(task(2), TaskOp::SetDue(None)).await?;
			let mut account = account.account();
			account.issues[0].1["issue_field_values"]
				.as_array()
				.unwrap()
				.len()
				.xpect_eq(2);
			// a date that cannot be told whose it is fails no listing
			(account.tells_fields, account.names_fields) = (true, false);
			account.issues.last_mut().unwrap().1["issue_field_values"] =
				json!([field_value(3, "2026-07-09")]);
			drop(account);
			let query = TaskQuery {
				board: board(FRIENDS_BOARD),
				open_only: false,
			};
			tasks.tasks(query, None).await?.items[0].due.xpect_none();
			OK
		})
		.await;
		with_scene(
			&mock,
			r#"due="Deadline" verbs=["tasks"]"#,
			async move |scene| {
				let tasks = scene.handle::<TaskTracker>().await?;
				tasks
					.apply(task(1), TaskOp::SetDue(day("2026-07-10")))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("only: Start date, Target date");
				OK
			},
		)
		.await;
	}

	/// What GitHub leaves out without a word is told, an issue that was made
	/// being named.
	#[beet::test]
	async fn tells_what_was_dropped() {
		let mock = MockGithub::default();
		mock.account().can_push = false;
		let account = mock.clone();
		with_scene(&mock, DUE, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			let hubot = vec![AssigneeId::parse("hubot")?];
			let new = || NewTask {
				board: board(BOARD),
				title: "Weed the beds".into(),
				description: None,
				due: None,
				assignees: Vec::new(),
				status: None,
			};
			let next = MANY + 1;
			for (index, task) in [
				NewTask {
					assignees: hubot.clone(),
					..new()
				},
				NewTask {
					due: day("2026-07-10"),
					..new()
				},
			]
			.into_iter()
			.enumerate()
			{
				let err =
					tasks.create(task, CallToken::mint()).await.unwrap_err();
				let failure = failure(&err);
				failure.kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
				failure
					.message
					.xpect_contains(&format!("issue {}", next + index as u64));
			}
			for op in [
				TaskOp::SetAssignees(hubot),
				TaskOp::SetDue(day("2026-07-10")),
				TaskOp::SetDue(None),
			] {
				let err = tasks.apply(task(1), op).await.unwrap_err();
				failure(&err).kind.xpect_eq(ApiFailureKind::Forbidden);
			}
			tasks
				.apply(task(1), TaskOp::SetDone(true))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("has it as `open`");
			let err = scene
				.own::<GithubClient>()
				.await?
				.set_labels(&task(1), vec!["bug".into()])
				.await
				.unwrap_err();
			failure(&err).kind.xpect_eq(ApiFailureKind::Forbidden);

			// what would be, before any is made
			let made = account.account().issues.len();
			let many = (0..11)
				.map(|index| AssigneeId::parse(&format!("user{index}")))
				.collect::<Result<Vec<_>>>()?;
			for task in [
				NewTask {
					assignees: many,
					..new()
				},
				NewTask {
					status: Some(status("merged")),
					..new()
				},
				NewTask {
					due: day("2026-07"),
					..new()
				},
			] {
				tasks.create(task, CallToken::mint()).await.xpect_err();
			}
			account.account().issues.len().xpect_eq(made);
			OK
		})
		.await;
	}

	/// An issue transferred is gone from its board, where a repository renamed,
	/// or that the token may not see, is an error, since every issue of it
	/// answers alike.
	#[beet::test]
	async fn tells_what_moved() {
		with_scene(&MockGithub::default(), PLAIN, async move |scene| {
			let tasks = scene.handle::<TaskTracker>().await?;
			tasks.task(task(TRANSFERRED)).await?.xpect_none();
			let renamed = RENAMED.replace('/', ".");
			tasks
				.task(TaskRef::parse(&format!("{renamed}:1"))?)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("its present name");
			tasks.task(task(9002)).await?.xpect_none();
			tasks
				.task(TaskRef::parse("octocat.unseen:1")?)
				.await
				.unwrap_err()
				.xmap(|err| failure(&err).kind)
				.xpect_eq(ApiFailureKind::NotFound);
			tasks
				.apply(task(TRANSFERRED), TaskOp::SetTitle("Moved".into()))
				.await
				.xpect_err();
			OK
		})
		.await;
	}

	#[beet::test]
	async fn reads_what_is_beside_issues() {
		with_scene(&MockGithub::default(), PLAIN, async move |scene| {
			let client = scene.own::<GithubClient>().await?;
			let name = RepositoryName::parse(SITE)?;
			let repository = client.repository(&name).await?.read()?;
			repository.board.xpect_eq(board(SITE_BOARD));
			let pull = client.pull(&task(PULL)).await?;
			pull.head.as_str().xpect_eq("octocat:new-topic");
			pull.is_mergeable.xpect_none();
			// an issue is none
			client.pull(&task(1)).await.xpect_err();

			client.labels(&board(BOARD)).await?.len().xpect_eq(2);
			client
				.set_labels(&task(1), vec!["Good first issue".into()])
				.await?
				.xpect_eq(vec!["good first issue".to_string()]);
			client
				.set_labels(&task(1), vec!["bug".into(), "urgent".into()])
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("no label `urgent`");
			client.set_labels(&task(1), Vec::new()).await?.xpect_empty();
			OK
		})
		.await;
	}

	#[beet::test]
	async fn comments_once() {
		with_scene(&MockGithub::default(), PLAIN, async move |scene| {
			let client = scene.own::<GithubClient>().await?;
			let receipts =
				CallReceipts::new(scene.tables().await?, Github::ID, "octocat");
			let body = |act: usize| format!("Comment {act}");
			ContractChecks::new(&scene.mock)
				.act(
					"comment",
					false,
					|act, token| {
						client.comment(&receipts, task(1), body(act), token)
					},
					|act| {
						let client = client.clone();
						Box::pin(async move {
							client
								.comments(&task(1), None)
								.await?
								.items
								.iter()
								.filter(|comment| comment.body == body(act))
								.count()
								.xok()
						})
					},
				)
				.await
		})
		.await;
	}

	#[beet::test]
	async fn releases_once() {
		let mock = MockGithub::default();
		let account = mock.clone();
		with_scene(&mock, PLAIN, async move |scene| {
			let client = scene.own::<GithubClient>().await?;
			let receipts =
				CallReceipts::new(scene.tables().await?, Github::ID, "octocat");
			let release = |act: usize| NewGithubRelease {
				board: board(BOARD),
				tag: format!("v{act}.0.0").into(),
				target: None,
				name: None,
				body: None,
				is_noted: false,
				is_prerelease: false,
				is_published: false,
			};
			ContractChecks::new(&scene.mock)
				.act(
					"create release",
					false,
					|act, token| {
						client.create_release(&receipts, release(act), token)
					},
					|act| {
						let client = client.clone();
						Box::pin(async move {
							client
								.releases(&board(BOARD), None)
								.await?
								.items
								.iter()
								.filter(|held| {
									held.tag == release(act).tag
										&& held.is_draft
								})
								.count()
								.xok()
						})
					},
				)
				.await?;

			// published only where it says to be
			let published = client
				.create_release(
					&receipts,
					NewGithubRelease {
						is_published: true,
						..release(1000)
					},
					CallToken::mint(),
				)
				.await?;
			published.is_draft.xpect_false();
			published.published.xpect_some();
			client
				.create_release(
					&receipts,
					NewGithubRelease {
						target: Some("next".into()),
						name: Some("Early".into()),
						body: Some("Try it.".into()),
						is_noted: true,
						is_prerelease: true,
						is_published: true,
						..release(1001)
					},
					CallToken::mint(),
				)
				.await?
				.is_prerelease
				.xpect_true();
			let asked = account.account().asked_releases.clone();
			asked[asked.len() - 2..].to_vec().xpect_eq(vec![
				json!({
					"tag_name": "v1000.0.0", "draft": false,
					"prerelease": false, "generate_release_notes": false,
					"make_latest": "true",
				}),
				json!({
					"tag_name": "v1001.0.0", "draft": false,
					"prerelease": true, "generate_release_notes": true,
					"target_commitish": "next", "name": "Early",
					"body": "Try it.",
				}),
			]);
			OK
		})
		.await;
	}

	/// Whoever consents is told the title, the repository and who sees it.
	#[beet::test]
	async fn shows_what_it_would_do() {
		with_scene(&MockGithub::default(), PLAIN, async move |scene| {
			let tag = scene
				.world()
				.with_state::<Query<Entity, With<GithubClient>>, _>(|query| {
					query.iter().next()
				})
				.await
				.unwrap();
			let tag = scene.world().entity(tag);
			tag.call_detached(
				GithubCreateComment::describe.into_action(),
				Request::post(format!("comment?task={BOARD}:{PULL}")),
			)
			.await?
			.xpect_eq(
				"comment on pull request 205 of octocat/Hello-World, `Issue \
				 205`",
			);
			for (is_published, says) in
				[(true, "published to everybody"), (false, "as a draft")]
			{
				let body = json!({ "release": {
					"board": BOARD, "tag": "v1.0.0",
					"is_published": is_published,
				} });
				tag.call_detached(
					GithubCreateRelease::describe.into_action(),
					Request::post("release").with_json_body(&body)?,
				)
				.await?
				.xpect_eq(format!("`v1.0.0` of octocat/Hello-World, {says}"));
			}
			OK
		})
		.await;
	}

	fn watched() -> String {
		format!(r#"repositories=["{GARDEN}"] watch=["tasks"]"#)
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		with_scene(&MockGithub::default(), &watched(), async move |scene| {
			let feed = scene.feed("tasks").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await;
	}

	/// An issue changed while every page is read is not taken to be gone, nor
	/// one while what changed is.
	#[beet::test]
	async fn misses_nothing_that_moves() {
		let mock = MockGithub::default();
		let account = mock.clone();
		with_scene(&mock, PLAIN, async move |scene| {
			let client = scene.own::<GithubClient>().await?;
			let name = RepositoryName::parse(GARDEN)?;
			for (since, moved) in
				[(None, 50), (Some(Timestamp::UNIX_EPOCH), 60)]
			{
				// one the second page has, by when each was updated
				account.account().restless = Some(moved as usize - 1);
				let mut listed = HashSet::new();
				let mut pages = 0;
				let mut page = None;
				loop {
					let answer =
						client.changed(&name, since, page.as_ref()).await?;
					pages += 1;
					listed
						.extend(answer.items.iter().map(|issue| issue.number));
					match answer.next {
						Some(next) => page = Some(next),
						None => break,
					}
				}
				// the one that moved is after the next `since`
				let missed = (1..=MANY)
					.filter(|number| !listed.contains(number))
					.collect::<Vec<_>>();
				let may_miss =
					|number: &u64| since.is_some() && *number == moved;
				missed.iter().all(may_miss).xpect_true();
				// as few as they fit in
				pages.xpect_eq(3);
			}
			OK
		})
		.await;
	}

	/// `body` as GitHub posts it, by
	/// [webhook events and payloads](https://docs.github.com/en/webhooks/webhook-events-and-payloads#delivery-headers).
	fn delivery(event: &str, secret: &str, body: &Json) -> Request {
		let body = body.to_string();
		let mac = HmacSha256::sign(secret.as_bytes(), body.as_bytes());
		let signature = format!("sha256={}", digest_ext::to_hex(&mac));
		Request::post(HOOK_URL)
			.with_header_raw(GithubHook::EVENT, event)
			.with_header_raw(GithubHook::SIGNATURE, &signature)
			.with_body(body)
	}

	/// By the example of
	/// [testing the webhook payload validation](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries#testing-the-webhook-payload-validation).
	#[beet::test]
	async fn proves_the_published_example() {
		with_scene(&MockGithub::default(), &watched(), async move |scene| {
			let secret = "It's a Secret to Everybody";
			let hook = scene.hook().await?;
			let name = SecretRef::new("published");
			let store = SecretStore::new(
				MemorySecretStore::default().with_value(&name, &secret.into()),
			);
			let proof = hook.hook.proof(StoredSecret::new(store, name));
			let parts = Request::post(HOOK_URL)
				.with_header_raw(
					GithubHook::SIGNATURE,
					"sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17",
				)
				.into_parts()
				.0;
			for (body, trust) in [
				("Hello, World!", HookTrust::Proven),
				("Hello, World?", HookTrust::Refused),
			] {
				proof
					.check(&parts, &body.into(), HOOK_URL, Timestamp::now())
					.await?
					.xpect_eq(trust);
			}
			OK
		})
		.await;
	}

	/// What is posted lands under the id a poll would give it, so once.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockGithub::default();
		let account = mock.clone();
		with_scene(&mock, &watched(), async move |scene| {
			let (hook, feed) =
				(scene.hook().await?, scene.feed("tasks").await?);
			hook.register(Url::parse("https://example.com")?).await?;
			feed.pass().await?.landed.xpect_eq(0);
			let secret = {
				let account = account.account();
				let (_, held) = account.hooks.last().unwrap();
				text(&held["config"], "content_type").xpect_eq("json");
				text(&held["config"], "url").xpect_eq(HOOK_URL);
				text(&held["config"], "secret").to_string()
			};

			// 1. an issue opened
			account.happen(MockEvent::Arrives {
				resource: "tasks".into(),
			});
			let newcomer = account.account().issues.last().unwrap().1.clone();
			let body = json!({
				"action": "opened",
				"issue": newcomer,
				"repository": { "full_name": GARDEN },
			});
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: delivery("issues", &secret, &body),
					old: None,
				})
				.await?;
			feed.state().await?.landed.xpect_eq(1);
			feed.pass().await?.landed.xpect_eq(1);

			// 2. what each other says
			let read = async |event: &str, body: &Json| {
				let request = delivery(event, &secret, body);
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				hook.hook.read(parts, body).await
			};
			let nothing = |delivery: HookDelivery| {
				matches!(
					delivery,
					HookDelivery::Changes(changes) if changes.is_empty()
				)
			};
			let mut gone = body.clone();
			gone["action"] = json!("transferred");
			let HookDelivery::Within { scope, changes } =
				read("issues", &gone).await?
			else {
				bevybail!("a transfer told of no change");
			};
			scope.as_str().xpect_eq(BOARD);
			matches!(changes[0].event, ChangeEvent::Removed { .. })
				.xpect_true();
			let mut comment = body.clone();
			comment["comment"] = json!({ "id": 1 });
			matches!(
				read("issue_comment", &comment).await?,
				HookDelivery::Wake
			)
			.xpect_true();
			let ping = json!({ "zen": "Design for failure.", "hook_id": 1 });
			nothing(read("ping", &ping).await?).xpect_true();
			let mut elsewhere = body.clone();
			elsewhere["repository"]["full_name"] = json!(SITE);
			nothing(read("issues", &elsewhere).await?).xpect_true();
			OK
		})
		.await;
	}

	/// One on each repository however often it is asked for, and none but those
	/// at the address ended.
	#[beet::test]
	async fn keeps_one_webhook_a_repository() {
		let mock = MockGithub::default();
		mock.account().hooks.push((
			GARDEN.into(),
			json!({
				"id": 8001, "name": "web", "active": true, "events": ["push"],
				"config": { "url": "https://another.example.com" },
			}),
		));
		let account = mock.clone();
		let watched =
			format!(r#"repositories=["{GARDEN}", "{SITE}"] watch=["tasks"]"#);
		with_scene(&mock, &watched, async move |scene| {
			let hook = scene.hook().await?;
			let base = Url::parse("https://example.com")?;
			hook.register(base.clone()).await?;
			hook.register(base).await?;
			account
				.account()
				.hooks
				.iter()
				.map(|(of, _)| of.as_str())
				.collect::<Vec<_>>()
				.xpect_eq(vec![GARDEN, GARDEN, SITE]);
			hook.unregister().await?.xpect_true();
			let left = account.account().hooks.clone();
			left.len().xpect_eq(1);
			left[0].1["id"].clone().xpect_eq(json!(8001));
			OK
		})
		.await;
	}
}
