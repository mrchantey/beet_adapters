//! [`GoogleGroups`], the tag.
use super::client::*;
use super::reader::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The Google Groups of the organization a [`GoogleAccount`] is of: which it is
/// in, who else is, and somebody added, raised or taken out.
///
/// ```bsx
/// <GoogleGroups account=$entity:office
/// 	verbs=["google_groups/groups", "google_groups/members"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleGroups>)]
pub struct GoogleGroups {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The organization's id, ie `C046psxkn`, which `google_groups/search`
	/// alone needs and `google_groups/group` tells.
	#[reflect(default)]
	pub customer: Option<SmolStr>,
}

impl GoogleGroups {
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/cloud-identity.groups.readonly";
	/// Every write, and every read too.
	const MANAGE: &'static str =
		"https://www.googleapis.com/auth/cloud-identity.groups";
	/// No page read names a quota, so this is only modest.
	const PACE: Pace = Pace {
		at_once: 2,
		per_minute: 120,
		..Pace::UNLIMITED
	};
}

impl ProductTag for GoogleGroups {
	const ID: &'static str = "google_groups";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By each method's page.
	fn scopes() -> Vec<ScopeNeed> {
		let either = [Self::READONLY, Self::MANAGE].as_slice();
		let manage = [Self::MANAGE].as_slice();
		[
			("google_groups/groups", either),
			("google_groups/group", either),
			("google_groups/members", either),
			("google_groups/search", either),
			("google_groups/add-member", manage),
			("google_groups/set-role", manage),
			("google_groups/remove-member", manage),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: scopes
				.iter()
				.map(|scope| [*scope].into_iter().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. its client
		mount.vendor::<GoogleAccount>()?;
		let api = GoogleAccount::client_read_by(
			mount,
			GoogleGroupsClient::BASE,
			GoogleGroupsReader,
		)?;
		let client = GoogleGroupsClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			customer: self
				.customer
				.as_deref()
				.map(GoogleGroupsClient::parse_customer)
				.transpose()?,
		};
		mount.own(client);
		// 2. what tells of groups, and what changes who is in one, which is
		// access to whatever is shared with it
		for verb in [
			Verb::read::<GoogleGroupsGroups>("google_groups/groups"),
			Verb::read::<GoogleGroupsGroup>("google_groups/group/:group"),
			Verb::read::<GoogleGroupsMembers>("google_groups/members/:group"),
			Verb::read::<GoogleGroupsSearch>("google_groups/search"),
			Verb::shared::<GoogleGroupsAddMember>(
				"google_groups/add-member/:group/:member",
			)
			.shows(GoogleGroupsAddMember::describe),
			Verb::shared::<GoogleGroupsSetRole>(
				"google_groups/set-role/:group/:member",
			)
			.shows(GoogleGroupsSetRole::describe),
			Verb::shared::<GoogleGroupsRemoveMember>(
				"google_groups/remove-member/:group/:member",
			)
			.shows(GoogleGroupsRemoveMember::describe),
		] {
			mount.verb(verb);
		}
		OK
	}
}
