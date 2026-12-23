//! What Jira answers, by its
//! [schema](https://developer.atlassian.com/cloud/jira/platform/swagger-v3.v3.json).
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What is refused before it is asked for, since each goes in an address or a
/// search.
pub(crate) struct JiraId;

impl JiraId {
	/// `id` as it is, where it is a project's.
	///
	/// # Errors
	/// Errors for anything else, a project's key among it, which may change
	/// hands.
	pub fn project(id: &str) -> Result<&str> {
		match Self::is_number(id) {
			true => id.xok(),
			false => bevybail!(
				"`{id}` is no id of a project at Jira, which is digits: \
				 `tasks/boards` lists them"
			),
		}
	}

	/// `id` as it is, where it is an issue's or the key people call it by, ie
	/// `ABC-123`.
	pub fn issue(id: &str) -> Result<&str> {
		let is_key = id.split_once('-').is_some_and(|(project, number)| {
			!project.is_empty()
				&& project
					.bytes()
					.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
				&& Self::is_number(number)
		});
		match is_key || Self::is_number(id) {
			true => id.xok(),
			false => bevybail!(
				"`{id}` is no id of an issue at Jira, ie `10001`, nor its key, \
				 ie `ABC-123`"
			),
		}
	}

	/// `id` as it is, where it is a user's, `-1` being whoever the project
	/// assigns by default.
	pub fn user(id: &str) -> Result<&str> {
		match id.is_empty() || id.starts_with('-') {
			true => bevybail!("`{id}` is no id of a user at Jira"),
			false => id.xok(),
		}
	}

	fn is_number(id: &str) -> bool {
		!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
	}
}

/// A page of projects, by its
/// [pagination](https://developer.atlassian.com/cloud/jira/platform/rest/v3/intro/#pagination).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProjects {
	pub values: Vec<WireNamed>,
	pub is_last: bool,
}

/// A project or a type of issue, by its name.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub id: SmolStr,
	pub name: SmolStr,
}

/// A page of a search, whose order the token keeps.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", bound = "T: DeserializeOwned")]
pub(crate) struct WireFound<T> {
	pub issues: Vec<T>,
	#[serde(default)]
	pub next_page_token: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireUser {
	pub account_id: SmolStr,
	#[serde(default)]
	pub display_name: SmolStr,
	#[serde(default)]
	pub account_type: SmolStr,
}

impl WireUser {
	pub fn assignee(&self) -> Result<TaskAssignee> {
		TaskAssignee {
			id: AssigneeId::parse(&self.account_id)?,
			name: match self.display_name.is_empty() {
				false => self.display_name.clone(),
				true => self.account_id.clone(),
			},
			kind: match self.account_type.as_str() {
				"app" => AssigneeKind::Agent,
				"unknown" => AssigneeKind::Unknown("unknown".into()),
				// a customer of a service desk is a person as well
				_ => AssigneeKind::Person,
			},
		}
		.xok()
	}
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireStatus {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	pub status_category: Option<WireCategory>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct WireCategory {
	pub key: SmolStr,
}

impl WireStatus {
	/// Whether an issue here is done, by the category each status is of, whose
	/// [key](https://developer.atlassian.com/platform/teamwork-graph/api-reference/object-types/JiraWorkItemStatus/)
	/// is one of `new`, `indeterminate` and `done` in any language.
	pub fn is_done(&self) -> bool {
		self.status_category
			.as_ref()
			.is_some_and(|category| category.key == "done")
	}

	pub fn status(&self) -> Result<TaskStatus> {
		TaskStatus {
			id: TaskStatusId::parse(&self.id)?,
			name: self.name.clone(),
			done: Some(self.is_done()),
		}
		.xok()
	}

	/// Each of `statuses` once, those that are open first.
	pub fn listed<'a>(
		statuses: impl IntoIterator<Item = &'a WireStatus>,
	) -> Result<Vec<TaskStatus>> {
		let mut listed = Vec::<TaskStatus>::new();
		for status in statuses {
			let status = status.status()?;
			if !listed.iter().any(|held| held.id == status.id) {
				listed.push(status);
			}
		}
		listed.sort_by_key(|status| status.done);
		listed.xok()
	}
}

/// A type of issue with the statuses its workflow has.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTypeStatuses {
	pub id: SmolStr,
	pub statuses: Vec<WireStatus>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTransitions {
	pub transitions: Vec<WireTransition>,
}

/// One way out of the status an issue has.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTransition {
	pub id: SmolStr,
	pub to: WireStatus,
	/// Those of its screen, answered where they are asked for.
	#[serde(default)]
	pub fields: BTreeMap<SmolStr, WireField>,
}

impl WireTransition {
	/// The names of the fields it cannot be taken without.
	pub fn needs(&self) -> Vec<SmolStr> {
		self.fields
			.values()
			.filter(|field| field.is_needed())
			.map(|field| field.name.clone())
			.collect()
	}
}

/// What a screen says of a field.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireField {
	pub key: SmolStr,
	pub name: SmolStr,
	pub required: bool,
	#[serde(default)]
	pub has_default_value: bool,
}

