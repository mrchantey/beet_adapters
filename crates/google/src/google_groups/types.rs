//! What the verbs answer, and the wire types they are read from, each the
//! fields read of a resource of the
//! [reference](https://docs.cloud.google.com/identity/docs/reference/rest).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What somebody may do in a group, each being the group's own setting
/// ([Who can view, post & moderate](https://support.google.com/groups/answer/2464975)).
#[derive(
	Debug,
	Default,
	Clone,
	Copy,
	PartialEq,
	Eq,
	PartialOrd,
	Ord,
	Serialize,
	Deserialize,
	Reflect,
)]
#[serde(rename_all = "snake_case")]
pub enum GroupRole {
	#[default]
	Member,
	/// By default all an owner may, but make or change an owner or delete the
	/// group.
	Manager,
	Owner,
}

impl GroupRole {
	pub(super) fn as_wire(self) -> &'static str {
		match self {
			Self::Member => "MEMBER",
			Self::Manager => "MANAGER",
			Self::Owner => "OWNER",
		}
	}

	/// As a sentence has it, ie `a member`.
	pub(super) fn as_noun(self) -> &'static str {
		match self {
			Self::Member => "a member",
			Self::Manager => "a manager",
			Self::Owner => "an owner",
		}
	}

	/// `None` for a word this does not know.
	fn from_wire(word: &str) -> Option<Self> {
		[Self::Member, Self::Manager, Self::Owner]
			.into_iter()
			.find(|role| role.as_wire() == word)
	}
}

/// What sets a group apart from any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTrait {
	/// Its members are whoever a query finds, and nobody adds to them.
	Dynamic,
	/// Few may change who is in it.
	Locked,
	/// It says who may reach something.
	Security,
}

/// A group of an organization, a mailing list and whoever is on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleGroup {
	pub id: SmolStr,
	/// Where it is written to, ie `kiln@example.com`.
	pub address: SmolStr,
	pub name: Option<SmolStr>,
	pub description: Option<String>,
	pub traits: Vec<GroupTrait>,
	/// Its other addresses, told by `google_groups/group` and
	/// `google_groups/search`.
	pub aliases: Vec<SmolStr>,
	/// The id of its organization, ie `C046psxkn`, told by the same.
	pub customer: Option<SmolStr>,
	pub created: Option<Timestamp>,
	/// The part somebody has in it, told by `google_groups/groups` alone.
	pub role: Option<GroupRole>,
}

/// What a [`GroupMember`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupMemberKind {
	User,
	/// Another group, everybody in which is in this one.
	Group,
	/// An account of a program's own.
	ServiceAccount,
	/// A device, a shared drive, an agent, or one this does not know.
	Other,
}

/// How a group's mail reaches a [`GroupMember`], which they choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupDelivery {
	/// Each as it is sent.
	Each,
	/// One mail for every 25.
	Digest,
	/// One mail a day.
	Daily,
	/// No delivery.
	None,
	Disabled,
}

/// Somebody in a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
	pub id: SmolStr,
	pub address: SmolStr,
	pub role: GroupRole,
	pub kind: GroupMemberKind,
	pub delivery: Option<GroupDelivery>,
	pub joined: Option<Timestamp>,
	/// When they leave by themselves, where that was set.
	pub until: Option<Timestamp>,
}

/// How one address stands in a group once an act was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoogleGroupsStanding {
	/// The group's id.
	pub group: SmolStr,
	pub address: SmolStr,
	/// `None` where they are not in it.
	pub role: Option<GroupRole>,
	/// Whether Google took it and has not finished, so a read may not show it.
	pub is_pending: bool,
}

/// One page of any list, each naming its items by what they are.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WirePage<T> {
	#[serde(default = "Vec::new", alias = "groups", alias = "memberships")]
	pub items: Vec<T>,
	next_page_token: Option<SmolStr>,
}

impl<T> WirePage<T> {
	/// As a verb answers it, an empty token being none.
	pub fn into_paged<O: From<T>>(self) -> Paged<O> {
		Paged {
			items: self.items.into_iter().map(O::from).collect(),
			next: self
				.next_page_token
				.filter(|token| !token.is_empty())
				.map(PageCursor::new),
		}
	}
}

/// Things are named by their whole path, ie `groups/1/memberships/2`, and told
/// by its last segment.
#[derive(Clone, Deserialize)]
#[serde(from = "SmolStr")]
pub(super) struct WireName(pub SmolStr);

impl From<SmolStr> for WireName {
	fn from(name: SmolStr) -> Self {
		match name.rsplit_once('/') {
			Some((_, id)) => Self(id.into()),
			None => Self(name),
		}
	}
}

/// What a lookup answers.
#[derive(Deserialize)]
pub(super) struct WireNamed {
	pub name: WireName,
}

/// The [EntityKey](https://docs.cloud.google.com/identity/docs/reference/rest/v1/EntityKey)
/// of a group or a member, its `id` an address for whatever is Google's.
#[derive(Deserialize)]
struct WireKey {
	id: SmolStr,
}

/// A label's key is all it says, its value being empty.
type WireLabels = HashMap<SmolStr, SmolStr>;

