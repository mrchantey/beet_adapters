//! What a homeserver calls things, and what it answers.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// A Matrix id as the contract has it, and back.
pub(crate) struct MatrixIds;

/// Where something is said: a room, or a thread of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatrixPlace {
	/// Its id, ie `!opaque:example.org`.
	pub room: SmolStr,
	/// The event the thread hangs from, `None` for the room itself.
	pub root: Option<SmolStr>,
}

impl MatrixIds {
	pub fn thread(room: &str, root: Option<&str>) -> Result<VendorThreadId> {
		match root {
			Some(root) => VendorThreadId::from_parts(&[room, root]),
			None => VendorThreadId::from_parts(&[room]),
		}
	}

	pub fn place(thread: &VendorThreadId) -> Result<MatrixPlace> {
		let parts = thread.parts();
		match parts.as_slice() {
			[room] if room.starts_with('!') => MatrixPlace {
				room: room.clone(),
				root: None,
			},
			[room, root] if room.starts_with('!') && root.starts_with('$') => {
				MatrixPlace {
					room: room.clone(),
					root: Some(root.clone()),
				}
			}
			_ => bevybail!(
				"`{thread}` is no room of Matrix, ie `~21opaque~3Aexample.org`"
			),
		}
		.xok()
	}

	/// An event as a post, escaped as a thread's is: one of an old room may
	/// hold a `/`.
	pub fn post(event: &str) -> Result<VendorPostId> {
		VendorThreadId::from_parts(&[event])
			.and_then(|id| VendorPostId::parse(id.as_str()))
	}

	pub fn event(post: &VendorPostId) -> Result<SmolStr> {
		VendorThreadId::parse(post.as_str())?
			.parts()
			.into_iter()
			.next()
			.filter(|event| event.starts_with('$'))
			.ok_or_else(|| bevyhow!("`{post}` is no event of Matrix"))
	}

	pub fn actor(user: &str) -> Result<ActorId> {
		VendorActor::id(Matrix::ID, user)
	}

	/// The user an actor is, ie `@ann:example.org`.
	pub fn user(actor: &ActorId) -> Result<SmolStr> {
		let user = VendorActor::vendor_id(Matrix::ID, actor)?;
		match user.starts_with('@') && user.contains(':') {
			true => user.xok(),
			false => bevybail!(
				"`{user}` is no user of Matrix, ie `@ann:example.org`"
			),
		}
	}
}

/// An [event](https://spec.matrix.org/latest/client-server-api/#room-event-format),
/// or as much of one as an invitation shows.
///
/// Whoever sent it wrote its `content`, so nothing is sure of that.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MatrixEvent {
	#[serde(default)]
	pub event_id: SmolStr,
	pub sender: SmolStr,
	#[serde(default)]
	pub origin_server_ts: i64,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	#[serde(default)]
	pub content: Json,
	#[serde(default)]
	pub unsigned: Json,
	/// What state it is of, `None` where it is none.
	#[serde(default)]
	pub state_key: Option<SmolStr>,
	/// The event a redaction empties, before room version 11.
	#[serde(default)]
	pub redacts: Option<SmolStr>,
}

impl MatrixEvent {
	pub const MESSAGE: &'static str = "m.room.message";
	pub const ENCRYPTED: &'static str = "m.room.encrypted";
	pub const REDACTION: &'static str = "m.room.redaction";
	pub const MEMBER: &'static str = "m.room.member";
	/// Of the account, and of no room.
	pub const DIRECT: &'static str = "m.direct";

	/// Each of `events` that reads as one.
	pub fn all(events: &[Json]) -> impl Iterator<Item = Self> {
		events
			.iter()
			.filter_map(|event| Self::deserialize(event).ok())
	}

	/// Whether it was said, and has not been taken back.
	pub fn is_said(&self) -> bool {
		matches!(self.kind.as_str(), Self::MESSAGE | Self::ENCRYPTED)
			&& self.state_key.is_none()
			&& self.unsigned["redacted_because"].is_null()
	}

	pub fn sent(&self) -> Timestamp {
		Timestamp::from_millis(self.origin_server_ts)
	}

