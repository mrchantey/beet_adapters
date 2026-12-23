//! [`JiraClient`], the REST API as one account asks it.
use crate::document::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`Jira`] asks through, shared by its contract and its feeds.
#[derive(Debug, Clone)]
pub(crate) struct JiraClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
	/// The address people open the site at, which a token with scopes is not
	/// asked for at.
	pub site: SmolStr,
	/// The type a new issue is of, by its name or its id.
	pub issue_type: Option<SmolStr>,
}

impl ProductProvider for JiraClient {
	fn id(&self) -> &'static str { Jira::ID }
	fn describe(&self) -> String {
		format!("jira as `{}`, at {}", self.account, self.site)
	}
}

impl JiraClient {
	/// How many issues a page asks for, Jira answering fewer where it likes.
	const PAGE: u32 = 100;
	/// Of issues with little asked about each.
	const LONG_PAGE: u32 = 1_000;
	/// The most types, or fields of one, a page holds.
	const META_PAGE: &'static str = "200";

	/// Whether `err` is a refusal of this kind.
	pub fn is_refusal(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// `None` for what is not there.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err) if Self::is_refusal(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	pub async fn get<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// A page of the projects whose first is at `start`, by
	/// [search for projects](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-projects/#api-rest-api-3-project-search-get),
	/// archived ones left out.
	pub async fn projects(&self, start: usize) -> Result<WireProjects> {
		let request = Request::get("project/search")
			.with_param("startAt", &start.to_string())
			.with_param("maxResults", "100")
			.with_param("orderBy", "key");
		let answer = self.get("list projects", request).await;
		// where there are none it says that there is nothing here
		Self::found(answer)?
			.unwrap_or(WireProjects {
				values: Vec::new(),
				is_last: true,
			})
			.xok()
	}

	/// The statuses each type of issue in `board` has, by
	/// [all statuses for a project](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-projects/#api-rest-api-3-project-projectidorkey-statuses-get).
	pub async fn statuses_of(
		&self,
		board: &str,
	) -> Result<Vec<WireTypeStatuses>> {
		let board = JiraId::project(board)?;
		let request = Request::get(format!("project/{board}/statuses"));
		self.get("list statuses", request).await
	}

	/// Whom an issue of `board` can be assigned to, by
	/// [find users assignable to issues](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-user-search/#api-rest-api-3-user-assignable-search-get).
	///
	/// It answers those assignable among the users asked for, "up to the
	/// thousandth user", so one page asks for all it would ever tell.
	pub async fn assignable(&self, board: &str) -> Result<Vec<WireUser>> {
		let request = Request::get("user/assignable/search")
			.with_param("project", JiraId::project(board)?)
			.with_param("query", "")
			.with_param("maxResults", "1000");
		self.get("list assignable users", request).await
	}

	/// A page of a [search](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issue-search/#api-rest-api-3-search-jql-post)
	/// within `board`, which `clause` narrows, holding `fields` of each.
	async fn search<T: DeserializeOwned>(
		&self,
		board: &str,
		clause: &str,
		fields: &[&str],
		limit: u32,
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let board = JiraId::project(board)?;
		let mut body = json!({
			"jql": format!("project = {board}{clause}"),
			"fields": fields,
			"maxResults": limit,
		});
		if let Some(page) = &page {
			body["nextPageToken"] = json!(page.as_str());
		}
		let request = Request::post("search/jql").with_json_body(&body)?;
		let answer = self.get::<WireFound<T>>("search issues", request).await;
		let found = match answer {
			// what is wrong with it is the project, where that is gone
			Err(err) if Self::is_refusal(&err, ApiFailureKind::Invalid) => {
				let request = Request::get(format!("project/{board}"));
				self.get::<WireNamed>("read project", request).await?;
				return Err(err);
			}
			answer => answer?,
		};
		Paged {
			items: found.issues,
			next: found.next_page_token.map(PageCursor::new),
		}
		.xok()
	}

	/// A page of the issues in `board`, the oldest first so that one made
	/// meanwhile moves none between pages.
	pub async fn issues(
		&self,
		query: &TaskQuery,
		page: Option<PageCursor>,
	) -> Result<Paged<WireIssue>> {
		let clause = match query.open_only {
			true => " AND statusCategory != Done ORDER BY created ASC",
			false => " ORDER BY created ASC",
		};
		self.search(
			query.board.as_str(),
			clause,
			&WireIssue::FIELDS,
			Self::PAGE,
			page,
		)
		.await
	}

	/// A page of the issues in `board` updated at or after `since`, all of
	/// them where `None`.
	///
	/// A time in quotes would be to the minute and in the zone of whoever
	/// asks. A number is
	/// "[milliseconds after epoch](https://support.atlassian.com/jira-software-cloud/docs/jql-fields/#Updated)".
	pub async fn changed(
		&self,
		board: &str,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ModifiedItem>> {
		let clause = match since {
			Some(since) => {
				let since = since.millis().max(0);
				format!(" AND updated >= {since} ORDER BY updated ASC")
			}
			None => " ORDER BY created ASC".into(),
		};
		let page = self
			.search::<WireChanged>(
				board,
				&clause,
				&["updated"],
				Self::LONG_PAGE,
				page,
			)
			.await?;
		Paged {
			items: page
				.items
				.into_iter()
				.map(|issue| {
					ModifiedItem {
						modified: WireTime::read(&issue.fields.updated)?,
						id: issue.id,
					}
					.xok()
				})
				.collect::<Result<_>>()?,
			next: page.next,
		}
		.xok()
	}

	/// `task` with `fields`, `None` where its project has it no more, since an
	/// issue keeps its id where it is moved.
	async fn read(
		&self,
		task: &TaskRef,
		fields: &str,
	) -> Result<Option<WireIssue>> {
		let board = JiraId::project(task.board().as_str())?;
		let id = JiraId::issue(task.id().as_str())?;
		let request =
			Request::get(format!("issue/{id}")).with_param("fields", fields);
		let answer = self.get::<WireIssue>("read issue", request).await;
		Self::found(answer)?
			.filter(|issue| issue.fields.project.id == board)
			.xok()
	}

	pub async fn issue(&self, task: &TaskRef) -> Result<Option<WireIssue>> {
		self.read(task, &WireIssue::FIELDS.join(",")).await
	}

	/// Refuse an issue its project has not got, which a write would otherwise
	/// change where it is.
	pub async fn require_issue(&self, task: &TaskRef) -> Result<WireIssue> {
		self.issue(task)
			.await?
			.ok_or_else(|| bevyhow!("there is no task `{task}`"))
	}

	/// The words of an issue's description.
	pub async fn description_of(&self, task: &TaskRef) -> Result<String> {
		let fields = format!("{},description", WireIssue::FIELDS.join(","));
		self.read(task, &fields)
			.await?
			.ok_or_else(|| bevyhow!("there is no task `{task}`"))?
			.fields
			.description
			.xmap(|document| AtlassianDocument::read(&document))
			.xok()
	}

	/// Write over what an issue has, which lands the same however often it is
	/// sent and is answered with nothing.
	pub async fn write(
		&self,
		action: &str,
		request: Request,
		body: &Json,
	) -> Result {
		let request = request.with_json_body(body)?;
		self.api.send(action, request, Resend::Safe).await?;
		OK
	}

	/// Take the one transition of `issue` to `wanted`, by
	/// [transition issue](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issues/#api-rest-api-3-issue-issueidorkey-transitions-post).
	/// One that is there already stays, since the way there is gone.
	pub async fn move_to(
		&self,
		task: &TaskRef,
		issue: WireIssue,
		wanted: &TaskStatusId,
	) -> Result<WireIssue> {
		if issue.fields.status.id == wanted.as_str() {
			return issue.xok();
		}
		// 1. the ways out of where it is
		let path = format!("issue/{}/transitions", issue.id);
		let request = Request::get(path.as_str())
			.with_param("expand", "transitions.fields");
		let ways = self
			.get::<WireTransitions>("list transitions", request)
			.await?
			.transitions;
		// 2. the one there that asks for the least
		let way = ways
			.iter()
			.filter(|way| way.to.id == wanted.as_str())
			.min_by_key(|way| way.needs().len());
		let Some(way) = way else {
			return Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable: WireStatus::listed(ways.iter().map(|way| &way.to))?,
			}
			.into());
		};
		let fields = way.needs();
		if !fields.is_empty() {
			return Err(TaskError::FieldsRequired { fields }.into());
		}
		// 3. once, for a second time it may be no way out any more
		let request = Request::post(path)
			.with_json_body(&json!({ "transition": { "id": way.id } }))?;
		let answer = self
			.api
			.send("move issue", request, Resend::Once {
				look: "look at its status",
			})
			.await;
		match answer {
			Ok(_) => self.require_issue(task).await,
			// moved, where only the reply was lost
			Err(err) => match self.issue(task).await {
				Ok(Some(now)) if now.fields.status.id == wanted.as_str() => {
					now.xok()
				}
				_ => Err(err),
			},
		}
	}

