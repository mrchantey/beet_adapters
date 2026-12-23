//! [`BoardProperties`], which properties of a data source a task is kept in.
use crate::column::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The properties a tag names, by their names or their ids.
#[derive(Debug, Default, Clone)]
pub(crate) struct PropertyPicks {
	pub status: Option<SmolStr>,
	pub people: Option<SmolStr>,
	pub due: Option<SmolStr>,
}

/// The properties of a data source its tasks are read from and written to.
#[derive(Debug)]
pub(crate) struct BoardProperties {
	board: TaskBoardId,
	title: PropertyColumn,
	status: PropertyColumn,
	people: PropertyPick,
	due: PropertyPick,
}

/// The one property of a kind, where there is one.
#[derive(Debug)]
struct PropertyPick {
	kind: &'static str,
	/// What names it in a tag.
	field: &'static str,
	column: Option<PropertyColumn>,
	/// How many there are to pick from.
	count: usize,
}

impl PropertyPick {
	/// The property `named`, else the only one of its kind, else the one called
	/// as Notion's own templates do.
	///
	/// # Errors
	/// Errors where there is none of the name.
	fn new(
		columns: &[PropertyColumn],
		kind: &'static str,
		field: &'static str,
		named: &Option<SmolStr>,
		usual: &[&str],
	) -> Result<Self> {
		let mut found = columns
			.iter()
			.filter(|column| column.kind() == kind)
			.collect::<Vec<_>>();
		let count = found.len();
		match named {
			Some(named) => {
				found.retain(|column| {
					column.name() == named || column.property.id == *named
				});
				if found.is_empty() {
					bevybail!(
						"the data source has no {kind} property called \
						 `{named}`"
					);
				}
			}
			None if count > 1 => found.retain(|column| {
				usual
					.iter()
					.any(|usual| column.name().eq_ignore_ascii_case(usual))
			}),
			None => {}
		}
		Self {
			kind,
			field,
			column: match found.as_slice() {
				[only] => Some((*only).clone()),
				_ => None,
			},
			count,
		}
		.xok()
	}

	/// # Errors
	/// Errors where there is none, or none to be told from the others.
	fn needed(&self) -> Result<&PropertyColumn> {
		self.column.as_ref().ok_or_else(|| match self.count {
			0 => bevyhow!(
				"the data source has no {} property to keep it in",
				self.kind
			),
			count => bevyhow!(
				"the data source has {count} {} properties: name one as \
				 `{}`",
				self.kind,
				self.field
			),
		})
	}
}

/// The id of a status, in which a slash is written otherwise, being no part of
/// the contract's.
struct StatusOption;

impl StatusOption {
	fn id(option: &WireOption) -> Result<TaskStatusId> {
		TaskStatusId::parse(&option.id.replace('%', "%25").replace('/', "%2F"))
	}
}

impl BoardProperties {
	/// # Errors
	/// Errors where the data source has no status, which a board does.
	pub fn new(source: WireSource, picks: &PropertyPicks) -> Result<Self> {
		let board = TaskBoardId::parse(&source.id)?;
		let columns = PropertyColumn::all(source)?;
		let status = PropertyPick::new(
			&columns,
			"status",
			"status_property",
			&picks.status,
			&["Status"],
		)?;
		let people = PropertyPick::new(
			&columns,
			"people",
			"people_property",
			&picks.people,
			&["Assignee", "Assign"],
		)?;
		let due = PropertyPick::new(
			&columns,
			"date",
			"due_property",
			&picks.due,
			&["Due date", "Due"],
		)?;
		Self {
			status: status.needed()?.clone(),
			title: columns
				.into_iter()
				.find(|column| column.kind() == "title")
				.ok_or_else(|| bevyhow!("`{board}` has no title"))?,
			board,
			people,
			due,
		}
		.xok()
	}

	/// Whether `source` is a board of tasks.
	pub fn is_board(source: &WireSource) -> bool {
		source
			.properties
			.values()
			.any(|property| property.kind == "status")
	}

	/// The names of those a task is read from.
	pub fn names(&self) -> Vec<SmolStr> {
		[Some(&self.title), Some(&self.status)]
			.into_iter()
			.chain([self.people.column.as_ref(), self.due.column.as_ref()])
			.flatten()
			.map(|column| column.name().clone())
			.collect()
	}

	// ---- statuses ----

	/// Whether a status says that its task is done: those of the group
	/// `Complete`, which an older data source may have under another name and
	/// always has last.
	fn is_done(&self, option: &str) -> bool {
		let groups = &self.status.choices.groups;
		groups
			.iter()
			.find(|group| group.name == "Complete")
			.or(groups.last())
			.is_some_and(|group| group.option_ids.iter().any(|id| id == option))
	}