impl WireField {
	pub fn is_needed(&self) -> bool { self.required && !self.has_default_value }
}

/// The types of issue that can be made in a project.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueTypes {
	pub issue_types: Vec<WireIssueType>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueType {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	pub subtask: bool,
	/// Above zero for what holds other issues, ie an epic.
	#[serde(default)]
	pub hierarchy_level: i32,
}

/// The fields an issue of one type can be made with.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCreateFields {
	pub fields: Vec<WireField>,
}

/// What a create answers, which is no more than how to find it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCreated {
	pub id: SmolStr,
	pub key: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireIssue {
	pub id: SmolStr,
	pub key: SmolStr,
	pub fields: WireIssueFields,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireIssueFields {
	pub summary: String,
	pub status: WireStatus,
	pub updated: SmolStr,
	pub project: WireNamed,
	pub issuetype: WireNamed,
	#[serde(default)]
	pub duedate: Option<SmolStr>,
	#[serde(default)]
	pub assignee: Option<WireUser>,
	/// Answered where it is asked for.
	#[serde(default)]
	pub description: Json,
}

impl WireIssue {
	/// The fields asked for, the id and the key coming with each.
	pub const FIELDS: [&'static str; 7] = [
		"summary",
		"status",
		"updated",
		"project",
		"issuetype",
		"duedate",
		"assignee",
	];

	/// The issue as a task of its project, `site` being the address people
	/// open it at.
	pub fn tracked(&self, site: &str) -> Result<TrackedTask> {
		let fields = &self.fields;
		TrackedTask {
			task: TaskRef::new(
				TaskBoardId::parse(&fields.project.id)?,
				TaskId::parse(&self.id)?,
			)?,
			title: fields.summary.clone(),
			status: Some(fields.status.status()?),
			done: fields.status.is_done(),
			due: fields
				.duedate
				.as_ref()
				.map(|day| PrecisionDate::parse(day))
				.transpose()?,
			assignees: fields
				.assignee
				.iter()
				.map(WireUser::assignee)
				.collect::<Result<_>>()?,
			modified: WireTime::read(&fields.updated)?,
			url: Url::parse(format!("{site}/browse/{}", self.key))?,
		}
		.xok()
	}
}

/// An issue asked only when it changed.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireChanged {
	pub id: SmolStr,
	pub fields: WireUpdated,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireUpdated {
	pub updated: SmolStr,
}

/// A time as Jira writes one, ie `2021-01-17T12:34:00.000+0000`, in the zone
/// of whoever asks.
pub(crate) struct WireTime;

impl WireTime {
	pub fn read(text: &str) -> Result<Timestamp> {
		// an offset is written without its colon
		let split = text.len().saturating_sub(2);
		let spelled = match text.get(split.saturating_sub(3)..split) {
			Some(offset) if offset.starts_with(['+', '-']) => {
				format!("{}:{}", &text[..split], &text[split..])
			}
			_ => text.into(),
		};
		Timestamp::parse_rfc3339(&spelled)
			.ok_or_else(|| bevyhow!("a time of Jira's reads as none"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_time() {
		let read =
			|text| WireTime::read(text).map(|time| time.format_iso8601());
		read("2021-01-17T12:34:00.000+0000")
			.unwrap()
			.xpect_eq("2021-01-17T12:34:00.000Z");
		read("2021-01-17T12:34:00.500+1000")
			.unwrap()
			.xpect_eq("2021-01-17T02:34:00.500Z");
		read("2021-01-17T12:34:00.000-0330")
			.unwrap()
			.xpect_eq("2021-01-17T16:04:00.000Z");
		read("2021-01-17T12:34:00.000Z")
			.unwrap()
			.xpect_eq("2021-01-17T12:34:00.000Z");
		read("").xpect_err();
		read("yesterday").xpect_err();
	}

	/// Only what cannot be read as part of a search or an address is let by.
	#[beet::test]
	fn checks_an_id() {
		JiraId::project("10000").xpect_ok();
		JiraId::issue("10001").xpect_ok();
		JiraId::issue("ABC_2-123").xpect_ok();
		for id in ["", "ABC", "1 OR project = 2", "../1", "-1"] {
			JiraId::project(id).xpect_err();
			JiraId::issue(id).xpect_err();
		}
		JiraId::user("557058:f58131cb").xpect_ok();
		JiraId::user("-1").xpect_err();
	}
}
