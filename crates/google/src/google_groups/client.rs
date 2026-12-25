//! [`GoogleGroupsClient`], what is asked of Google.
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The groups of one Google account's organization, which the verbs of
/// [`GoogleGroups`](super::GoogleGroups) act as.
#[derive(Clone, Component)]
pub struct GoogleGroupsClient {
	pub(super) api: ApiClient,
	pub(super) account: VendorAccount,
	/// The organization's id, where the tag names it.
	pub(super) customer: Option<SmolStr>,
}

/// Which groups of the organization to find, every one where nothing is named.
#[derive(Debug, Default, Clone)]
pub(super) struct GroupQuery {
	/// Within its name.
	pub name: Option<SmolStr>,
	/// Within its address.
	pub address: Option<SmolStr>,
}

impl GroupQuery {
	/// By the fields and form of
	/// [groups.search](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups/search).
	fn query(&self, customer: &str) -> String {
		let within = |field: &str, text: &SmolStr| {
			format!("{field}.contains({})", GoogleGroupsClient::quote(text))
		};
		[
			Some(format!("parent == 'customers/{customer}'")),
			Some(GoogleGroupsClient::IS_GROUP.into()),
			self.name.as_ref().map(|name| within("display_name", name)),
			self.address
				.as_ref()
				.map(|address| within("group_key", address)),
		]
		.into_iter()
		.flatten()
		.collect::<Vec<_>>()
		.join(" && ")
	}
}

impl GoogleGroupsClient {
	pub(super) const BASE: &'static str =
		"https://cloudidentity.googleapis.com/";
	/// Whether a group is one of Google's, and not one mapped from another
	/// directory.
	const IS_GROUP: &'static str =
		"'cloudidentity.googleapis.com/groups.discussion_forum' in labels";
	/// The most there may be on a page of whole groups or members.
	const FULL_PAGE: &'static str = "500";

	/// `text` in the quotes of the
	/// [Common Expression Language](https://github.com/google/cel-spec/blob/master/doc/langdef.md#string-and-bytes-values),
	/// an address being free to hold an apostrophe.
	fn quote(text: &str) -> String {
		let escaped = text.chars().fold(String::new(), |mut text, char| {
			if matches!(char, '\'' | '\\') {
				text.push('\\');
			}
			text.push(char);
			text
		});
		format!("'{escaped}'")
	}

	/// An organization's id, however it was copied.
	///
	/// # Errors
	/// Errors on anything not of the form Google names, ie `C046psxkn`.
	pub(super) fn parse_customer(text: &str) -> Result<SmolStr> {
		let text = text.trim();
		let id = text.strip_prefix("customers/").unwrap_or(text);
		let is_id = id.starts_with('C')
			&& id.chars().all(|char| char.is_ascii_alphanumeric());
		match is_id {
			true => SmolStr::new(id).xok(),
			false => bevybail!(
				"`{text}` is no organization's id, which starts with a `C`, \
				 ie `C046psxkn`, and which `google_groups/group` tells"
			),
		}
	}

	/// An address, trimmed.
	///
	/// # Errors
	/// Errors on what is none, ie a name.
	pub(super) fn parse_address(text: &str) -> Result<SmolStr> {
		let text = text.trim();
		let is_address = text.split_once('@').is_some_and(|(name, domain)| {
			!name.is_empty() && !domain.is_empty()
		}) && !text
			.chars()
			.any(|char| char.is_whitespace() || char.is_control());
		match is_address {
			true => SmolStr::new(text).xok(),
			false => bevybail!("`{text}` is no email address"),
		}
	}