	/// To the one status that says it is `done`, or that it is not, of those
	/// its type of issue has.
	pub async fn move_to_done(
		&self,
		task: &TaskRef,
		issue: WireIssue,
		done: bool,
	) -> Result<WireIssue> {
		if issue.fields.status.is_done() == done {
			return issue.xok();
		}
		let kind = &issue.fields.issuetype;
		let kinds = self.statuses_of(task.board().as_str()).await?;
		let mut choices = kinds
			.iter()
			.filter(|held| held.id == kind.id)
			.flat_map(|held| &held.statuses)
			.xmap(WireStatus::listed)?
			.into_iter()
			.filter(|status| status.done == Some(done))
			.collect::<Vec<_>>();
		match choices.len() {
			0 => bevybail!(
				"no status of a `{}` here says that it is {}",
				kind.name,
				match done {
					true => "done",
					false => "open",
				}
			),
			1 => {
				let status = choices.remove(0).id;
				self.move_to(task, issue, &status).await
			}
			_ => Err(TaskError::AmbiguousStatus { choices }.into()),
		}
	}

	/// The type a new issue of `board` is of: the one the tag names, else
	/// `Task` where there is one, else the first that stands by itself.
	pub async fn new_type(&self, board: &str) -> Result<WireIssueType> {
		let request = Request::get(format!(
			"issue/createmeta/{}/issuetypes",
			JiraId::project(board)?
		))
		.with_param("maxResults", Self::META_PAGE);
		let types = self
			.get::<WireIssueTypes>("list issue types", request)
			.await?
			.issue_types
			.into_iter()
			// one within another needs that other
			.filter(|held| !held.subtask)
			.collect::<Vec<_>>();
		let named = |name: &str| {
			types.iter().find(|held| {
				held.id == name
					|| held.name.to_lowercase() == name.to_lowercase()
			})
		};
		let found = match &self.issue_type {
			Some(name) => named(name),
			None => named("Task").or_else(|| {
				types.iter().find(|held| held.hierarchy_level == 0)
			}),
		};
		found.cloned().ok_or_else(|| {
			let names = types
				.iter()
				.map(|held| held.name.as_str())
				.collect::<Vec<_>>()
				.join(", ");
			match (&self.issue_type, types.is_empty()) {
				(_, true) => bevyhow!(
					"`{}` can make no issue in the project `{board}`",
					self.account
				),
				(Some(name), _) => {
					bevyhow!("no issue here is a `{name}`, only: {names}")
				}
				(None, _) => bevyhow!(
					"name the `issue_type` of a new task, one of: {names}"
				),
			}
		})
	}

