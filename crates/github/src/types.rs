//! What GitHub sends, each field as its
//! [schema](https://docs.github.com/en/rest/issues/issues) has it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A repository, by its owner and its own name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RepositoryName {
	pub owner: SmolStr,
	pub name: SmolStr,
}

impl RepositoryName {
	/// Parse `octocat/Hello-World`, as GitHub writes one, or
	/// `octocat.Hello-World`, as [`Self::board`] does.
	///
	/// A [username](https://docs.github.com/en/admin/managing-iam/iam-configuration-reference/username-considerations-for-external-authentication)
	/// holds no `.`, where the name of a
	/// [repository](https://docs.github.com/en/repositories/creating-and-managing-repositories/creating-a-new-repository)
	/// may, so the first is what parts them.
	pub fn parse(text: &str) -> Result<Self> {
		let fits = |part: &str, others: &str| {
			!part.is_empty()
				&& part.chars().all(|letter| {
					letter.is_ascii_alphanumeric() || others.contains(letter)
				})
		};
		text.split_once('/')
			.or_else(|| text.split_once('.'))
			.filter(|(owner, name)| {
				// the last two would climb out of the path they are written in
				fits(owner, "-_")
					&& fits(name, "-_.")
					&& !matches!(*name, "." | "..")
			})
			.map(|(owner, name)| Self {
				owner: owner.into(),
				name: name.into(),
			})
			.ok_or_else(|| {
				bevyhow!(
					"`{text}` is no repository: write `<owner>/<name>`, or \
					 `<owner>.<name>` as `tasks/boards` lists it"
				)
			})
	}

	pub fn of(board: &TaskBoardId) -> Result<Self> {
		Self::parse(board.as_str())
	}

	/// The id its board goes by, which can hold no `/`.
	pub fn board(&self) -> Result<TaskBoardId> {
		TaskBoardId::parse(&format!("{}.{}", self.owner, self.name))
	}

	/// The path of what is beneath it.
	pub fn path(&self, rest: &str) -> String {
		format!("repos/{}/{}{rest}", self.owner, self.name)
	}

	/// Whether `full_name` is this one's, whose case GitHub does not mind.
	pub fn is_named(&self, full_name: &str) -> bool {
		full_name.eq_ignore_ascii_case(&self.to_string())
	}
}

impl core::fmt::Display for RepositoryName {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		write!(f, "{}/{}", self.owner, self.name)
	}
}

/// An issue or a pull request, by its repository and its number there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssueName {
	pub repository: RepositoryName,
	pub number: u64,
}

impl IssueName {
	pub fn of(task: &TaskRef) -> Result<Self> {
		Self {
			repository: RepositoryName::of(task.board())?,
			number: task.id().as_str().parse().map_err(|_| {
				bevyhow!(
					"`{}` is no issue, which goes by its number",
					task.id()
				)
			})?,
		}
		.xok()
	}

	/// The path of what is beneath it among the issues.
	pub fn path(&self, rest: &str) -> String {
		self.repository
			.path(&format!("/issues/{}{rest}", self.number))
	}

	/// Its path among the pull requests.
	pub fn pull_path(&self) -> String {
		self.repository.path(&format!("/pulls/{}", self.number))
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireUser {
	pub login: SmolStr,
	pub id: u64,
	#[serde(rename = "type")]
	pub kind: SmolStr,
}

impl WireUser {
	pub fn assignee(&self) -> Result<TaskAssignee> {
		TaskAssignee {
			id: AssigneeId::parse(&self.login)?,
			name: self.login.clone(),
			kind: match self.kind.as_str() {
				"User" => AssigneeKind::Person,
				"Bot" => AssigneeKind::Agent,
				"Organization" => AssigneeKind::Team,
				_ => AssigneeKind::Unknown(self.kind.clone()),
			},
		}
		.xok()
	}
}

/// An issue, or a pull request as the issue it also is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireIssue {
	pub number: u64,
	pub title: String,
	pub html_url: String,
	pub state: SmolStr,
	#[serde(default)]
	pub state_reason: Option<SmolStr>,
	#[serde(default)]
	pub assignees: Option<Vec<WireUser>>,
	#[serde(default)]
	pub labels: Option<Vec<WireLabelName>>,
	/// Of a pull request alone.
	#[serde(default)]
	pub pull_request: Option<WirePullLink>,
	#[serde(default)]
	pub issue_field_values: Option<Vec<WireFieldValue>>,
	pub updated_at: SmolStr,
	/// Where asked for as text.
	#[serde(default)]
	pub body_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePullLink {
	#[serde(default)]
	pub merged_at: Option<SmolStr>,
}

/// A label of an issue, which its schema lets be the name alone.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum WireLabelName {
	Name(String),
	Label {
		#[serde(default)]
		name: Option<String>,
	},
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireFieldValue {
	pub issue_field_id: u64,
	#[serde(default)]
	pub issue_field_name: Option<SmolStr>,
	pub data_type: SmolStr,
	#[serde(default)]
	pub value: Option<serde_json::Value>,
}

/// A field of an owner's issues, by
/// [issue fields](https://docs.github.com/en/rest/orgs/issue-fields).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireField {
	pub id: u64,
	pub name: SmolStr,
	pub data_type: SmolStr,
}

/// The field a scene names as when a task is due.
#[derive(Debug, Clone)]
pub(crate) struct DueField {
	pub name: SmolStr,
	/// Where it had to be looked up.
	pub id: Option<u64>,
}

impl WireFieldValue {
	pub fn is_date(&self) -> bool { self.data_type == "date" }

