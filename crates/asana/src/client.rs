//! [`AsanaClient`], the REST API as one account asks it.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`Asana`] asks through, shared by its contract, its feeds and its hook.
#[derive(Debug, Clone)]
pub(crate) struct AsanaClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
}

impl ProductProvider for AsanaClient {
	fn id(&self) -> &'static str { Asana::ID }
	fn describe(&self) -> String { format!("asana as `{}`", self.account) }
}

impl AsanaClient {
	/// The most a page holds, by
	/// [pagination](https://developers.asana.com/docs/pagination).
	const PAGE: &'static str = "100";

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

	/// The page of a listing at `offset`, the first where `None`.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
		offset: Option<&str>,
	) -> Result<Paged<T>> {
		let mut request = request.with_param("limit", Self::PAGE);
		if let Some(offset) = offset {
			request = request.with_param("offset", offset);
		}
		let page = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<T>>()?;
		Paged {
			items: page.data,
			next: page.next_page.map(|next| PageCursor::new(next.offset)),
		}
		.xok()
	}

	/// Every page of the listing `request` makes a request for.
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut offset = None::<PageCursor>;
		loop {
			let page = self
				.page::<T>(
					action,
					request(),
					offset.as_ref().map(PageCursor::as_str),
				)
				.await?;
			items.extend(page.items);
			match page.next {
				Some(next) => offset = Some(next),
				None => return items.xok(),
			}
		}
	}

	pub async fn workspaces(&self) -> Result<Vec<WireRef>> {
		self.all("list workspaces", || Request::get("workspaces"))
			.await
	}

	/// The workspace `board` is in.
	pub async fn workspace_of(&self, board: &str) -> Result<SmolStr> {
		let board = AsanaId::check("project", board)?;
		let request = Request::get(format!("projects/{board}"))
			.with_param("opt_fields", "workspace");
		self.api
			.send("read project", request, Resend::Safe)
			.await?
			.json::<WireData<WireProject>>()?
			.data
			.workspace
			.gid
			.xok()
	}

	/// The sections of `board`, in its order.
	pub async fn sections(&self, board: &str) -> Result<Vec<WireNamed>> {
		let board = AsanaId::check("project", board)?;
		self.all("list sections", || {
			Request::get(format!("projects/{board}/sections"))
				.with_param("opt_fields", "name")
		})
		.await
	}

	/// The section of `board` a status names.
	pub async fn section(
		&self,
		board: &str,
		wanted: &TaskStatusId,
	) -> Result<WireNamed> {
		let sections = self.sections(board).await?;
		match sections
			.iter()
			.find(|section| section.gid == wanted.as_str())
		{
			Some(section) => section.clone().xok(),
			None => Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable: sections
					.iter()
					.map(WireNamed::status)
					.collect::<Result<_>>()?,
			}
			.into()),
		}
	}

	/// A page of the tasks in `board`, those of its tasks' own left out, by
	/// [tasks of a project](https://developers.asana.com/reference/gettasksforproject).
	pub async fn tasks_of<T: DeserializeOwned>(
		&self,
		board: &str,
		fields: &str,
		open_only: bool,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let board = AsanaId::check("project", board)?;
		let mut request = Request::get(format!("projects/{board}/tasks"))
			.with_param("opt_fields", fields);
		if open_only {
			// "either incomplete or completed since this time"
			request = request.with_param("completed_since", "now");
		}
		self.page("list tasks", request, page.map(PageCursor::as_str))
			.await
	}

	/// `task` with `fields`, `None` where its board has it no more.
	async fn read(
		&self,
		task: &TaskRef,
		fields: &str,
	) -> Result<Option<WireTask>> {
		let board = AsanaId::check("project", task.board().as_str())?;
		let id = AsanaId::check("task", task.id().as_str())?;
		let request = Request::get(format!("tasks/{id}"))
			.with_param("opt_fields", fields);
		let answer = self.api.send("read task", request, Resend::Safe).await;
		let Some(response) = Self::found(answer)? else {
			return None.xok();
		};
		response
			.json::<WireData<WireTask>>()?
			.data
			.xsome()
			.filter(|found| found.membership(board).is_some())
			.xok()
	}

	pub async fn task_of(&self, task: &TaskRef) -> Result<Option<WireTask>> {
		self.read(task, WireTask::FIELDS).await
	}

	/// Refuse a task its board has not got, which a write would otherwise
	/// change where it is, or put there.
	pub async fn require_task(&self, task: &TaskRef) -> Result<WireTask> {
		self.task_of(task)
			.await?
			.ok_or_else(|| bevyhow!("there is no task `{task}`"))
	}

	/// What is written of a task, without its formatting.
	pub async fn notes(&self, task: &TaskRef) -> Result<String> {
		self.read(task, &format!("{},notes", WireTask::FIELDS))
			.await?
			.ok_or_else(|| bevyhow!("there is no task `{task}`"))?
			.notes
			.xok()
	}

	/// Write `fields` over those of a task, which lands the same however often
	/// it is asked, answering it as it now is.
	pub async fn set(
		&self,
		action: &str,
		task: &TaskRef,
		fields: Json,
	) -> Result<WireTask> {
		let id = AsanaId::check("task", task.id().as_str())?;
		let request = Request::put(format!("tasks/{id}"))
			.with_param("opt_fields", WireTask::FIELDS)
			.with_json_body(&json!({ "data": fields }))?;
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireData<WireTask>>()?
			.data
			.xok()
	}

	/// The field a task is `due` by.
	///
	/// # Errors
	/// Errors for a month or a year, which no task is due in.
	pub fn due(due: Option<PrecisionDate>) -> Result<(&'static str, Json)> {
		match due {
			None => ("due_on", Json::Null),
			Some(PrecisionDate::YearMonthDay(day)) => {
				("due_on", json!(day.to_string()))
			}
			Some(PrecisionDate::YearMonthDayTime(time)) => {
				("due_at", json!(time.format_iso8601()))
			}
			Some(due) => {
				bevybail!("a task is due on a day or at a time, not in {due}")
			}
		}
		.xok()
	}
}
