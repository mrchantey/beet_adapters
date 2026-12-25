//! What of the
//! [Google Tasks API](https://developers.google.com/workspace/tasks/reference/rest)
//! is read, each type and field as it spells them.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::IgnoredAny;

/// `TaskLists` and `Tasks`, a page of either.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WirePage<T> {
	#[serde(default = "Vec::new")]
	pub items: Vec<T>,
	pub next_page_token: Option<SmolStr>,
}

/// `TaskList`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct WireTaskList {
	pub id: SmolStr,
	#[serde(default)]
	pub title: String,
}

/// `Task`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireTask {
	pub id: SmolStr,
	#[serde(default)]
	pub title: String,
	pub notes: Option<String>,
	pub status: Option<SmolStr>,
	/// The day it is scheduled for, its time of day meaning nothing.
	pub due: Option<SmolStr>,
	pub updated: Option<SmolStr>,
	#[serde(default)]
	pub deleted: bool,
	/// None for one at the top of its list.
	pub parent: Option<SmolStr>,
	/// Where a person opens it.
	pub web_view_link: Option<SmolStr>,
	/// Where the api has it.
	pub self_link: Option<SmolStr>,
	/// Only for one assigned to the person in a document or a chat.
	pub assignment_info: Option<IgnoredAny>,
}

impl<T> WirePage<T> {
	/// This page, each item through `func`.
	pub fn read<O>(self, func: impl FnMut(T) -> Result<O>) -> Result<Paged<O>> {
		Paged {
			items: self.items,
			next: self.next_page_token.map(PageCursor::new),
		}
		.try_map(func)
	}
}

impl WireTaskList {
	pub fn board(self) -> Result<TaskBoard> {
		TaskBoard {
			id: TaskBoardId::parse(&self.id)?,
			name: self.title,
		}
		.xok()
	}
}

impl WireTask {
	pub const OPEN: &'static str = "needsAction";
	pub const COMPLETED: &'static str = "completed";

	/// Every status there is.
	pub fn statuses() -> Result<Vec<TaskStatus>> {
		[Self::OPEN, Self::COMPLETED]
			.into_iter()
			.map(Self::status_of)
			.collect()
	}

	/// The status Google writes as `word`, one it has added since under its own
	/// name.
	fn status_of(word: &str) -> Result<TaskStatus> {
		let (name, done) = match word {
			Self::OPEN => ("Needs action", Some(false)),
			Self::COMPLETED => ("Completed", Some(true)),
			word => (word, None),
		};
		TaskStatus {
			id: TaskStatusId::parse(word)?,
			name: name.into(),
			done,
		}
		.xok()
	}

	pub fn is_done(&self) -> bool {
		self.status.as_deref() == Some(Self::COMPLETED)
	}

	/// A day as Google takes one, "the time portion of the timestamp is
	/// discarded".
	///
	/// # Errors
	/// Errors for a month or a year, which Google has no way to hold.
	pub fn write_day(due: &PrecisionDate) -> Result<String> {
		match due.precision() {
			DatePrecision::YearMonthDay => format!("{due}T00:00:00.000Z").xok(),
			_ => bevybail!("a task is due on a day, and `{due}` is none"),
		}
	}

	/// The day alone, as it is written, whatever zone it is read in.
	pub fn day(&self) -> Result<Option<PrecisionDate>> {
		self.due
			.as_deref()
			.map(|due| {
				let day = due.split_once('T').map_or(due, |(day, _)| day);
				PrecisionDate::parse(day)
			})
			.transpose()
	}

	/// When it was last modified.
	pub fn modified(&self) -> Result<Timestamp> {
		self.updated
			.as_deref()
			.and_then(Timestamp::parse_rfc3339)
			.ok_or_else(|| {
				bevyhow!("the task `{}` does not say when it changed", self.id)
			})
	}

	/// As a task of `board`.
	pub fn tracked(self, board: &TaskBoardId) -> Result<TrackedTask> {
		let link = self.web_view_link.as_ref().or(self.self_link.as_ref());
		TrackedTask {
			task: TaskRef::new(board.clone(), TaskId::parse(&self.id)?)?,
			status: self.status.as_deref().map(Self::status_of).transpose()?,
			done: self.is_done(),
			due: self.day()?,
			assignees: Vec::new(),
			modified: self.modified()?,
			url: link
				.ok_or_else(|| {
					bevyhow!("the task `{}` has no address", self.id)
				})?
				.xmap(|link| Url::parse(link.as_str()))?,
			title: self.title,
		}
		.xok()
	}
}