	/// The event it empties, by
	/// <https://spec.matrix.org/latest/client-server-api/#mroomredaction>.
	pub fn redacts(&self) -> Option<&str> {
		self.content["redacts"].as_str().or(self.redacts.as_deref())
	}

	fn relation(&self, kind: &str) -> Option<&str> {
		let relation = &self.content["m.relates_to"];
		relation["event_id"]
			.as_str()
			.filter(|_| relation["rel_type"] == kind)
	}

	/// The event it gives other words, by
	/// <https://spec.matrix.org/latest/client-server-api/#event-replacements>.
	pub fn replaces(&self) -> Option<&str> { self.relation("m.replace") }

	/// The event its thread hangs from, by
	/// <https://spec.matrix.org/latest/client-server-api/#threading>.
	pub fn root(&self) -> Option<&str> { self.relation("m.thread") }

	/// The event it answers, by
	/// <https://spec.matrix.org/latest/client-server-api/#rich-replies>. What a
	/// thread names for a client that knows of none is no answer.
	pub fn answers(&self) -> Option<&str> {
		let relation = &self.content["m.relates_to"];
		let is_fallback =
			self.root().is_some() && relation["is_falling_back"] == true;
		relation["m.in_reply_to"]["event_id"]
			.as_str()
			.filter(|_| !is_fallback)
	}

	/// Whether a thread hangs from it.
	pub fn is_root(&self) -> bool {
		self.unsigned["m.relations"]["m.thread"].is_object()
	}

	/// What it says, its last edit over what was first said.
	pub fn latest(&self) -> &Json {
		let edit = &self.unsigned["m.relations"]["m.replace"];
		let is_valid = edit["sender"] == self.sender.as_str()
			&& edit["type"] == self.kind.as_str();
		match &edit["content"]["m.new_content"] {
			words if is_valid && words.is_object() => words,
			_ => &self.content,
		}
	}
}

