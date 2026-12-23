//! [`BoardColumns`], which columns of a board hold what a task is.
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The columns a tag names, by title or id, each the board's first of its kind
/// where `None`.
#[derive(Debug, Default, Clone)]
pub(crate) struct ColumnPicks {
	pub status: Option<SmolStr>,
	pub people: Option<SmolStr>,
	pub due: Option<SmolStr>,
}

/// The columns of a board a task is read from and written to, `None` where it
/// has none of a kind.
#[derive(Debug, Clone)]
pub(crate) struct BoardColumns {
	board: TaskBoardId,
	status: Option<SmolStr>,
	people: Option<SmolStr>,
	due: Option<SmolStr>,
	/// Of the status column, in its order.
	labels: Vec<WireLabel>,
}

impl BoardColumns {
	/// # Errors
	/// Errors where a column is named that the board has not got.
	pub fn new(board: &WireBoard, picks: &ColumnPicks) -> Result<Self> {
		let status = Self::pick(board, "status", &picks.status)?;
		let labels = status
			.and_then(|column| column.settings.as_ref())
			.map(|settings| settings.0["labels"].clone())
			.filter(|labels| !labels.is_null())
			.map(serde_json::from_value::<Vec<WireLabel>>)
			.transpose()?
			.unwrap_or_default()
			.xtap(|labels| labels.sort_by_key(|label| label.index));
		let id = |column: Option<&WireColumn>| {
			column.map(|column| column.id.clone())
		};
		Self {
			board: TaskBoardId::parse(&board.id)?,
			status: id(status),
			people: id(Self::pick(board, "people", &picks.people)?),
			due: id(Self::pick(board, "date", &picks.due)?),
			labels,
		}
		.xok()
	}