impl GroupTrait {
	fn all(labels: &WireLabels) -> Vec<Self> {
		[
			("dynamic", Self::Dynamic),
			("locked", Self::Locked),
			("security", Self::Security),
		]
		.into_iter()
		.filter(|(name, _)| {
			let label = format!("cloudidentity.googleapis.com/groups.{name}");
			labels.contains_key(label.as_str())
		})
		.map(|(_, group_trait)| group_trait)
		.collect()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireGroup {
	name: WireName,
	group_key: WireKey,
	#[serde(default = "Vec::new")]
	additional_group_keys: Vec<WireKey>,
	/// `customers/{id}` for one of Google's, else the directory it is
	/// mapped from.
	parent: Option<SmolStr>,
	display_name: Option<SmolStr>,
	description: Option<String>,
	#[serde(default, with = "timestamp_iso8601::option")]
	create_time: Option<Timestamp>,
	#[serde(default)]
	labels: WireLabels,
}

impl From<WireGroup> for GoogleGroup {
	fn from(group: WireGroup) -> Self {
		Self {
			id: group.name.0,
			address: group.group_key.id,
			name: group.display_name.filter(|name| !name.is_empty()),
			description: group.description.filter(|text| !text.is_empty()),
			traits: GroupTrait::all(&group.labels),
			aliases: group
				.additional_group_keys
				.into_iter()
				.map(|key| key.id)
				.collect(),
			customer: group.parent.and_then(|parent| {
				parent.strip_prefix("customers/").map(SmolStr::new)
			}),
			created: group.create_time,
			role: None,
		}
	}
}

/// The part somebody has in one group, a
/// [MembershipRelation](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/searchDirectGroups#membershiprelation).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireRelation {
	group: WireName,
	group_key: WireKey,
	display_name: Option<SmolStr>,
	description: Option<String>,
	#[serde(default)]
	labels: WireLabels,
	#[serde(default)]
	roles: Vec<WireRole>,
}

impl From<WireRelation> for GoogleGroup {
	fn from(relation: WireRelation) -> Self {
		Self {
			id: relation.group.0,
			address: relation.group_key.id,
			name: relation.display_name.filter(|name| !name.is_empty()),
			description: relation.description.filter(|text| !text.is_empty()),
			traits: GroupTrait::all(&relation.labels),
			aliases: default(),
			customer: None,
			created: None,
			role: Some(WireRole::highest(&relation.roles)),
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRole {
	name: SmolStr,
	expiry_detail: Option<WireExpiry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireExpiry {
	#[serde(default, with = "timestamp_iso8601::option")]
	expire_time: Option<Timestamp>,
}

impl WireRole {
	/// Everybody is a member, and an owner or a manager one besides.
	fn highest(roles: &[Self]) -> GroupRole {
		roles
			.iter()
			.filter_map(|role| GroupRole::from_wire(&role.name))
			.max()
			.unwrap_or_default()
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireMembership {
	name: WireName,
	preferred_member_key: WireKey,
	#[serde(default, with = "timestamp_iso8601::option")]
	create_time: Option<Timestamp>,
	#[serde(default)]
	roles: Vec<WireRole>,
	r#type: Option<SmolStr>,
	delivery_setting: Option<SmolStr>,
}

impl WireMembership {
	/// The roles held beside `MEMBER`, which nobody is without.
	pub fn raised(&self) -> Vec<GroupRole> {
		self.roles
			.iter()
			.filter_map(|role| GroupRole::from_wire(&role.name))
			.filter(|role| *role != GroupRole::Member)
			.collect()
	}
}

impl From<WireMembership> for GroupMember {
	fn from(member: WireMembership) -> Self {
		Self {
			id: member.name.0,
			address: member.preferred_member_key.id,
			role: WireRole::highest(&member.roles),
			kind: match member.r#type.as_deref() {
				Some("USER") => GroupMemberKind::User,
				Some("GROUP") => GroupMemberKind::Group,
				Some("SERVICE_ACCOUNT") => GroupMemberKind::ServiceAccount,
				_ => GroupMemberKind::Other,
			},
			delivery: match member.delivery_setting.as_deref() {
				Some("ALL_MAIL") => Some(GroupDelivery::Each),
				Some("DIGEST") => Some(GroupDelivery::Digest),
				Some("DAILY") => Some(GroupDelivery::Daily),
				Some("NONE") => Some(GroupDelivery::None),
				Some("DISABLED") => Some(GroupDelivery::Disabled),
				_ => None,
			},
			joined: member.create_time,
			until: member
				.roles
				.into_iter()
				.find_map(|role| role.expiry_detail?.expire_time),
		}
	}
}

/// What a write answers where it was not refused, an
/// [Operation](https://docs.cloud.google.com/identity/docs/reference/rest/Shared.Types/Operation)
/// or, of a role, the membership as it came to be.
#[derive(Deserialize)]
pub(super) struct WireWritten {
	/// Left out where it is not.
	#[serde(default)]
	done: bool,
	membership: Option<WireMembership>,
}

impl WireWritten {
	pub fn is_pending(&self) -> bool { !self.done && self.membership.is_none() }
}