	fn status(&self, option: &WireOption) -> Result<TaskStatus> {
		TaskStatus {
			id: StatusOption::id(option)?,
			name: option.name.clone(),
			done: Some(self.is_done(&option.id)),
		}
		.xok()
	}

	pub fn statuses(&self) -> Result<Vec<TaskStatus>> {
		self.status
			.choices
			.options
			.iter()
			.map(|option| self.status(option))
			.collect()
	}

	/// The condition that leaves out a task that is done.
	pub fn open_filter(&self) -> Option<Json> {
		let done = self
			.status
			.choices
			.options
			.iter()
			.filter(|option| self.is_done(&option.id))
			.map(|option| option.name.as_str())
			.collect::<Vec<_>>();
		(!done.is_empty()).then(|| {
			json!({
				"property": self.status.name(),
				"status": { "does_not_equal": done },
			})
		})
	}

	// ---- written, each the name of a property and its value ----

	/// # Errors
	/// Errors for one of no words, which Notion shows as `Untitled`.
	pub fn write_title(&self, title: &str) -> Result<(SmolStr, Json)> {
		if title.trim().is_empty() {
			bevybail!("a task needs a title");
		}
		let held = self.title.write(&title.into())?;
		(self.title.name().clone(), held).xok()
	}

	/// # Errors
	/// Errors where the board has no such status.
	pub fn write_status(
		&self,
		wanted: &TaskStatusId,
	) -> Result<(SmolStr, Json)> {
		for option in &self.status.choices.options {
			if StatusOption::id(option)? == *wanted {
				let held = json!({ "status": { "id": option.id } });
				return (self.status.name().clone(), held).xok();
			}
		}
		Err(TaskError::StatusUnreachable {
			wanted: wanted.clone(),
			reachable: self.statuses()?,
		}
		.into())
	}

	/// The status that says a task is `done` or is not.
	///
	/// # Errors
	/// Errors where several do.
	pub fn write_done(&self, done: bool) -> Result<(SmolStr, Json)> {
		let mut choices = self.statuses()?;
		choices.retain(|status| status.done == Some(done));
		match choices.as_slice() {
			[only] => self.write_status(&only.id),
			[] => bevybail!(
				"no status of the board `{}` says that a task is {}",
				self.board,
				if done { "done" } else { "open" }
			),
			_ => Err(TaskError::AmbiguousStatus { choices }.into()),
		}
	}

	/// # Errors
	/// Errors for a month or a year, which no task is due in.
	pub fn write_due(
		&self,
		due: Option<PrecisionDate>,
	) -> Result<(SmolStr, Json)> {
		let column = self.due.needed()?;
		let start = due
			.map(|due| {
				PropertyColumn::write_time(due).ok_or_else(|| {
					bevyhow!(
						"a task is due on a day or at a time, not in {due}"
					)
				})
			})
			.transpose()?;
		let held = json!({
			"date": start.map(|start| json!({ "start": start })),
		});
		(column.name().clone(), held).xok()
	}

	pub fn write_assignees(
		&self,
		assignees: &[AssigneeId],
	) -> Result<(SmolStr, Json)> {
		let people = assignees
			.iter()
			.map(|assignee| AssignedPerson::write(assignee.as_str()))
			.collect::<Result<Vec<_>>>()?;
		let column = self.people.needed()?;
		(column.name().clone(), json!({ "people": people })).xok()
	}

	// ---- read ----

	/// The task `page` is.
	pub fn tracked(&self, page: &WirePage) -> Result<TrackedTask> {
		let held = |column: &PropertyColumn| {
			page.properties
				.get(column.name())
				.map(|value| &value[column.kind()])
		};
		let status = held(&self.status)
			.filter(|status| !status.is_null())
			.map(|status| {
				WireOption::deserialize(status)?.xmap(|held| self.status(&held))
			})
			.transpose()?;
		TrackedTask {
			task: self.task(page)?,
			title: held(&self.title)
				.map(PropertyColumn::words)
				.unwrap_or_default(),
			done: status
				.as_ref()
				.and_then(|status| status.done)
				.unwrap_or_default(),
			status,
			// a range begins on the day its task does, and is due by its end
			due: self
				.due
				.column
				.as_ref()
				.and_then(held)
				.and_then(|date| {
					date["end"].as_str().or_else(|| date["start"].as_str())
				})
				.map(PrecisionDate::parse)
				.transpose()?,
			assignees: self
				.people
				.column
				.as_ref()
				.and_then(held)
				.and_then(Json::as_array)
				.into_iter()
				.flatten()
				.map(AssignedPerson::assignee)
				.collect::<Result<_>>()?,
			modified: PageTime::Edited.of(page)?,
			url: page.url.clone(),
		}
		.xok()
	}

	pub fn task(&self, page: &WirePage) -> Result<TaskRef> {
		TaskRef::new(self.board.clone(), TaskId::parse(&page.id)?)
	}
}
