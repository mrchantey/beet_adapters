//! [`GoogleTasksApi`], the requests more than one part of the adapter makes.
use super::product::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// One person's task lists.
#[derive(Debug, Clone, Component)]
pub(super) struct GoogleTasksApi {
	pub api: ApiClient,
	/// The name of their account.
	pub account: SmolStr,
}

/// Which tasks of a list to answer.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct TaskFilter {
	pub open_only: bool,
	/// Modified since, those removed among them.
	pub since: Option<Timestamp>,
}

impl ProductProvider for GoogleTasksApi {
	fn id(&self) -> &'static str { GoogleTasks::ID }
	fn describe(&self) -> String { format!("google tasks of {}", self.account) }
}

impl GoogleTasksApi {
	/// The longest a title may be.
	const TITLE: usize = 1024;
	/// The longest notes may be.
	const NOTES: usize = 8192;
	/// The most a page may hold, of tasks and, by the stricter of two pages, of
	/// lists
	/// ([parameters](https://developers.google.com/workspace/tasks/params)).
	const PAGE: &'static str = "100";

	/// The path of a method, each of `segments` encoded as one.
	pub fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("tasks/v1"), Url::push)
	}

	/// The path of the lists, or of one.
	pub fn lists_path<'a>(list: impl IntoIterator<Item = &'a str>) -> Url {
		Self::path(["users", "@me", "lists"].into_iter().chain(list))
	}

	/// The path of a task.
	pub fn task_path(task: &TaskRef) -> Url {
		Self::path([
			"lists",
			task.board().as_str(),
			"tasks",
			task.id().as_str(),
		])
	}

	/// What `request` answers.
	pub async fn send<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// What `request` reads, `None` where it is not found.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.send(action, request, Resend::Safe).await {
			Ok(found) => Some(found).xok(),
			Err(err) if Self::is_missing(&err) => None.xok(),
			Err(err) => Err(err),
		}
	}

	pub fn is_missing(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}

	/// By [tasklists.list](https://developers.google.com/workspace/tasks/reference/rest/v1/tasklists/list).
	pub async fn lists(
		&self,
		page: Option<PageCursor>,
	) -> Result<WirePage<WireTaskList>> {
		let mut request = Request::get(Self::lists_path([]))
			.with_param("maxResults", Self::PAGE);
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.send("list task lists", request, Resend::Safe).await
	}

	/// By [tasks.list](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/list).
	///
	/// Each flag is sent, two pages of the documentation disagreeing on what
	/// one left out means.
	pub async fn tasks(
		&self,
		list: &str,
		filter: TaskFilter,
		page: Option<PageCursor>,
	) -> Result<WirePage<WireTask>> {
		let flag = |is_shown: bool| match is_shown {
			true => "true",
			false => "false",
		};
		let mut request = Request::get(Self::path(["lists", list, "tasks"]))
			.with_param("maxResults", Self::PAGE)
			// those assigned to the person in a document or a chat
			.with_param("showAssigned", "true")
			.with_param("showCompleted", flag(!filter.open_only))
			// else none that was completed in Google's own apps, nor one
			// hidden and since reopened
			.with_param("showHidden", "true")
			.with_param("showDeleted", flag(filter.since.is_some()));
		if let Some(since) = filter.since {
			request = request.with_param("updatedMin", &since.format_iso8601());
		}
		if let Some(page) = &page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.send("list tasks", request, Resend::Safe).await
	}

	/// A task that has not been removed, by
	/// [tasks.get](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/get),
	/// which may answer one that has.
	pub async fn task(&self, task: &TaskRef) -> Result<Option<WireTask>> {
		let request = Request::get(Self::task_path(task));
		self.find::<WireTask>("get task", request)
			.await?
			.filter(|task| !task.deleted)
			.xok()
	}

	/// [`task`](Self::task), or an error where there is none.
	pub async fn require_task(
		&self,
		action: &'static str,
		task: &TaskRef,
	) -> Result<WireTask> {
		self.task(task).await?.ok_or_else(|| {
			self.error(
				action,
				ApiFailureKind::NotFound,
				format!("there is no task `{task}`"),
			)
		})
	}

	/// Write `fields` over a task, by
	/// [tasks.patch](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/patch),
	/// however often that takes.
	pub async fn patch(
		&self,
		action: &'static str,
		task: &TaskRef,
		fields: Json,
	) -> Result<WireTask> {
		// one that was removed may still be there to be written over
		self.require_task(action, task).await?;
		let request =
			Request::patch(Self::task_path(task)).with_json_body(&fields)?;
		self.send(action, request, GoogleReader::repeatable()).await
	}

	/// Refuse a text longer than Google holds, counted as its apps do, where
	/// most emoji are two
	/// ([create_task](https://developers.google.com/workspace/tasks/reference/mcp/tools_list/create_task)).
	fn check_length(
		&self,
		action: &'static str,
		what: &str,
		text: &str,
		most: usize,
	) -> Result {
		let length = text.encode_utf16().count();
		if length > most {
			return Err(self.error(
				action,
				ApiFailureKind::Invalid,
				format!(
					"{what} is {length} characters, and {most} is the most"
				),
			));
		}
		OK
	}

	pub fn check_title(&self, action: &'static str, title: &str) -> Result {
		self.check_length(action, "a title", title, Self::TITLE)
	}

	pub fn check_notes(&self, action: &'static str, notes: &str) -> Result {
		self.check_length(action, "a description", notes, Self::NOTES)
	}

	/// The error of a call that was not sent, or that succeeded and did not do
	/// as asked.
	pub fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
