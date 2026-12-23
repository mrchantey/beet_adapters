//! What monday answers, by its
//! [API reference](https://developer.monday.com/api-reference/reference/about-the-api-reference).
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The ids of everything at monday.
pub(crate) struct MondayId;

impl MondayId {
	/// `id` as it is, where it is one.
	///
	/// # Errors
	/// Errors for anything else, which would otherwise be a call of the few a
	/// day spent on a refusal.
	pub fn check<'a>(what: &str, id: &'a str) -> Result<&'a str> {
		let is_id =
			!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
		match is_id {
			true => id.xok(),
			false => {
				bevybail!(
					"`{id}` is no id of a {what} at monday, which is digits"
				)
			}
		}
	}
}

/// A `JSON` of monday's, which is a string of it in most places and the value
/// itself in others.
#[derive(Debug, Clone, Default)]
pub(crate) struct WireJson(pub Json);

impl<'de> Deserialize<'de> for WireJson {
	fn deserialize<D: serde::Deserializer<'de>>(
		deserializer: D,
	) -> Result<Self, D::Error> {
		match Json::deserialize(deserializer)? {
			Json::String(text) => serde_json::from_str(&text)
				.map_err(<D::Error as serde::de::Error>::custom)?,
			value => value,
		}
		.xmap(Self)
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMe {
	pub me: WireNamed,
}

/// Anything with a name, ie a user or a team.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub id: SmolStr,
	pub name: SmolStr,
	/// Of a user asked for it, ie `member`.
	#[serde(default)]
	pub kind: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRef {
	pub id: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBoards {
	pub boards: Vec<WireBoard>,
}

/// A [board](https://developer.monday.com/api-reference/reference/boards).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBoard {
	pub id: SmolStr,
	pub name: String,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	#[serde(default)]
	pub hierarchy_type: Option<SmolStr>,
	#[serde(default)]
	pub columns: Vec<WireColumn>,
	/// Answered where its items are asked for.
	#[serde(default)]
	pub items_page: Option<WirePage<WireItem>>,
}

impl WireBoard {
	/// Whether its items are tasks, a document being a board as well.
	pub fn is_tasks(&self) -> bool { self.kind == "board" }

	/// Whether an item's values are worked out from those within it, which
	/// [no write of them changes](https://developer.monday.com/api-reference/docs/working-with-multi-level-boards).
	pub fn is_multi_level(&self) -> bool {
		self.hierarchy_type.as_deref() == Some("multi_level")
	}
}

/// A [column](https://developer.monday.com/api-reference/reference/columns).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireColumn {
	pub id: SmolStr,
	pub title: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	#[serde(default)]
	pub archived: bool,
	#[serde(default)]
	pub settings: Option<WireJson>,
}

/// One label of a
/// [status column](https://developer.monday.com/api-reference/reference/status).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireLabel {
	/// What a value names it by, which monday calls its index there.
	pub id: i64,
	#[serde(default)]
	pub label: SmolStr,
	/// Its place among the others.
	#[serde(default)]
	pub index: i64,
	#[serde(default)]
	pub is_deactivated: bool,
	#[serde(default)]
	pub is_done: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WirePage<T> {
	#[serde(default = "Option::default")]
	pub cursor: Option<SmolStr>,
	pub items: Vec<T>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMoreTasks {
	pub boards: Vec<WireBoard>,
	pub next_items_page: WirePage<WireItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireFoundTask {
	pub boards: Vec<WireBoard>,
	pub items: Vec<WireItem>,
}

/// What a write of a task answers.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireWritten {
	pub task: Option<WireItem>,
}

/// An [item](https://developer.monday.com/api-reference/reference/items).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireItem {
	pub id: SmolStr,
	pub name: String,
	pub state: SmolStr,
	pub updated_at: SmolStr,
	pub url: Url,
	pub board: WireRef,
	pub column_values: Vec<WireValue>,
}

/// What an item holds of one column, the fields but `id` and `value` answered
/// by the kind of column that has them.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireValue {
	pub id: SmolStr,
	#[serde(default)]
	pub value: Option<WireJson>,
	#[serde(default)]
	pub index: Option<i64>,
	#[serde(default)]
	pub label: Option<SmolStr>,
	#[serde(default)]
	pub is_done: Option<bool>,
	#[serde(default)]
	pub persons_and_teams: Option<Vec<WirePerson>>,
}