	/// The address of a thing, each of `segments` encoded as one.
	fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments.into_iter().fold(Url::coerce("v1"), Url::push)
	}

	/// The failure `err` is, where Google told of one.
	fn failure_of(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	async fn get<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<T>()
	}

	async fn page<T: DeserializeOwned, O: From<T>>(
		&self,
		action: &'static str,
		request: Request,
		most: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<O>> {
		let mut request = request.with_param("pageSize", most);
		if let Some(page) = page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.get::<WirePage<T>>(action, request)
			.await?
			.into_paged()
			.xok()
	}

	/// The groups `member` is in, or the account's own person, by name
	/// ([searchDirectGroups](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/searchDirectGroups)).
	/// One whose members they may not see is left out, and nothing says so.
	pub(super) async fn groups(
		&self,
		member: Option<SmolStr>,
		page: Option<PageCursor>,
	) -> Result<Paged<GoogleGroup>> {
		let member = match member {
			Some(member) => member,
			None => self.account.check().await?.name.ok_or_else(|| {
				bevyhow!("Google does not tell this account's address")
			})?,
		};
		let query = format!(
			"member_key_id == {} && {}",
			Self::quote(&member),
			Self::IS_GROUP
		);
		let request = Request::get(Self::path([
			"groups",
			"-",
			"memberships:searchDirectGroups",
		]))
		.with_param("query", &query)
		.with_param("orderBy", "group_name");
		self.page::<WireRelation, _>("list groups", request, "1000", page)
			.await
	}

	/// The organization's groups
	/// ([groups.search](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups/search)).
	///
	/// # Errors
	/// Errors where the tag names no organization.
	pub(super) async fn search(
		&self,
		query: GroupQuery,
		page: Option<PageCursor>,
	) -> Result<Paged<GoogleGroup>> {
		let Some(customer) = &self.customer else {
			bevybail!(
				"`google_groups/search` needs the organization's id, \
				 `<GoogleGroups customer=\"C..\"/>`, which \
				 `google_groups/group` tells of any group"
			);
		};
		let request = Request::get(Self::path(["groups:search"]))
			.with_param("query", &query.query(customer))
			.with_param("view", "FULL");
		self.page::<WireGroup, _>(
			"search groups",
			request,
			Self::FULL_PAGE,
			page,
		)
		.await
	}

	/// The id of a group named by its address, or by that id
	/// ([groups.lookup](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups/lookup)).
	async fn group_id(&self, group: &str) -> Result<SmolStr> {
		let group = group.trim();
		if group.contains('@') {
			let address = Self::parse_address(group)?;
			let request = Request::get(Self::path(["groups:lookup"]))
				.with_param("groupKey.id", &address);
			return self
				.get::<WireNamed>("find group", request)
				.await?
				.name
				.0
				.xok();
		}
		let id = group.strip_prefix("groups/").unwrap_or(group);
		let is_id = !id.is_empty()
			&& id.chars().all(|char| char.is_ascii_alphanumeric());
		match is_id {
			true => SmolStr::new(id).xok(),
			false => bevybail!(
				"`{group}` is no group: name one by its address or its id"
			),
		}
	}

	/// ([groups.get](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups/get)).
	pub(super) async fn group(&self, group: &str) -> Result<GoogleGroup> {
		let id = self.group_id(group).await?;
		self.get::<WireGroup>(
			"get group",
			Request::get(Self::path(["groups", &id])),
		)
		.await
		.map(GoogleGroup::from)
	}

	/// Who is in a group, in no order Google names
	/// ([memberships.list](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/list)).
	pub(super) async fn members(
		&self,
		group: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<GroupMember>> {
		let id = self.group_id(group).await?;
		let request = Request::get(Self::path(["groups", &id, "memberships"]))
			.with_param("view", "FULL");
		self.page::<WireMembership, _>(
			"list members",
			request,
			Self::FULL_PAGE,
			page,
		)
		.await
	}

	/// How `member` stands in the group of this id, `None` where they are not
	/// in it
	/// ([memberships.lookup](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/lookup),
	/// [memberships.get](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/get)).
	async fn membership(
		&self,
		group: &str,
		member: &str,
	) -> Result<Option<(SmolStr, WireMembership)>> {
		let found = async {
			let request = Request::get(Self::path([
				"groups",
				group,
				"memberships:lookup",
			]))
			.with_param("memberKey.id", member);
			let id =
				self.get::<WireNamed>("find member", request).await?.name.0;
			let request =
				Request::get(Self::path(["groups", group, "memberships", &id]));
			let membership =
				self.get::<WireMembership>("get member", request).await?;
			(id, membership).xok()
		};
		match found.await {
			Ok(found) => Some(found).xok(),
			Err(err)
				if Self::failure_of(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The part `member` has in `group`, `None` where they are not in it.
	///
	/// # Errors
	/// Errors where there is no such group.
	pub(super) async fn standing(
		&self,
		group: &str,
		member: &str,
	) -> Result<GoogleGroupsStanding> {
		let address = Self::parse_address(member)?;
		// one named by its id is only known to be there by reading it
		let group = self.group(group).await?.id;
		let role = self
			.membership(&group, &address)
			.await?
			.map(|(_, held)| GroupMember::from(held).role);
		GoogleGroupsStanding {
			group,
			address,
			role,
			is_pending: false,
		}
		.xok()
	}

	/// Send what makes `wanted` so, an answer that failed or was lost being
	/// a success all the same where a read finds it so.
	async fn settle(
		&self,
		action: &'static str,
		request: Request,
		wanted: GoogleGroupsStanding,
	) -> Result<GoogleGroupsStanding> {
		// lands on the same whoever sent it and however often
		let answer = async {
			self.api
				.send(action, request, Resend::Safe)
				.await?
				.json::<WireWritten>()
		};
		let err = match answer.await {
			Ok(written) => {
				return GoogleGroupsStanding {
					is_pending: written.is_pending(),
					..wanted
				}
				.xok();
			}
			Err(err) => err,
		};
		let held = self.membership(&wanted.group, &wanted.address).await;
		match held
			.map(|held| held.map(|(_, held)| GroupMember::from(held).role))
		{
			Ok(role) if role == wanted.role => wanted.xok(),
			_ => Err(err),
		}
	}

	/// Put `member` in a group
	/// ([memberships.create](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/create)).
	/// One already in it is a success, where no other `role` is asked for.
	///
	/// # Errors
	/// Errors for one in it with another role than the one asked for.
	pub(super) async fn add_member(
		&self,
		group: &str,
		member: &str,
		role: Option<GroupRole>,
	) -> Result<GoogleGroupsStanding> {
		let held = self.standing(group, member).await?;
		match (held.role, role) {
			(Some(held_role), Some(role)) if held_role != role => bevybail!(
				"`{}` is already in it, as {}: `google_groups/set-role` \
				 changes that",
				held.address,
				held_role.as_noun()
			),
			(Some(_), _) => return held.xok(),
			(None, _) => {}
		}
		let role = role.unwrap_or_default();
		let roles = [GroupRole::Member, role]
			.into_iter()
			.take(if role == GroupRole::Member { 1 } else { 2 })
			.map(|role| json!({ "name": role.as_wire() }))
			.collect::<Vec<_>>();
		let request =
			Request::post(Self::path(["groups", &held.group, "memberships"]))
				.with_json_body(&json!({
				"preferredMemberKey": { "id": held.address },
				"roles": roles,
			}))?;
		self.settle("add member", request, GoogleGroupsStanding {
			role: Some(role),
			..held
		})
		.await
	}

	/// Make `member` this and nothing more
	/// ([modifyMembershipRoles](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/modifyMembershipRoles)).
	///
	/// # Errors
	/// Errors for one who is not in the group.
	pub(super) async fn set_role(
		&self,
		group: &str,
		member: &str,
		role: GroupRole,
	) -> Result<GoogleGroupsStanding> {
		// 1. what they are now
		let address = Self::parse_address(member)?;
		let group = self.group(group).await?.id;
		let Some((id, held)) = self.membership(&group, &address).await? else {
			bevybail!(
				"`{address}` is not in it: `google_groups/add-member` puts \
				 them there"
			);
		};
		let raised = held.raised();
		let wanted = GoogleGroupsStanding {
			group,
			address,
			role: Some(role),
			is_pending: false,
		};
		// 2. what to add and take away, a member's own role being neither
		let is_raise = role != GroupRole::Member && !raised.contains(&role);
		let removed = raised
			.iter()
			.filter(|held| **held != role)
			.map(|held| held.as_wire())
			.collect::<Vec<_>>();
		if !is_raise && removed.is_empty() {
			return wanted.xok();
		}
		let mut body = json!({});
		if is_raise {
			body["addRoles"] = json!([{ "name": role.as_wire() }]);
		}
		if !removed.is_empty() {
			body["removeRoles"] = json!(removed);
		}
		let request = Request::post(Self::path([
			"groups",
			&wanted.group,
			"memberships",
			&format!("{id}:modifyMembershipRoles"),
		]))
		.with_json_body(&body)?;
		self.settle("set role", request, wanted).await
	}

	/// Take `member` out of a group
	/// ([memberships.delete](https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/delete)).
	/// One who is not in it is a success.
	pub(super) async fn remove_member(
		&self,
		group: &str,
		member: &str,
	) -> Result<GoogleGroupsStanding> {
		let address = Self::parse_address(member)?;
		let group = self.group(group).await?.id;
		let held = self.membership(&group, &address).await?;
		let wanted = GoogleGroupsStanding {
			group,
			address,
			role: None,
			is_pending: false,
		};
		let Some((id, _)) = held else {
			return wanted.xok();
		};
		let request = Request::delete(Self::path([
			"groups",
			&wanted.group,
			"memberships",
			&id,
		]));
		self.settle("remove member", request, wanted).await
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What is quoted cannot end its quotes.
	#[beet::test]
	fn quotes_what_it_finds_by() {
		GoogleGroupsClient::quote(r"o'brien\@example.com")
			.as_str()
			.xpect_eq(r"'o\'brien\\@example.com'");
		GroupQuery {
			name: Some("Kiln".into()),
			address: Some("kiln".into()),
		}
		.query("C046psxkn")
		.as_str()
		.xpect_eq(
			"parent == 'customers/C046psxkn' && \
			 'cloudidentity.googleapis.com/groups.discussion_forum' in labels \
			 && display_name.contains('Kiln') && group_key.contains('kiln')",
		);
	}

	#[beet::test]
	fn parses_what_names_a_thing() {
		for text in ["C046psxkn", " customers/C046psxkn "] {
			GoogleGroupsClient::parse_customer(text)
				.unwrap()
				.as_str()
				.xpect_eq("C046psxkn");
		}
		for text in ["", "046psxkn", "C04' || '", "my_customer"] {
			GoogleGroupsClient::parse_customer(text).xpect_err();
		}
		GoogleGroupsClient::parse_address(" ann@example.com ")
			.unwrap()
			.as_str()
			.xpect_eq("ann@example.com");
		for text in ["", "Ann", "@example.com", "ann@", "a b@example.com"] {
			GoogleGroupsClient::parse_address(text).xpect_err();
		}
	}
}