/// An answer of [`sync`](https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3sync).
#[derive(Debug, Deserialize)]
pub(crate) struct MatrixSync {
	/// Where the next goes on from.
	pub next_batch: SmolStr,
	#[serde(default)]
	pub rooms: MatrixSyncRooms,
	#[serde(default)]
	pub account_data: MatrixEvents,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixSyncRooms {
	/// By room.
	pub join: BTreeMap<SmolStr, MatrixJoined>,
	/// By room.
	pub invite: BTreeMap<SmolStr, MatrixInvited>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixJoined {
	/// What the room was where `timeline` begins.
	pub state: MatrixEvents,
	pub timeline: MatrixTimeline,
	pub summary: MatrixSummary,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixInvited {
	pub invite_state: MatrixEvents,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixEvents {
	pub events: Vec<Json>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixTimeline {
	pub events: Vec<Json>,
	/// Whether some before `events` were left out.
	pub limited: bool,
	/// Where `events` begins.
	pub prev_batch: Option<SmolStr>,
}

/// Who is in a room, for one with no name.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MatrixSummary {
	#[serde(rename = "m.heroes")]
	pub heroes: Vec<SmolStr>,
	#[serde(rename = "m.joined_member_count")]
	pub joined: usize,
	#[serde(rename = "m.invited_member_count")]
	pub invited: usize,
}

/// A page of a room's events, or of those that hang from one.
#[derive(Debug, Deserialize)]
pub(crate) struct MatrixPage {
	pub chunk: Vec<Json>,
	/// Where the next page begins, by the one name or by the other, `None`
	/// after the last.
	#[serde(default, alias = "next_batch")]
	pub end: Option<SmolStr>,
	/// The members who said some of `chunk`.
	#[serde(default)]
	pub state: Vec<Json>,
}

/// What a room says of itself.
#[derive(Debug, Default)]
pub(crate) struct MatrixRoomState {
	pub name: Option<SmolStr>,
	pub alias: Option<SmolStr>,
	/// What it is for, ie `m.space`, `None` for talk.
	pub purpose: Option<SmolStr>,
	pub join_rule: SmolStr,
	/// The room it goes on as.
	pub replacement: Option<SmolStr>,
	/// The names of those in it, as far as they were told.
	pub members: BTreeMap<SmolStr, SmolStr>,
}

impl MatrixRoomState {
	/// Each kind of state it reads but the members.
	pub const KINDS: [&'static str; 5] = [
		"m.room.create",
		"m.room.name",
		"m.room.canonical_alias",
		"m.room.join_rules",
		"m.room.tombstone",
	];

	pub fn read(events: impl IntoIterator<Item = MatrixEvent>) -> Self {
		let text = |value: &Json| {
			value
				.as_str()
				.filter(|text| !text.trim().is_empty())
				.map(SmolStr::new)
		};
		events
			.into_iter()
			.fold(Self::default(), |mut state, event| {
				let content = &event.content;
				match event.kind.as_str() {
					"m.room.create" => state.purpose = text(&content["type"]),
					"m.room.name" => state.name = text(&content["name"]),
					"m.room.canonical_alias" => {
						state.alias = text(&content["alias"])
					}
					"m.room.join_rules" => {
						state.join_rule =
							text(&content["join_rule"]).unwrap_or_default()
					}
					"m.room.tombstone" => {
						state.replacement = text(&content["replacement_room"])
					}
					MatrixEvent::MEMBER => {
						if let Some(user) = event.state_key.clone() {
							let name = Self::member_name(&user, content);
							state.members.insert(user, name);
						}
					}
					_ => {}
				}
				state
			})
	}

	/// The name the member event of `user` gives, their id where it gives
	/// none.
	pub fn member_name(user: &str, content: &Json) -> SmolStr {
		content["displayname"]
			.as_str()
			.filter(|name| !name.trim().is_empty())
			.unwrap_or(user)
			.into()
	}

	/// What `user`, named `name`, is shown as among `members`, their id beside
	/// a name another has too, by
	/// <https://spec.matrix.org/latest/client-server-api/#calculating-the-display-name-for-a-user>.
	pub fn told_apart(
		members: &BTreeMap<SmolStr, SmolStr>,
		user: &str,
		name: &str,
	) -> SmolStr {
		let is_shared = name != user
			&& members
				.iter()
				.any(|(other, held)| other != user && held == name);
		match is_shared {
			true => format!("{name} ({user})").into(),
			false => name.into(),
		}
	}

	/// What it is shown as, by
	/// <https://spec.matrix.org/latest/client-server-api/#calculating-the-display-name-for-a-room>.
	pub fn title(&self, summary: &MatrixSummary) -> Option<SmolStr> {
		if let Some(name) = self.name.as_ref().or(self.alias.as_ref()) {
			return Some(name.clone());
		}
		let names = summary
			.heroes
			.iter()
			.map(|user| match self.members.get(user) {
				Some(name) => Self::told_apart(&self.members, user, name),
				None => user.clone(),
			})
			.collect::<Vec<_>>();
		// the account itself is counted and no hero
		let counted = summary.joined + summary.invited;
		let others = counted.saturating_sub(1);
		let listed =
			match (names.split_last(), others.saturating_sub(names.len())) {
				(None, _) => None,
				(Some((last, [])), 0) => Some(last.clone()),
				(Some((last, rest)), 0) => {
					Some(format!("{} and {last}", rest.join(", ")).into())
				}
				(_, more) => Some(
					format!("{} and {more} others", names.join(", ")).into(),
				),
			};
		// alone in it, the heroes being who has left
		match (counted, listed) {
			(1, Some(left)) => Some(format!("Empty Room (was {left})").into()),
			(1, None) => Some("Empty Room".into()),
			(_, listed) => listed,
		}
	}

	/// What it is, `direct` where the account has it among its people.
	pub fn kind(&self, direct: bool) -> VendorThreadKind {
		match self.join_rule.as_str() {
			_ if direct => VendorThreadKind::Direct,
			"public" | "restricted" | "knock_restricted" => {
				VendorThreadKind::Channel
			}
			_ => VendorThreadKind::Group,
		}
	}

	/// Whether people talk in it, where a
	/// [space](https://spec.matrix.org/latest/client-server-api/#spaces) holds
	/// other rooms and a policy room rules.
	pub fn is_talk(&self) -> bool {
		!matches!(self.purpose.as_deref(), Some("m.space" | "m.policy"))
	}
}

/// A room the account is asked into, as `matrix/invites` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatrixInvite {
	/// What `matrix/join` and `matrix/leave` take.
	pub thread: VendorThreadId,
	pub name: Option<SmolStr>,
	/// Who asks.
	pub from: Option<ActorId>,
	/// Whether it is meant as a conversation with them alone.
	pub direct: bool,
}

impl MatrixInvite {
	/// The invitation of `me` to `room`, from the little it shows of itself.
	pub(crate) fn read(
		room: &str,
		invited: &MatrixInvited,
		me: &str,
	) -> Result<Self> {
		let events =
			MatrixEvent::all(&invited.invite_state.events).collect::<Vec<_>>();
		let own = events.iter().find(|event| {
			event.kind == MatrixEvent::MEMBER
				&& event.state_key.as_deref() == Some(me)
		});
		let from = own.map(|event| event.sender.clone());
		let direct = own.is_some_and(|own| own.content["is_direct"] == true);
		let state = MatrixRoomState::read(events);
		// an invitation counts nobody, so it is whoever asks and the account
		let summary = MatrixSummary {
			heroes: from.iter().cloned().collect(),
			joined: usize::from(from.is_some()),
			invited: usize::from(from.is_some()),
		};
		Self {
			thread: MatrixIds::thread(room, None)?,
			name: state.title(&summary),
			from: from.as_deref().map(MatrixIds::actor).transpose()?,
			direct,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn an_id_goes_both_ways() {
		let room = "!opaque+id:example.org";
		// one of an old room holds what a path may not
		let root = "$a/b:example.org";
		let thread = MatrixIds::thread(room, Some(root)).unwrap();
		MatrixIds::place(&thread).unwrap().xpect_eq(MatrixPlace {
			room: room.into(),
			root: Some(root.into()),
		});
		let post = MatrixIds::post(root).unwrap();
		MatrixIds::event(&post).unwrap().as_str().xpect_eq(root);
		let actor = MatrixIds::actor("@ann:example.org").unwrap();
		MatrixIds::user(&actor)
			.unwrap()
			.as_str()
			.xpect_eq("@ann:example.org");
		MatrixIds::place(&VendorThreadId::parse("C123").unwrap()).xpect_err();
		MatrixIds::event(&VendorPostId::parse("1365").unwrap()).xpect_err();
		MatrixIds::user(&MatrixIds::actor("ann").unwrap()).xpect_err();
	}

	#[beet::test]
	fn a_room_with_no_name_is_who_is_in_it() {
		let members = ["ann", "bob"].map(|name| {
			MatrixEvent::deserialize(json!({
				"type": "m.room.member",
				"sender": format!("@{name}:example.org"),
				"state_key": format!("@{name}:example.org"),
				"content": { "membership": "join", "displayname": match name {
					"ann" => json!("Ann"),
					_ => Json::Null,
				}},
			}))
			.unwrap()
		});
		let state = MatrixRoomState::read(members);
		let title = |heroes: &[&str], joined: usize| {
			state.title(&MatrixSummary {
				heroes: heroes
					.iter()
					.map(|name| format!("@{name}:example.org").into())
					.collect(),
				joined,
				invited: 0,
			})
		};
		title(&[], 0).xpect_none();
		title(&[], 1).unwrap().as_str().xpect_eq("Empty Room");
		title(&["ann"], 1)
			.unwrap()
			.as_str()
			.xpect_eq("Empty Room (was Ann)");
		title(&["ann"], 2).unwrap().as_str().xpect_eq("Ann");
		title(&["ann", "bob"], 3)
			.unwrap()
			.as_str()
			.xpect_eq("Ann and @bob:example.org");
		title(&["ann", "bob"], 6)
			.unwrap()
			.as_str()
			.xpect_eq("Ann, @bob:example.org and 3 others");
	}
}