	/// Whether this is the value of `field`, by its name wherever it says one.
	fn is_of(&self, field: &DueField) -> bool {
		self.is_date()
			&& match &self.issue_field_name {
				Some(name) => *name == field.name,
				None => Some(self.issue_field_id) == field.id,
			}
	}
}

impl WireIssue {
	/// An issue of the text media type, `body_text` in it.
	pub const TEXT: &'static str = "application/vnd.github.text+json";

	pub fn is_pull(&self) -> bool { self.pull_request.is_some() }

	/// Whether a date it has does not say of which field.
	pub fn has_unnamed_date(&self) -> bool {
		self.issue_field_values
			.iter()
			.flatten()
			.any(|value| value.is_date() && value.issue_field_name.is_none())
	}

	/// Its value of `field`.
	pub fn value_of(&self, field: &DueField) -> Option<&WireFieldValue> {
		self.issue_field_values
			.iter()
			.flatten()
			.find(|value| value.is_of(field))
	}

	pub fn due(&self, field: &DueField) -> Result<Option<PrecisionDate>> {
		self.value_of(field)
			.and_then(|value| value.value.as_ref()?.as_str())
			.map(PrecisionDate::parse)
			.transpose()
	}

	pub fn updated(&self) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(&self.updated_at)
			.ok_or_else(|| bevyhow!("`{}` is no time", self.updated_at))
	}

	pub fn task(&self, board: &TaskBoardId) -> Result<TaskRef> {
		TaskRef::new(board.clone(), TaskId::parse(&self.number.to_string())?)
	}

	pub fn label_names(&self) -> Vec<String> {
		self.labels
			.iter()
			.flatten()
			.filter_map(|label| match label {
				WireLabelName::Name(name) => Some(name.clone()),
				WireLabelName::Label { name } => name.clone(),
			})
			.collect()
	}

	/// Whether these and nobody else are assigned it, in whatever case their
	/// names were given.
	pub fn is_assigned_to(&self, wanted: &[AssigneeId]) -> bool {
		let held = self
			.assignees
			.iter()
			.flatten()
			.map(|user| user.login.to_lowercase())
			.collect::<HashSet<_>>();
		let wanted = wanted
			.iter()
			.map(|wanted| wanted.as_str().to_lowercase())
			.collect::<HashSet<_>>();
		held == wanted
	}

	pub fn tracked(
		&self,
		board: &TaskBoardId,
		due: Option<&DueField>,
	) -> Result<TrackedTask> {
		let state = IssueState::of(self);
		TrackedTask {
			task: self.task(board)?,
			title: self.title.clone(),
			status: Some(state.status()?),
			done: state.is_done(),
			due: due.map(|field| self.due(field)).transpose()?.flatten(),
			assignees: self
				.assignees
				.iter()
				.flatten()
				.map(WireUser::assignee)
				.collect::<Result<_>>()?,
			modified: self.updated()?,
			url: Url::parse(&self.html_url)?,
		}
		.xok()
	}
}