	fn pick<'a>(
		board: &'a WireBoard,
		kind: &str,
		named: &Option<SmolStr>,
	) -> Result<Option<&'a WireColumn>> {
		let mut columns = board
			.columns
			.iter()
			.filter(|column| column.kind == kind && !column.archived);
		let Some(named) = named else {
			return columns.next().xok();
		};
		columns
			.find(|column| column.id == *named || column.title == *named)
			.map(Some)
			.ok_or_else(|| {
				bevyhow!(
					"the board `{}` has no {kind} column titled `{named}`",
					board.id
				)
			})
	}

	/// The id of a column that is needed.
	fn needed<'a>(
		&self,
		kind: &str,
		column: &'a Option<SmolStr>,
	) -> Result<&'a SmolStr> {
		column.as_ref().ok_or_else(|| {
			bevyhow!(
				"the board `{}` has no {kind} column to keep it in",
				self.board
			)
		})
	}

	/// Every label a task may be given.
	pub fn statuses(&self) -> Result<Vec<TaskStatus>> {
		self.labels
			.iter()
			// the one with no words is what no label looks like
			.filter(|label| !label.is_deactivated && !label.label.is_empty())
			.map(|label| {
				TaskStatus {
					id: TaskStatusId::parse(&label.id.to_string())?,
					name: label.label.clone(),
					done: Some(label.is_done),
				}
				.xok()
			})
			.collect()
	}

	/// What leaves out a task that is done, `None` where none could be.
	pub fn open_rule(&self) -> Option<Value> {
		let done = self
			.labels
			.iter()
			.filter(|label| label.is_done)
			.map(|label| Value::from(label.id))
			.collect::<Vec<_>>();
		let column = self.status.as_ref().filter(|_| !done.is_empty())?;
		value!({
			"column_id": column.clone(),
			"operator": "not_any_of",
			"compare_value": (Value::List(done)),
		})
		.xsome()
	}

	// ---- written, each the id of a column and its value ----

	/// # Errors
	/// Errors where the board has no such label.
	pub fn write_status(
		&self,
		wanted: &TaskStatusId,
	) -> Result<(SmolStr, Json)> {
		let column = self.needed("status", &self.status)?;
		let reachable = self.statuses()?;
		if !reachable.iter().any(|status| status.id == *wanted) {
			return Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable,
			}
			.into());
		}
		// what a value calls an index is the label's id
		let index = wanted.as_str().parse::<i64>()?;
		(column.clone(), json!({ "index": index })).xok()
	}

	/// The label that says a task is `done` or is not.
	///
	/// # Errors
	/// Errors where several do.
	pub fn write_done(&self, done: bool) -> Result<(SmolStr, Json)> {
		let mut choices = self.statuses()?;
		choices.retain(|status| status.done == Some(done));
		match choices.as_slice() {
			[only] => self.write_status(&only.id),
			[] if done => bevybail!(
				"no label of the board `{}` says that a task is done",
				self.board
			),
			// one with no label is open
			[] => {
				(self.needed("status", &self.status)?.clone(), Json::Null).xok()
			}
			_ => Err(TaskError::AmbiguousStatus { choices }.into()),
		}
	}

	/// # Errors
	/// Errors for a month or a year, which no task is due in.
	pub fn write_due(
		&self,
		due: Option<PrecisionDate>,
	) -> Result<(SmolStr, Json)> {
		let value = match due {
			None => Json::Null,
			Some(PrecisionDate::YearMonthDay(day)) => {
				json!({ "date": day.to_string() })
			}
			Some(PrecisionDate::YearMonthDayTime(time)) => {
				let time = time.format_iso8601_secs();
				let (day, time) = time
					.trim_end_matches('Z')
					.split_once('T')
					.ok_or_else(|| bevyhow!("`{time}` is no time"))?;
				json!({ "date": day, "time": time })
			}
			Some(due) => {
				bevybail!("a task is due on a day or at a time, not in {due}")
			}
		};
		(self.needed("date", &self.due)?.clone(), value).xok()
	}

	pub fn write_assignees(
		&self,
		assignees: &[AssigneeId],
	) -> Result<(SmolStr, Json)> {
		let people = assignees
			.iter()
			.map(|assignee| {
				let person = WirePerson::parse(assignee)?;
				json!({
					"id": person.id.parse::<u64>()?,
					"kind": person.kind(),
				})
				.xok()
			})
			.collect::<Result<Vec<_>>>()?;
		let value = match people.is_empty() {
			true => Json::Null,
			false => json!({ "personsAndTeams": people }),
		};
		(self.needed("people", &self.people)?.clone(), value).xok()
	}

	// ---- read ----

	/// Whoever `item` is assigned to.
	pub fn people_of<'a>(&self, item: &'a WireItem) -> &'a [WirePerson] {
		Self::value(&self.people, item)
			.and_then(|value| value.persons_and_teams.as_deref())
			.unwrap_or_default()
	}

	fn value<'a>(
		column: &Option<SmolStr>,
		item: &'a WireItem,
	) -> Option<&'a WireValue> {
		let column = column.as_ref()?;
		item.column_values.iter().find(|value| value.id == *column)
	}

	/// The task `item` is, `name` telling what somebody is called.
	pub fn tracked(
		&self,
		item: &WireItem,
		name: impl Fn(&WirePerson) -> SmolStr,
	) -> Result<TrackedTask> {
		let status = match Self::value(&self.status, item) {
			Some(WireValue {
				index: Some(index),
				label: Some(label),
				is_done,
				..
			}) if !label.is_empty() => TaskStatus {
				id: TaskStatusId::parse(&index.to_string())?,
				name: label.clone(),
				done: Some(is_done.unwrap_or_default()),
			}
			.xsome(),
			_ => None,
		};
		TrackedTask {
			task: TaskRef::new(self.board.clone(), TaskId::parse(&item.id)?)?,
			title: item.name.clone(),
			done: status
				.as_ref()
				.and_then(|status| status.done)
				.unwrap_or_default(),
			status,
			due: Self::value(&self.due, item)
				.and_then(|value| value.value.as_ref())
				.map(|value| Self::read_due(&value.0))
				.transpose()?
				.flatten(),
			assignees: self
				.people_of(item)
				.iter()
				.map(|person| person.assignee(name(person)))
				.collect::<Result<_>>()?,
			modified: WireTime::read(&item.updated_at)?,
			url: item.url.clone(),
		}
		.xok()
	}

	/// The raw value of a
	/// [date column](https://developer.monday.com/api-reference/reference/date),
	/// in UTC where the fields beside it are in the user's own zone.
	fn read_due(value: &Json) -> Result<Option<PrecisionDate>> {
		let field =
			|key: &str| value[key].as_str().filter(|text| !text.is_empty());
		match (field("date"), field("time")) {
			(None, _) => None,
			(Some(day), None) => PrecisionDate::parse(day)?.xsome(),
			(Some(day), Some(time)) => {
				PrecisionDate::parse(&format!("{day}T{time}Z"))?.xsome()
			}
		}
		.xok()
	}
}
