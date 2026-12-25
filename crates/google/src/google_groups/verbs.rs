//! What Google Groups does, no contract being about who is in a group.
use super::client::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The groups somebody is in and their part in each, by name. One whose members
/// the account may not see is left out, and nothing says so.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsGroups(
	/// Whose, by address, the account's own person where left out.
	#[param]
	member: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let member = member
		.map(|member| GoogleGroupsClient::parse_address(&member))
		.transpose()?;
	let groups = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.groups(member, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &groups)
}

/// One group: its name, its addresses, what it is for and its organization.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsGroup(
	/// Its address, ie `kiln@example.com`, or its id.
	#[param(path)]
	group: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let group = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.group(&group)
		.await?;
	MediaBytes::serialize(MediaType::Json, &group)
}

/// Who is in a group, the part each has, and how its mail reaches them.
/// Whoever is in a group that is in this one is not among them.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsMembers(
	/// Its address, ie `kiln@example.com`, or its id.
	#[param(path)]
	group: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let members = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.members(&group, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &members)
}

/// The groups of the organization the tag names, in them or not, every one
/// where nothing is asked for.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsSearch(
	/// Only those with this in their name.
	#[param]
	name: Option<SmolStr>,
	/// Only those with this in their address.
	#[param]
	address: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let groups = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.search(GroupQuery { name, address }, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &groups)
}

/// Put somebody in a group, or another group in it. They come to whatever is
/// shared with it, and to its mail. One already in it is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsAddMember(
	/// The group's address, ie `kiln@example.com`, or its id.
	#[param(path)]
	group: SmolStr,
	/// Their address.
	#[param(path)]
	member: SmolStr,
	/// `member` where left out, else `manager` or `owner`.
	#[param]
	role: Option<GroupRole>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let standing = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.add_member(&group, &member, role)
		.await?;
	MediaBytes::serialize(MediaType::Json, &standing)
}

/// Make somebody in a group its `member`, `manager` or `owner`, and nothing
/// more.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsSetRole(
	/// The group's address, ie `kiln@example.com`, or its id.
	#[param(path)]
	group: SmolStr,
	/// Their address.
	#[param(path)]
	member: SmolStr,
	/// `member`, `manager` or `owner`.
	#[param]
	role: GroupRole,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let standing = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.set_role(&group, &member, role)
		.await?;
	MediaBytes::serialize(MediaType::Json, &standing)
}

/// Take somebody out of a group, and so away from whatever is shared with it.
/// One who is not in it is a success.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn GoogleGroupsRemoveMember(
	/// The group's address, ie `kiln@example.com`, or its id.
	#[param(path)]
	group: SmolStr,
	/// Their address.
	#[param(path)]
	member: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let standing = ProductMount::own_of::<GoogleGroupsClient>(&cx.caller)
		.await?
		.remove_member(&group, &member)
		.await?;
	MediaBytes::serialize(MediaType::Json, &standing)
}

impl GoogleGroupsClient {
	/// The group and member `cx` names, for whoever is asked to consent: whose
	/// address, the group as people know it, and their part in it now.
	async fn described(
		cx: &ActionContext<Request>,
	) -> Result<(SmolStr, String, Option<GroupRole>)> {
		let group = Verb::argument(&cx.input, "group")?;
		let member = Verb::argument(&cx.input, "member")?;
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		let named = client.group(&group).await?;
		let standing = client.standing(&named.id, &member).await?;
		let name = match named.name {
			Some(name) => format!("{name} <{}>", named.address),
			None => named.address.to_string(),
		};
		// being in one is access to something, whatever its mail
		let name = match named.traits.contains(&GroupTrait::Security) {
			true => format!("the security group {name}"),
			false => name,
		};
		(standing.address, name, standing.role).xok()
	}

	/// The role `cx` asks for.
	fn asked_role(cx: &ActionContext<Request>) -> Result<Option<GroupRole>> {
		Verb::find_argument(&cx.input, "role")?
			.map(|role| {
				serde_json::from_value::<GroupRole>(role.as_str().into())
			})
			.transpose()?
			.xok()
	}
}

impl GoogleGroupsAddMember {
	/// Who would be put in what, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let role = GoogleGroupsClient::asked_role(&cx)?.unwrap_or_default();
		let (member, group, held) = GoogleGroupsClient::described(&cx).await?;
		match held {
			Some(held) => {
				format!(
					"nothing, `{member}` being {} of {group}",
					held.as_noun()
				)
			}
			None => {
				format!("`{member}`, {} of {group} from now", role.as_noun())
			}
		}
		.xok()
	}
}

impl GoogleGroupsSetRole {
	/// Who would become what, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let role = GoogleGroupsClient::asked_role(&cx)?
			.ok_or_else(|| bevyhow!("no `role` is named"))?;
		let (member, group, held) = GoogleGroupsClient::described(&cx).await?;
		match held {
			Some(held) => format!(
				"`{member}`, now {} and then {} of {group}",
				held.as_noun(),
				role.as_noun()
			),
			None => format!("nothing, `{member}` not being in {group}"),
		}
		.xok()
	}
}

impl GoogleGroupsRemoveMember {
	/// Who would be taken out of what, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let (member, group, held) = GoogleGroupsClient::described(&cx).await?;
		match held {
			Some(held) => format!(
				"`{member}`, now {} of {group}, out of it",
				held.as_noun()
			),
			None => format!("nothing, `{member}` not being in {group}"),
		}
		.xok()
	}
}