/// Where an issue or a pull request stands, by its `state` and why it was
/// closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IssueState {
	Open,
	Completed,
	NotPlanned,
	Duplicate,
	/// Of a pull request alone.
	Merged,
	/// With no reason given: a pull request closed unmerged, or an issue closed
	/// before there were reasons.
	Closed,
}

impl IssueState {
	pub const ALL: [Self; 6] = [
		Self::Open,
		Self::Completed,
		Self::NotPlanned,
		Self::Duplicate,
		Self::Merged,
		Self::Closed,
	];

	pub fn of(issue: &WireIssue) -> Self {
		if issue.state == "open" {
			return Self::Open;
		}
		match &issue.pull_request {
			Some(pull) if pull.merged_at.is_some() => return Self::Merged,
			Some(_) => return Self::Closed,
			None => {}
		}
		match issue.state_reason.as_deref() {
			Some("completed") => Self::Completed,
			Some("not_planned") => Self::NotPlanned,
			Some("duplicate") => Self::Duplicate,
			_ => Self::Closed,
		}
	}

	pub fn id(self) -> &'static str {
		match self {
			Self::Open => "open",
			Self::Completed => "completed",
			Self::NotPlanned => "not_planned",
			Self::Duplicate => "duplicate",
			Self::Merged => "merged",
			Self::Closed => "closed",
		}
	}

	fn name(self) -> &'static str {
		match self {
			Self::Open => "Open",
			Self::Completed => "Completed",
			Self::NotPlanned => "Not planned",
			Self::Duplicate => "Duplicate",
			Self::Merged => "Merged",
			Self::Closed => "Closed",
		}
	}

	pub fn is_done(self) -> bool { self != Self::Open }

	pub fn status(self) -> Result<TaskStatus> {
		TaskStatus {
			id: TaskStatusId::parse(self.id())?,
			name: self.name().into(),
			done: Some(self.is_done()),
		}
		.xok()
	}

	/// Those a new issue can be put in.
	pub const OF_NEW: [Self; 3] =
		[Self::Open, Self::Completed, Self::NotPlanned];

	/// Those it can go straight to from here.
	///
	/// The reason is "Ignored unless `state` is changed"
	/// ([update an issue](https://docs.github.com/en/rest/issues/issues#update-an-issue)),
	/// so one closed is opened first, and to call it a duplicate takes the
	/// issue it repeats, which a status does not say.
	pub fn reachable(self, is_pull: bool) -> &'static [Self] {
		match (self, is_pull) {
			(Self::Open, true) => &[Self::Closed],
			(Self::Open, false) => &[Self::Completed, Self::NotPlanned],
			(Self::Merged, _) => &[],
			_ => &[Self::Open],
		}
	}

	/// The state `wanted` names, where it is among `reachable`.
	pub fn choose(wanted: &TaskStatusId, reachable: &[Self]) -> Result<Self> {
		match reachable.iter().find(|state| state.id() == wanted.as_str()) {
			Some(state) => state.xok(),
			None => Err(TaskError::StatusUnreachable {
				wanted: wanted.clone(),
				reachable: reachable
					.iter()
					.map(|state| state.status())
					.collect::<Result<_>>()?,
			}
			.into()),
		}
		.map(|state| *state)
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRepository {
	pub full_name: String,
	pub owner: WireUser,
	pub description: Option<String>,
	pub html_url: String,
	pub default_branch: SmolStr,
	pub private: bool,
	pub archived: bool,
	pub has_issues: bool,
	pub stargazers_count: u64,
	pub open_issues_count: u64,
}

impl WireRepository {
	pub fn board(&self) -> Result<TaskBoard> {
		TaskBoard {
			id: RepositoryName::parse(&self.full_name)?.board()?,
			name: self.full_name.clone(),
		}
		.xok()
	}

	pub fn read(self) -> Result<GithubRepository> {
		GithubRepository {
			board: RepositoryName::parse(&self.full_name)?.board()?,
			name: self.full_name,
			description: self.description,
			default_branch: self.default_branch,
			is_private: self.private,
			is_archived: self.archived,
			has_issues: self.has_issues,
			stars: self.stargazers_count,
			open_issues: self.open_issues_count,
			url: Url::parse(&self.html_url)?,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn parts_a_repository_at_its_first_dot() {
		let name = RepositoryName::parse("octocat/hello.world.rs").unwrap();
		let board = name.board().unwrap();
		board.as_str().xpect_eq("octocat.hello.world.rs");
		RepositoryName::of(&board).unwrap().xpect_eq(name.clone());
		name.path("/issues")
			.xpect_eq("repos/octocat/hello.world.rs/issues");
		// a managed user's
		RepositoryName::parse("mona_corp.garden").xpect_ok();
		for wrong in [
			"octocat",
			"octocat/",
			"octocat/..",
			"octocat...",
			"octocat/a/b",
			"octocat/a b",
			"../garden",
			"octo?cat/garden",
		] {
			RepositoryName::parse(wrong).xpect_err();
		}
	}

	fn issue(value: serde_json::Value) -> WireIssue {
		let mut issue = serde_json::json!({
			"number": 1347,
			"title": "Found a bug",
			"html_url": "https://github.com/octocat/Hello-World/issues/1347",
			"updated_at": "2011-04-22T13:33:48Z",
		});
		for (key, value) in value.as_object().unwrap() {
			issue[key] = value.clone();
		}
		serde_json::from_value(issue).unwrap()
	}

	#[beet::test]
	fn reads_where_one_stands() {
		let merged = "2011-01-26T19:01:12Z";
		for (value, state) in [
			(serde_json::json!({ "state": "open" }), IssueState::Open),
			(
				serde_json::json!({
					"state": "open", "state_reason": "reopened",
				}),
				IssueState::Open,
			),
			(
				serde_json::json!({
					"state": "closed", "state_reason": "completed",
				}),
				IssueState::Completed,
			),
			(
				serde_json::json!({
					"state": "closed", "state_reason": "not_planned",
				}),
				IssueState::NotPlanned,
			),
			(
				serde_json::json!({
					"state": "closed", "state_reason": "duplicate",
				}),
				IssueState::Duplicate,
			),
			(
				serde_json::json!({ "state": "closed", "state_reason": null }),
				IssueState::Closed,
			),
			(
				serde_json::json!({
					"state": "closed", "state_reason": "wandered off",
				}),
				IssueState::Closed,
			),
			(
				serde_json::json!({
					"state": "closed", "pull_request": { "merged_at": merged },
				}),
				IssueState::Merged,
			),
			(
				serde_json::json!({
					"state": "closed", "pull_request": { "merged_at": null },
				}),
				IssueState::Closed,
			),
		] {
			IssueState::of(&issue(value)).xpect_eq(state);
		}
	}

	/// A login is shown in the case its user chose, and found in any.
	#[beet::test]
	fn knows_a_login_in_any_case() {
		let assigned = issue(serde_json::json!({
			"state": "open",
			"assignees": [{ "login": "MonaLisa", "id": 4, "type": "User" }],
		}));
		let wanted = |login: &str| [AssigneeId::parse(login).unwrap()];
		assigned.is_assigned_to(&wanted("monalisa")).xpect_true();
		assigned.is_assigned_to(&wanted("MONALISA")).xpect_true();
		assigned.is_assigned_to(&wanted("hubot")).xpect_false();
		assigned.is_assigned_to(&[]).xpect_false();
	}

	/// A date goes by its field's name, and by the id looked up where it does
	/// not say one.
	#[beet::test]
	fn reads_a_day_by_its_field() {
		let value = |id: u64, name: Option<&str>, date: &str| {
			let mut value = serde_json::json!({
				"issue_field_id": id, "node_id": "", "data_type": "date",
				"value": date,
			});
			if let Some(name) = name {
				value["issue_field_name"] = name.into();
			}
			value
		};
		let field = |id| DueField {
			name: "Target date".into(),
			id,
		};
		let named = issue(serde_json::json!({
			"state": "open",
			"issue_field_values": [
				value(1, Some("Start date"), "2026-07-01"),
				value(2, Some("Target date"), "2026-07-09"),
			],
		}));
		named.has_unnamed_date().xpect_false();
		named
			.due(&field(None))
			.unwrap()
			.xpect_eq(PrecisionDate::parse("2026-07-09").ok());
		let unnamed = issue(serde_json::json!({
			"state": "open",
			"issue_field_values": [value(2, None, "2026-07-09")],
		}));
		unnamed.has_unnamed_date().xpect_true();
		unnamed.due(&field(Some(1))).unwrap().xpect_none();
		unnamed.due(&field(Some(2))).unwrap().xpect_some();
	}
}