/// Somebody a
/// [people column](https://developer.monday.com/api-reference/reference/people)
/// holds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct WirePerson {
	pub id: SmolStr,
	#[serde(default)]
	pub kind: Option<SmolStr>,
}

impl WirePerson {
	const TEAM: &str = "team";
	const AGENT: &str = "agent";
	const PERSON: &str = "person";

	/// `person`, where nothing says otherwise.
	pub fn kind(&self) -> &str { self.kind.as_deref().unwrap_or(Self::PERSON) }

	pub fn is_team(&self) -> bool { self.kind() == Self::TEAM }

	/// One of the users an account lists.
	pub fn user(user: &WireNamed) -> Self {
		let is_agent = user
			.kind
			.as_ref()
			.is_some_and(|kind| kind.starts_with(Self::AGENT));
		Self {
			id: user.id.clone(),
			kind: is_agent.then(|| Self::AGENT.into()),
		}
	}

	pub fn team(team: &WireNamed) -> Self {
		Self {
			id: team.id.clone(),
			kind: Some(Self::TEAM.into()),
		}
	}

	/// Who `id` names, as [`assignee`](Self::assignee) wrote it.
	pub fn parse(id: &AssigneeId) -> Result<Self> {
		let (kind, id) = match id.as_str().split_once('-') {
			Some((kind @ (Self::TEAM | Self::AGENT), id)) => (Some(kind), id),
			_ => (None, id.as_str()),
		};
		Self {
			id: MondayId::check("person", id)?.into(),
			kind: kind.map(SmolStr::new),
		}
		.xok()
	}

	/// As one a task is assigned to: a person by their id, and a team or an
	/// agent as `team-331`, since a write names its kind and a team may have
	/// the id of a person.
	pub fn assignee(&self, name: SmolStr) -> Result<TaskAssignee> {
		let (id, kind) = match self.kind() {
			Self::PERSON => (self.id.clone(), AssigneeKind::Person),
			kind => (format!("{kind}-{}", self.id).into(), match kind {
				Self::TEAM => AssigneeKind::Team,
				Self::AGENT => AssigneeKind::Agent,
				kind => AssigneeKind::Unknown(kind.into()),
			}),
		};
		TaskAssignee {
			id: AssigneeId::parse(&id)?,
			name,
			kind,
		}
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireUsers {
	pub users: Vec<WireNamed>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTeams {
	pub teams: Vec<WireNamed>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNames {
	#[serde(default)]
	pub users: Vec<WireNamed>,
	#[serde(default)]
	pub teams: Vec<WireNamed>,
}

/// An item, by no more than when it changed.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireChanged {
	pub id: SmolStr,
	pub updated_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireChangedBoards {
	pub boards: Vec<WireChangedBoard>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireChangedBoard {
	pub groups: Vec<WireChangedGroup>,
}

/// A [group](https://developer.monday.com/api-reference/reference/groups).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireChangedGroup {
	pub items_page: WirePage<WireChanged>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMoreChanged {
	pub next_items_page: WirePage<WireChanged>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDescribedItems {
	pub items: Vec<WireDescribed>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDescribed {
	pub board: WireRef,
	/// `None` where nothing was ever written.
	#[serde(default)]
	pub description: Option<WireDescription>,
}

/// An item's description, a document of
/// [blocks](https://developer.monday.com/api-reference/reference/blocks).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDescription {
	#[serde(default)]
	pub blocks: Vec<Option<WireBlock>>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBlock {
	#[serde(default)]
	pub content: Option<WireJson>,
}

impl WireDescription {
	/// Its text, a line for each block that has any.
	pub fn text(&self) -> String {
		self.blocks
			.iter()
			.flatten()
			.filter_map(|block| block.content.as_ref())
			.filter_map(|content| content.0["deltaFormat"].as_array())
			.map(|pieces| {
				pieces
					.iter()
					// what is no text is an image or a mention
					.filter_map(|piece| piece["insert"].as_str())
					.collect::<String>()
					.trim_end_matches('\n')
					.to_string()
			})
			.collect::<Vec<_>>()
			.join("\n")
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDescribeAnswer {
	pub set_item_description_content: WireDescribeOutcome,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireDescribeOutcome {
	pub success: bool,
	#[serde(default)]
	pub error: Option<String>,
}

/// A time as monday writes one, ie `2026-03-20T12:00:00Z`.
pub(crate) struct WireTime;

impl WireTime {
	pub fn read(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("a time of monday's reads as none"))
	}
}