	/// Make an issue with `fields`, by
	/// [create issue](https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issues/#api-rest-api-3-issue-post).
	///
	/// # Errors
	/// Errors with [`TaskError::FieldsRequired`] where its project needs more
	/// than these.
	pub async fn create_issue(
		&self,
		board: &str,
		kind: &WireIssueType,
		fields: Json,
	) -> Result<WireCreated> {
		let request = Request::post("issue")
			.with_json_body(&json!({ "fields": &fields }))?;
		let answer = self
			.api
			.send("create issue", request, Resend::Once {
				look: "look in the project",
			})
			.await;
		match answer {
			Err(err) if Self::is_refusal(&err, ApiFailureKind::Invalid) => {
				let needs = self.create_needs(board, kind, &fields).await?;
				match needs.is_empty() {
					true => Err(err),
					false => {
						Err(TaskError::FieldsRequired { fields: needs }.into())
					}
				}
			}
			answer => answer?.json(),
		}
	}

	/// What an issue of `kind` cannot be made without and `fields` have not
	/// got.
	async fn create_needs(
		&self,
		board: &str,
		kind: &WireIssueType,
		fields: &Json,
	) -> Result<Vec<SmolStr>> {
		let request = Request::get(format!(
			"issue/createmeta/{board}/issuetypes/{}",
			kind.id
		))
		.with_param("maxResults", Self::META_PAGE);
		self.get::<WireCreateFields>("list fields", request)
			.await?
			.fields
			.into_iter()
			.filter(|field| {
				field.is_needed()
					// whoever asks, where nothing says
					&& field.key != "reporter"
					&& fields.get(field.key.as_str()).is_none()
			})
			.map(|field| field.name)
			.collect::<Vec<_>>()
			.xok()
	}
}
