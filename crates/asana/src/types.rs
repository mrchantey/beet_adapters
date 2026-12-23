//! What Asana answers, by its
//! [schema](https://raw.githubusercontent.com/Asana/openapi/master/defs/asana_oas.yaml).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The ids of everything at Asana, which it calls a gid.
pub(crate) struct AsanaId;

impl AsanaId {
	/// `id` as it is, where it is one.
	///
	/// # Errors
	/// Errors for anything else, ie `external:1` or an address, by which Asana
	/// would answer for something under another name.
	pub fn check<'a>(what: &str, id: &'a str) -> Result<&'a str> {
		let is_id =
			!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
		match is_id {
			true => id.xok(),
			false => {
				bevybail!(
					"`{id}` is no id of a {what} at Asana, which is digits"
				)
			}
		}
	}
}

/// What every reply holds its answer in.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireData<T> {
	pub data: T,
}

/// A page, by [pagination](https://developers.asana.com/docs/pagination).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePage<T> {
	pub data: Vec<T>,
	#[serde(default)]
	pub next_page: Option<WireNext>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNext {
	pub offset: SmolStr,
}

/// Anything with a name, ie a user, a section or a workspace.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub gid: SmolStr,
	#[serde(default)]
	pub name: SmolStr,
}

impl WireNamed {
	/// A section as the status it stands for.
	pub fn status(&self) -> Result<TaskStatus> {
		TaskStatus {
			id: TaskStatusId::parse(&self.gid)?,
			name: self.name.clone(),
			// a task says so itself
			done: None,
		}
		.xok()
	}

	/// A user as one a task is assigned to.
	pub fn assignee(&self) -> Result<TaskAssignee> {
		TaskAssignee {
			id: AssigneeId::parse(&self.gid)?,
			name: match self.name.is_empty() {
				false => self.name.clone(),
				// one whom the token may not see
				true => self.gid.clone(),
			},
			kind: AssigneeKind::Person,
		}
		.xok()
	}
}

/// Something named by its id alone.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRef {
	pub gid: SmolStr,
	#[serde(default)]
	pub resource_type: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireProject {
	pub workspace: WireRef,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTask {
	pub gid: SmolStr,
	pub name: String,
	pub completed: bool,
	#[serde(default)]
	pub due_on: Option<SmolStr>,
	#[serde(default)]
	pub due_at: Option<SmolStr>,
	pub modified_at: SmolStr,
	pub permalink_url: Url,
	#[serde(default)]
	pub assignee: Option<WireNamed>,
	#[serde(default)]
	pub memberships: Vec<WireMembership>,
	/// Answered where it is asked for.
	#[serde(default)]
	pub notes: String,
}

/// A project a task is in, and where in it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMembership {
	#[serde(default)]
	pub project: Option<WireRef>,
	#[serde(default)]
	pub section: Option<WireNamed>,
}

impl WireTask {
	/// The fields asked for, the id coming with each.
	pub const FIELDS: &'static str = "name,completed,due_on,due_at,modified_at,\
		permalink_url,assignee.name,memberships.project,\
		memberships.section.name";

	/// Where in `board` it is, `None` where it is not in it.
	pub fn membership(&self, board: &str) -> Option<&WireMembership> {
		self.memberships.iter().find(|membership| {
			membership
				.project
				.as_ref()
				.is_some_and(|project| project.gid == board)
		})
	}

	/// The task as `board` has it.
	pub fn tracked(&self, board: &TaskBoardId) -> Result<TrackedTask> {
		TrackedTask {
			task: TaskRef::new(board.clone(), TaskId::parse(&self.gid)?)?,
			title: self.name.clone(),
			status: self
				.membership(board.as_str())
				.and_then(|membership| membership.section.as_ref())
				.map(WireNamed::status)
				.transpose()?,
			done: self.completed,
			// a time has its day beside it
			due: match (&self.due_at, &self.due_on) {
				(Some(time), _) => {
					PrecisionDate::YearMonthDayTime(WireTime::read(time)?)
						.xsome()
				}
				(None, Some(day)) => PrecisionDate::parse(day)?.xsome(),
				(None, None) => None,
			},
			assignees: self
				.assignee
				.iter()
				.map(WireNamed::assignee)
				.collect::<Result<_>>()?,
			modified: WireTime::read(&self.modified_at)?,
			url: self.permalink_url.clone(),
		}
		.xok()
	}
}

/// A time as Asana writes one, ie `2019-09-15T02:06:58.147Z`.
pub(crate) struct WireTime;

impl WireTime {
	pub fn read(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("a time of Asana's reads as none"))
	}
}

/// What `/events` answers, `data` left out where the token was no good.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvents {
	#[serde(default)]
	pub data: Option<Vec<serde_json::Value>>,
	pub sync: SmolStr,
	#[serde(default)]
	pub has_more: bool,
}

/// One [event](https://developers.asana.com/reference/events).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvent {
	pub resource: WireRef,
	pub action: SmolStr,
	#[serde(default)]
	pub parent: Option<WireRef>,
	pub created_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireWebhook {
	pub gid: SmolStr,
	pub target: String,
}
