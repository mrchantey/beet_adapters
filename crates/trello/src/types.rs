//! What Trello answers, by its
//! [schema](https://developer.atlassian.com/cloud/trello/swagger.v3.json).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The ids of everything at Trello, which are Mongo's.
pub(crate) struct TrelloId;

impl TrelloId {
	/// One before every other, for a board nothing has happened on.
	pub const FIRST: &'static str = "000000000000000000000000";

	/// `id` as it is, where it is one.
	///
	/// # Errors
	/// Errors for anything else, ie the short link of an address, by which
	/// Trello would answer though the same board then has two names.
	pub fn check<'a>(what: &str, id: &'a str) -> Result<&'a str> {
		let is_id =
			id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
		match is_id {
			true => id.xok(),
			false => bevybail!(
				"`{id}` is no id of a {what} at Trello, which is 24 hex digits"
			),
		}
	}

	/// When what it names was made, by its first four bytes.
	pub fn made(id: &str) -> Result<Timestamp> {
		let id = Self::check("thing", id)?;
		Timestamp::from_secs(i64::from_str_radix(&id[..8], 16)?).xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBoard {
	pub id: SmolStr,
	pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireList {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	pub closed: bool,
	#[serde(default)]
	pub pos: f64,
}

impl WireList {
	pub const FIELDS: &'static str = "id,name,closed,pos";

	pub fn status(&self) -> Result<TaskStatus> {
		TaskStatus {
			id: TaskStatusId::parse(&self.id)?,
			name: self.name.clone(),
			// a card says so itself
			done: None,
		}
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireMember {
	pub id: SmolStr,
	#[serde(default)]
	pub full_name: SmolStr,
	#[serde(default)]
	pub username: SmolStr,
}

impl WireMember {
	pub const FIELDS: &'static str = "id,fullName,username";

	/// Their full name, which may be left empty, else their username.
	pub fn name(&self) -> SmolStr {
		match self.full_name.is_empty() {
			false => self.full_name.clone(),
			true => self.username.clone(),
		}
	}

	pub fn assignee(&self) -> Result<TaskAssignee> {
		TaskAssignee {
			id: AssigneeId::parse(&self.id)?,
			name: self.name(),
			kind: AssigneeKind::Person,
		}
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireCard {
	pub id: SmolStr,
	pub name: String,
	#[serde(default)]
	pub desc: String,
	/// Archived.
	pub closed: bool,
	pub id_board: SmolStr,
	pub id_list: SmolStr,
	#[serde(default)]
	pub id_members: Vec<SmolStr>,
	#[serde(default)]
	pub due: Option<SmolStr>,
	#[serde(default)]
	pub due_complete: bool,
	#[serde(default)]
	pub date_last_activity: Option<SmolStr>,
	pub url: Url,
	/// What it is where it is no task: a separator, or a link to a card, a
	/// board or a page.
	#[serde(default)]
	pub card_role: Option<SmolStr>,
	/// Answered where they are asked for.
	#[serde(default)]
	pub members: Vec<WireMember>,
	#[serde(default)]
	pub list: Option<WireList>,
}

impl WireCard {
	/// The fields of a card in a listing, its description left out.
	pub const FIELDS: &'static str = "id,name,closed,idBoard,idList,idMembers,\
		due,dueComplete,dateLastActivity,url,cardRole";

	/// Those of one card read by itself, whose
	/// [defaults](https://developer.atlassian.com/cloud/trello/rest/api-group-cards/#api-cards-id-get)
	/// leave out `dueComplete` and `cardRole`.
	pub const WHOLE_FIELDS: &'static str = "id,name,desc,closed,idBoard,\
		idList,idMembers,due,dueComplete,dateLastActivity,url,cardRole";

	pub fn is_task(&self) -> bool { self.card_role.is_none() }

	pub fn task(&self) -> Result<TaskRef> {
		TaskRef::new(
			TaskBoardId::parse(&self.id_board)?,
			TaskId::parse(&self.id)?,
		)
	}

	/// When it last changed, one nothing has happened to being as it was made.
	pub fn modified(&self) -> Result<Timestamp> {
		match &self.date_last_activity {
			Some(time) => WireTime::read(time),
			None => TrelloId::made(&self.id),
		}
	}
}

/// A time as Trello writes one, ie `2017-05-31T18:52:54.933Z`.
pub(crate) struct WireTime;

impl WireTime {
	pub fn read(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("a time of Trello's reads as none"))
	}
}

/// One thing that happened on a board, by
/// [its types](https://developer.atlassian.com/cloud/trello/guides/rest-api/action-types/).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAction {
	pub id: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	pub data: WireActionData,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireActionData {
	#[serde(default)]
	pub board: Option<WireNamed>,
	#[serde(default)]
	pub card: Option<WireNamed>,
	/// What it was before.
	#[serde(default)]
	pub old: Option<WireOld>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub id: SmolStr,
	#[serde(default)]
	pub closed: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireOld {
	#[serde(default)]
	pub closed: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	pub id_model: SmolStr,
	#[serde(rename = "callbackURL")]
	pub callback_url: String,
	#[serde(default)]
	pub active: bool,
}
