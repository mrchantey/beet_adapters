//! [`GoogleGroupsMock`], answering as the
//! [reference](https://docs.cloud.google.com/identity/docs/reference/rest)
//! has each method. No page lists its refusals: each one's status is
//! `assumed`, in the form of AIP-193.
use super::client::*;
use super::types::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The groups of a pottery, as one of its people may see them.
#[derive(Clone)]
struct GoogleGroupsMock(Arc<Mutex<GroupsState>>);

struct GroupsState {
	groups: Vec<Json>,
	/// By the group's id.
	members: Vec<(String, Json)>,
	/// Each write, by its method, path and body.
	written: Vec<(HttpMethod, String, Json)>,
	/// Whether a write is taken and not yet done.
	is_slow: bool,
	/// Refuse a write within a success, by this code.
	refused: Option<u8>,
}

/// A status, its name and its message.
#[derive(Clone, Copy)]
struct GroupsRefusal(u16, &'static str, &'static str);

type Answered = Result<Json, GroupsRefusal>;

impl GroupsRefusal {
	const NOT_FOUND: Self =
		Self(404, "NOT_FOUND", "Requested entity was not found.");
	const FORBIDDEN: Self = Self(
		403,
		"PERMISSION_DENIED",
		"The caller does not have permission",
	);
	const INVALID: Self = Self(
		400,
		"INVALID_ARGUMENT",
		"Request contains an invalid argument.",
	);
	const EXISTS: Self =
		Self(409, "ALREADY_EXISTS", "Requested entity already exists");

	fn respond(&self) -> Response {
		let Self(code, status, message) = self;
		Self::with_body(
			*code,
			json!({ "code": code, "message": message, "status": status }),
		)
	}

	fn with_body(code: u16, error: Json) -> Response {
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(code))
	}
}

impl GoogleGroupsMock {
	const KILN: &'static str = "01abckiln";
	/// Whose members the account may not see.
	const CLOSED: &'static str = "01abcclosed";
	const CUSTOMER: &'static str = "C046psxkn";
	/// The most on a page, the service being free to give fewer than asked for.
	const PAGE: usize = 2;
	const TAG: &'static str = r#"customer="C046psxkn" verbs=[
		"google_groups/groups", "google_groups/group",
		"google_groups/members", "google_groups/search",
		"google_groups/add-member", "google_groups/set-role",
		"google_groups/remove-member"
	]"#;

	fn new() -> Self {
		// v1/groups
		let group = |id: &str, address: &str, name: &str, labels: &[&str]| {
			let labels = ["discussion_forum"]
				.iter()
				.chain(labels)
				.map(|label| {
					(
						format!("cloudidentity.googleapis.com/groups.{label}"),
						json!(""),
					)
				})
				.collect::<serde_json::Map<_, _>>();
			json!({
				"name": format!("groups/{id}"),
				"groupKey": {"id": address},
				"parent": format!("customers/{}", Self::CUSTOMER),
				"displayName": name,
				"createTime": "2026-03-01T09:00:00.123456Z",
				"updateTime": "2026-03-02T09:00:00Z",
				"labels": labels,
			})
		};
		let mut kiln = group(Self::KILN, "kiln@example.com", "Kiln team", &[]);
		kiln["description"] = json!("Who fires what, and when");
		kiln["additionalGroupKeys"] = json!([{"id": "firing@example.com"}]);
		let mut state = GroupsState {
			groups: vec![
				group("01abcall", "all@example.com", "Everybody", &["dynamic"]),
				group("01abckeys", "keys@example.com", "Keys", &[
					"security", "locked",
				]),
				kiln,
				group("01abcnews", "news@example.com", "News", &[]),
				group("01abcwheel", "wheel@example.com", "Wheel", &[]),
				group(Self::CLOSED, "closed@example.com", "Closed", &[]),
				// mapped from another directory, so its parent is no customer
				json!({
					"name": "groups/01abcmapped",
					"groupKey": {
						"id": "glaze-crew",
						"namespace": "identitysources/kilnworks",
					},
					"parent": "identitysources/kilnworks",
					"displayName": "Glaze crew",
					"labels": {"system/groups/external": ""},
				}),
			],
			members: Vec::new(),
			written: Vec::new(),
			is_slow: false,
			refused: None,
		};
		// v1/groups.memberships
		for group in ["01abcall", "01abckeys", "01abcnews", "01abcwheel"] {
			state.join(group, "ann@example.com", &["MEMBER"]);
		}
		state.join(Self::KILN, "ann@example.com", &["MEMBER", "OWNER"]);
		state.join(Self::KILN, "bo.o'brien@example.com", &["MEMBER"]);
		state.join(Self::KILN, "wheel@example.com", &["MEMBER"]);
		state.join(Self::KILN, "cam@example.com", &["MANAGER", "MEMBER"]);
		state.join(Self::KILN, "tablet@example.com", &["MEMBER"]);
		state.join(Self::CLOSED, "ann@example.com", &["MEMBER"]);
		for (address, field, value) in [
			("wheel@example.com", "type", json!("GROUP")),
			("bo.o'brien@example.com", "deliverySetting", json!("DIGEST")),
			(
				"bo.o'brien@example.com",
				"roles",
				json!([{
					"name": "MEMBER",
					"expiryDetail": {"expireTime": "2026-12-31T00:00:00Z"},
				}]),
			),
			("tablet@example.com", "type", json!("CHROME_OS_DEVICE")),
			("tablet@example.com", "deliverySetting", json!("NONE")),
		] {
			state.member(Self::KILN, address).unwrap()[field] = value;
		}
		Self(Arc::new(Mutex::new(state)))
	}

	fn state(&self) -> MutexGuard<'_, GroupsState> { self.0.lock().unwrap() }

	/// The roles held in the kiln's group.
	fn roles(&self, address: &str) -> Option<Vec<String>> {
		self.state().member(Self::KILN, address).map(|member| {
			member["roles"]
				.as_array()
				.unwrap()
				.iter()
				.map(|role| role["name"].as_str().unwrap().to_string())
				.collect()
		})
	}

	/// Refuse a parameter the method does not name.
	fn only(parts: &RequestParts, names: &[&str]) -> Result<(), GroupsRefusal> {
		let is_known = parts
			.url()
			.params()
			.iter()
			.all(|param| names.contains(&param.key.as_str()));
		match is_known {
			true => Ok(()),
			false => Err(GroupsRefusal::INVALID),
		}
	}

	/// A page of `items` from the one `pageToken` names, an empty one coming
	/// after the first, since "the number of results returned may be less than
	/// this value".
	fn page(name: &str, items: Vec<Json>, parts: &RequestParts) -> Answered {
		// the most a page of whole things holds, or of a search of memberships
		let most = match parts.get_param("view") {
			Some("FULL") => 500,
			None => 1000,
			Some(_) => return Err(GroupsRefusal::INVALID),
		};
		parts
			.get_param("pageSize")
			.and_then(|size| size.parse::<usize>().ok())
			.filter(|size| (1..=most).contains(size))
			.ok_or(GroupsRefusal::INVALID)?;
		let start = match parts.get_param("pageToken") {
			Some(token) => {
				if let Some(next) = token.strip_prefix("empty-") {
					return Ok(
						json!({"nextPageToken": format!("page-{next}")}),
					);
				}
				token
					.strip_prefix("page-")
					.and_then(|token| token.parse::<usize>().ok())
					.ok_or(GroupsRefusal::INVALID)?
			}
			None => 0,
		};
		let page = items
			.iter()
			.skip(start)
			.take(Self::PAGE)
			.cloned()
			.collect::<Vec<_>>();
		let end = start + page.len();
		// an empty list is left out, as the api leaves out every default
		let mut answer = json!({});
		if !page.is_empty() {
			answer[name] = page.into();
		}
		if end < items.len() {
			let kind = if start == 0 { "empty" } else { "page" };
			answer["nextPageToken"] = format!("{kind}-{end}").into();
		}
		Ok(answer)
	}

	/// What `text`, a string of the Common Expression Language, says.
	fn unquote(text: &str) -> Result<String, GroupsRefusal> {
		let inner = text
			.strip_prefix('\'')
			.and_then(|text| text.strip_suffix('\''))
			.ok_or(GroupsRefusal::INVALID)?;
		let mut said = String::new();
		let mut chars = inner.chars();
		while let Some(char) = chars.next() {
			match char {
				'\\' => said.push(chars.next().ok_or(GroupsRefusal::INVALID)?),
				'\'' => return Err(GroupsRefusal::INVALID),
				char => said.push(char),
			}
		}
		Ok(said)
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let mut state = self.state();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let path = path.as_slice();
		let is_label = |term: &str| {
			term == "'cloudidentity.googleapis.com/groups.discussion_forum' \
			         in labels"
		};
		let method = *parts.method();
		if method != HttpMethod::Get {
			let body = match body {
				b"" => Json::Null,
				body => serde_json::from_slice(body)
					.map_err(|_| GroupsRefusal::INVALID)?,
			};
			state.written.push((method, path.join("/"), body.clone()));
			return state.write(method, path, &body);
		}
		match path {
			["oauth2", "v2", "userinfo"] => {
				Ok(json!({"id": "1100", "email": "ann@example.com"}))
			}
			["v1", "groups", "-", "memberships:searchDirectGroups"] => {
				Self::only(parts, &[
					"query",
					"pageSize",
					"pageToken",
					"orderBy",
				])?;
				let query =
					parts.get_param("query").ok_or(GroupsRefusal::INVALID)?;
				let (member, label) =
					query.split_once(" && ").ok_or(GroupsRefusal::INVALID)?;
				let member = member
					.strip_prefix("member_key_id == ")
					.filter(|_| is_label(label))
					.ok_or(GroupsRefusal::INVALID)?;
				let relations = state.relations(&Self::unquote(member)?);
				Self::page("memberships", relations, parts)
			}
			["v1", "groups:lookup"] => {
				Self::only(parts, &["groupKey.id"])?;
				let address = parts.get_param("groupKey.id");
				state
					.groups
					.iter()
					.find(|group| {
						group["groupKey"]["id"].as_str() == address
							|| group["additionalGroupKeys"][0]["id"].as_str()
								== address && address.is_some()
					})
					.map(|group| json!({ "name": group["name"] }))
					.ok_or(GroupsRefusal::NOT_FOUND)
			}
			["v1", "groups:search"] => {
				Self::only(parts, &["query", "view", "pageSize", "pageToken"])?;
				let query =
					parts.get_param("query").ok_or(GroupsRefusal::INVALID)?;
				Self::page("groups", state.search(query)?, parts)
			}
			["v1", "groups", id] => {
				Self::only(parts, &[])?;
				state.group(id)
			}
			["v1", "groups", Self::CLOSED, ..] => Err(GroupsRefusal::FORBIDDEN),
			["v1", "groups", id, "memberships"] => {
				Self::only(parts, &["view", "pageSize", "pageToken"])?;
				state.group(id)?;
				let members = state.members_of(id);
				Self::page("memberships", members, parts)
			}
			["v1", "groups", id, "memberships:lookup"] => {
				Self::only(parts, &["memberKey.id"])?;
				state.group(id)?;
				let address = parts
					.get_param("memberKey.id")
					.ok_or(GroupsRefusal::INVALID)?;
				state
					.member(id, address)
					.map(|member| json!({ "name": member["name"] }))
					.ok_or(GroupsRefusal::NOT_FOUND)
			}
			["v1", "groups", id, "memberships", member] => {
				Self::only(parts, &[])?;
				let name = format!("groups/{id}/memberships/{member}");
				state
					.members_of(id)
					.into_iter()
					.find(|member| member["name"] == name)
					.ok_or(GroupsRefusal::NOT_FOUND)
			}
			_ => Err(GroupsRefusal::NOT_FOUND),
		}
	}
}

impl GroupsState {
	fn group(&self, id: &str) -> Answered {
		self.groups
			.iter()
			.find(|group| group["name"] == format!("groups/{id}"))
			.cloned()
			.ok_or(GroupsRefusal::NOT_FOUND)
	}

	fn members_of(&self, group: &str) -> Vec<Json> {
		self.members
			.iter()
			.filter(|(id, _)| id == group)
			.map(|(_, member)| member.clone())
			.collect()
	}

	fn member(&mut self, group: &str, address: &str) -> Option<&mut Json> {
		self.members
			.iter_mut()
			.find(|(id, member)| {
				id == group && member["preferredMemberKey"]["id"] == address
			})
			.map(|(_, member)| member)
	}

	fn join(&mut self, group: &str, address: &str, roles: &[&str]) -> Json {
		let number = 1000 + self.members.len();
		let member = json!({
			"name": format!("groups/{group}/memberships/{number}"),
			"preferredMemberKey": {"id": address},
			"createTime": "2026-03-03T09:00:00Z",
			"updateTime": "2026-03-03T09:00:00Z",
			"roles": roles
				.iter()
				.map(|role| json!({"name": role}))
				.collect::<Vec<_>>(),
			"type": "USER",
			"deliverySetting": "ALL_MAIL",
		});
		self.members.push((group.into(), member.clone()));
		member
	}

	/// <https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups.memberships/searchDirectGroups#membershiprelation>,
	/// by name, those the account may not see into left out.
	fn relations(&self, address: &str) -> Vec<Json> {
		let mut relations = self
			.members
			.iter()
			.filter(|(group, member)| {
				member["preferredMemberKey"]["id"] == address
					&& group != GoogleGroupsMock::CLOSED
			})
			.map(|(group, member)| {
				let group = self.group(group).unwrap_or_default();
				let mut relation = json!({
					"membership": member["name"],
					"roles": member["roles"],
					"group": group["name"],
					"groupKey": group["groupKey"],
					"displayName": group["displayName"],
					"labels": group["labels"],
				});
				if let Some(description) = group.get("description") {
					relation["description"] = description.clone();
				}
				relation
			})
			.collect::<Vec<_>>();
		relations.sort_by_key(|one| one["displayName"].to_string());
		relations
	}

	/// By the terms of
	/// <https://docs.cloud.google.com/identity/docs/reference/rest/v1/groups/search>.
	fn search(&self, query: &str) -> Result<Vec<Json>, GroupsRefusal> {
		let mut found = self.groups.clone();
		let mut terms = query.split(" && ");
		let parent =
			format!("parent == 'customers/{}'", GoogleGroupsMock::CUSTOMER);
		if terms.next() != Some(parent.as_str()) {
			return Err(GroupsRefusal::FORBIDDEN);
		}
		for term in terms {
			if term.ends_with(" in labels") {
				let label = GoogleGroupsMock::unquote(
					term.trim_end_matches(" in labels"),
				)?;
				found.retain(|group| group["labels"].get(&label).is_some());
				continue;
			}
			let (field, text) = term
				.strip_suffix(')')
				.and_then(|term| term.split_once(".contains("))
				.ok_or(GroupsRefusal::INVALID)?;
			let text = GoogleGroupsMock::unquote(text)?;
			let pointer = match field {
				"display_name" => "/displayName",
				"group_key" => "/groupKey/id",
				_ => return Err(GroupsRefusal::INVALID),
			};
			found.retain(|group| {
				group
					.pointer(pointer)
					.and_then(Json::as_str)
					.is_some_and(|held| held.contains(&text))
			});
		}
		Ok(found)
	}

	/// The names of `roles`, each a `MembershipRole`, refused where one is
	/// named twice or is none.
	fn role_names(roles: &Json) -> Result<Vec<String>, GroupsRefusal> {
		Self::names_of(roles, |role| role["name"].as_str())
	}

	/// What `name_of` reads of each of `roles`, refused as above.
	fn names_of(
		roles: &Json,
		name_of: fn(&Json) -> Option<&str>,
	) -> Result<Vec<String>, GroupsRefusal> {
		let mut names = Vec::new();
		for role in roles.as_array().ok_or(GroupsRefusal::INVALID)? {
			let name = name_of(role)
				.filter(|name| ["OWNER", "MANAGER", "MEMBER"].contains(name))
				.filter(|name| !names.contains(&name.to_string()))
				.ok_or(GroupsRefusal::INVALID)?;
			names.push(name.to_string());
		}
		Ok(names)
	}

	fn write(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		body: &Json,
	) -> Answered {
		if let Some(code) = self.refused {
			return Ok(json!({
				"done": true,
				"error": {"code": code, "message": "Not this one."},
			}));
		}
		// "If done == false, neither error nor response is set"
		let is_slow = self.is_slow;
		let done = |response: Json| match is_slow {
			true => json!({"name": "operations/1"}),
			false => json!({"done": true, "response": response}),
		};
		match (method, path) {
			(HttpMethod::Post, ["v1", "groups", id, "memberships"]) => {
				self.group(id)?;
				let address = body["preferredMemberKey"]["id"]
					.as_str()
					.ok_or(GroupsRefusal::INVALID)?;
				let roles = Self::role_names(&body["roles"])?;
				if !roles.contains(&"MEMBER".to_string()) {
					return Err(GroupsRefusal::INVALID);
				}
				if self.member(id, address).is_some() {
					return Err(GroupsRefusal::EXISTS);
				}
				let roles =
					roles.iter().map(String::as_str).collect::<Vec<_>>();
				let mut member = self.join(id, address, &roles);
				member["@type"] = json!(
					"type.googleapis.com/google.apps.cloudidentity.groups.v1.Membership"
				);
				Ok(done(member))
			}
			(HttpMethod::Post, ["v1", "groups", id, "memberships", act]) => {
				let member = act
					.strip_suffix(":modifyMembershipRoles")
					.ok_or(GroupsRefusal::NOT_FOUND)?;
				let name = format!("groups/{id}/memberships/{member}");
				let added = match body.get("addRoles") {
					Some(roles) => Self::role_names(roles)?,
					None => Vec::new(),
				};
				// names alone, where `addRoles` holds whole roles
				let removed = match body.get("removeRoles") {
					Some(roles) => Self::names_of(roles, Json::as_str)?,
					None => Vec::new(),
				};
				let member = self
					.members
					.iter_mut()
					.map(|(_, member)| member)
					.find(|member| member["name"] == name)
					.ok_or(GroupsRefusal::NOT_FOUND)?;
				let mut held = Self::role_names(&member["roles"])?;
				// stricter than the page, which says nothing of a role that is
				// held already or is not held
				let is_refused = (added.is_empty() && removed.is_empty())
					|| removed.contains(&"MEMBER".to_string())
					|| added.iter().any(|role| held.contains(role))
					|| removed.iter().any(|role| !held.contains(role));
				if is_refused {
					return Err(GroupsRefusal::INVALID);
				}
				held.retain(|role| !removed.contains(role));
				held.extend(added);
				member["roles"] = held
					.iter()
					.map(|role| json!({"name": role}))
					.collect::<Vec<_>>()
					.into();
				Ok(json!({ "membership": member }))
			}
			(
				HttpMethod::Delete,
				["v1", "groups", id, "memberships", member],
			) => {
				let name = format!("groups/{id}/memberships/{member}");
				let before = self.members.len();
				self.members.retain(|(_, member)| member["name"] != name);
				match self.members.len() < before {
					true => Ok(done(json!({
						"@type": "type.googleapis.com/google.protobuf.Empty",
					}))),
					false => Err(GroupsRefusal::NOT_FOUND),
				}
			}
			_ => Err(GroupsRefusal::NOT_FOUND),
		}
	}
}

impl VendorMock for GoogleGroupsMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let mock = self.clone();
		Box::pin(async move {
			let is_known = request
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				return mock
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match mock.reply(&parts, &body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// No page names a quota, so one spent is not answered here. A refused
	/// scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let reason = |code: u16, status: &str, message: &str, reason: &str| {
			GroupsRefusal::with_body(
				code,
				json!({
					"code": code, "status": status, "message": message,
					"details": [{
						"@type": "type.googleapis.com/google.rpc.ErrorInfo",
						"reason": reason,
						"domain": "googleapis.com",
					}],
				}),
			)
		};
		match refusal {
			MockRefusal::LapsedToken => reason(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
				"ACCESS_TOKEN_EXPIRED",
			),
			MockRefusal::RefusedScope => reason(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
				"ACCESS_TOKEN_SCOPE_INSUFFICIENT",
			),
			MockRefusal::Forbidden => GroupsRefusal::FORBIDDEN.respond(),
			MockRefusal::Throttled { .. } => reason(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Queries'",
				"RATE_LIMIT_EXCEEDED",
			),
			MockRefusal::NotFound => GroupsRefusal::NOT_FOUND.respond(),
			MockRefusal::Unavailable => GroupsRefusal(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			)
			.respond(),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	/// The Cloud Identity API tells of no changes.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the groups, their account and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleGroupsMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleGroups account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// Ask the scene's router, as its owner does.
async fn ask(scene: &MockScene, request: Request) -> Result<Json> {
	let router = scene
		.world()
		.with_state::<Query<Entity, With<Router>>, _>(|routers| {
			routers.iter().next()
		})
		.await
		.ok_or_else(|| bevyhow!("the scene has no router"))?;
	scene
		.world()
		.entity(router)
		.exchange(request)
		.await
		.into_result()
		.await?
		.json()
		.await
}

/// The kind of the failure `answer` is.
fn failed<T>(answer: Result<T>) -> ApiFailureKind {
	let Err(err) = answer else {
		panic!("it was answered");
	};
	err.downcast_ref::<ApiError>()
		.unwrap_or_else(|| panic!("no failure of Google's: {err}"))
		.failure
		.kind
}

#[beet::test(timeout_ms = 60_000)]
async fn reads_conform() {
	let tag = GoogleGroupsMock::TAG;
	with_scene(&GoogleGroupsMock::new(), tag, |scene| async move {
		let google = scene.own::<GoogleGroupsClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		// 1. one of each way a thing is read
		checks
			.read("google_groups/group", || {
				let google = google.clone();
				Box::pin(async move { google.group("kiln@example.com").await })
			})
			.await?;
		checks
			.read("google_groups/members", || {
				let google = google.clone();
				Box::pin(async move { google.members("01abckiln", None).await })
			})
			.await?;
		// 2. each listing to its end, the account's own groups by name and
		// the one it may not see into left out
		let groups = checks
			.pages("google_groups/groups", |page| {
				let google = google.clone();
				Box::pin(async move { google.groups(None, page).await })
			})
			.await?;
		groups
			.iter()
			.map(|group| (group.address.as_str(), group.role))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("all@example.com", Some(GroupRole::Member)),
				("keys@example.com", Some(GroupRole::Member)),
				("kiln@example.com", Some(GroupRole::Owner)),
				("news@example.com", Some(GroupRole::Member)),
				("wheel@example.com", Some(GroupRole::Member)),
			]);
		groups[0].traits.clone().xpect_eq(vec![GroupTrait::Dynamic]);
		groups[1]
			.traits
			.clone()
			.xpect_eq(vec![GroupTrait::Locked, GroupTrait::Security]);
		let members = checks
			.pages("google_groups/members", |page| {
				let google = google.clone();
				Box::pin(async move {
					google.members("kiln@example.com", page).await
				})
			})
			.await?;
		members
			.iter()
			.map(|one| (one.address.as_str(), one.role, one.kind, one.delivery))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				(
					"ann@example.com",
					GroupRole::Owner,
					GroupMemberKind::User,
					Some(GroupDelivery::Each),
				),
				(
					"bo.o'brien@example.com",
					GroupRole::Member,
					GroupMemberKind::User,
					Some(GroupDelivery::Digest),
				),
				(
					"wheel@example.com",
					GroupRole::Member,
					GroupMemberKind::Group,
					Some(GroupDelivery::Each),
				),
				(
					"cam@example.com",
					GroupRole::Manager,
					GroupMemberKind::User,
					Some(GroupDelivery::Each),
				),
				(
					"tablet@example.com",
					GroupRole::Member,
					GroupMemberKind::Other,
					Some(GroupDelivery::None),
				),
			]);
		members[1]
			.until
			.unwrap()
			.format_iso8601_secs()
			.as_str()
			.xpect_eq("2026-12-31T00:00:00Z");
		members[0].until.xpect_none();
		let found = checks
			.pages("google_groups/search", |page| {
				let google = google.clone();
				Box::pin(async move { google.search(default(), page).await })
			})
			.await?;
		found.len().xpect_eq(6);
		// 3. a group of another directory is of no organization
		google.group("01abcmapped").await?.customer.xpect_none();
		OK
	})
	.await;
}

/// The routes, a group by its other address, and somebody whose address would
/// end the quotes it is put in.
#[beet::test]
async fn answers_as_routes() {
	let tag = GoogleGroupsMock::TAG;
	with_scene(&GoogleGroupsMock::new(), tag, |scene| async move {
		let get = |path: &'static str| ask(&scene, Request::get(path));
		let group = get("google_groups/group/firing@example.com").await?;
		group["id"].xpect_eq(json!("01abckiln"));
		group["address"].xpect_eq(json!("kiln@example.com"));
		group["aliases"].xpect_eq(json!(["firing@example.com"]));
		group["customer"].xpect_eq(json!("C046psxkn"));
		group["description"].xpect_eq(json!("Who fires what, and when"));
		let groups = ask(
			&scene,
			Request::get("google_groups/groups")
				.with_param("member", "bo.o'brien@example.com"),
		)
		.await?;
		groups["items"][0]["name"].xpect_eq(json!("Kiln team"));
		groups["items"].as_array().unwrap().len().xpect_eq(1);
		get("google_groups/members/kiln@example.com").await?["items"][0]
			["role"]
			.xpect_eq(json!("owner"));
		let found = get("google_groups/search?name=Kiln&address=kiln").await?;
		found["items"][0]["id"].xpect_eq(json!("01abckiln"));
		found["items"].as_array().unwrap().len().xpect_eq(1);
		get("google_groups/search?name=Kiln&address=news").await?["items"]
			.as_array()
			.unwrap()
			.len()
			.xpect_eq(0);
		// what is no group, and one that may not be seen into
		get("google_groups/group/a%20b").await.xpect_err();
		get("google_groups/members/closed@example.com")
			.await
			.xpect_err();
		OK
	})
	.await;
}

/// The one read that needs the organization says so.
#[beet::test]
async fn a_search_needs_its_organization() {
	with_scene(&GoogleGroupsMock::new(), "", |scene| async move {
		scene
			.own::<GoogleGroupsClient>()
			.await?
			.search(default(), None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("google_groups/group");
		OK
	})
	.await;
}

/// The whole of each change, by its route, and what is sent for it.
#[beet::test]
async fn changes_who_is_in_a_group() {
	let mock = GoogleGroupsMock::new();
	let google = mock.clone();
	let tag = GoogleGroupsMock::TAG;
	with_scene(&mock, tag, |scene| async move {
		let post = |path: &'static str| ask(&scene, Request::post(path));
		let dee = "dee@example.com";
		// 1. in, as a member, and once more
		let added =
			post("google_groups/add-member/kiln@example.com/dee@example.com")
				.await?;
		added.xpect_eq(json!({
			"group": "01abckiln", "address": dee, "role": "member",
			"is_pending": false,
		}));
		google.roles(dee).xpect_eq(Some(vec!["MEMBER".into()]));
		post("google_groups/add-member/kiln@example.com/dee@example.com")
			.await?["role"]
			.xpect_eq(json!("member"));
		google.state().written.len().xpect_eq(1);
		// 2. there already, and not as asked
		post(
			"google_groups/add-member/kiln@example.com/dee@example.com?role=owner",
		)
		.await
		.unwrap_err()
		.to_string()
		.xpect_contains("google_groups/set-role");
		google.state().written.len().xpect_eq(1);
		// 3. up, across, and down again
		for (role, held) in [
			("manager", vec!["MEMBER", "MANAGER"]),
			("owner", vec!["MEMBER", "OWNER"]),
			("owner", vec!["MEMBER", "OWNER"]),
			("member", vec!["MEMBER"]),
		] {
			ask(
				&scene,
				Request::post(
					"google_groups/set-role/kiln@example.com/dee@example.com",
				)
				.with_param("role", role),
			)
			.await?["role"]
				.xpect_eq(json!(role));
			google
				.roles(dee)
				.xpect_eq(Some(held.into_iter().map(String::from).collect()));
		}
		google.state().written.len().xpect_eq(4);
		// 4. out, and out again
		for _ in 0..2 {
			post(
				"google_groups/remove-member/kiln@example.com/dee@example.com",
			)
			.await?["role"]
				.xpect_eq(Json::Null);
			google.roles(dee).xpect_none();
		}
		google.state().written.len().xpect_eq(5);
		// 5. in as an owner, which is two roles
		post("google_groups/add-member/01abckiln/dee@example.com?role=owner")
			.await?;
		google
			.roles(dee)
			.xpect_eq(Some(vec!["MEMBER".into(), "OWNER".into()]));
		OK
	})
	.await;
}

/// Nobody is taken for somebody else, and a group that is not there is no
/// group with nobody in it.
#[beet::test]
async fn tells_what_is_not_there() {
	let mock = GoogleGroupsMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let groups = scene.own::<GoogleGroupsClient>().await?;
		let (kiln, dee) = ("kiln@example.com", "dee@example.com");
		for group in ["nobody@example.com", "01abcnothere"] {
			failed(groups.group(group).await)
				.xpect_eq(ApiFailureKind::NotFound);
			failed(groups.remove_member(group, dee).await)
				.xpect_eq(ApiFailureKind::NotFound);
			failed(groups.add_member(group, dee, None).await)
				.xpect_eq(ApiFailureKind::NotFound);
		}
		groups
			.set_role(kiln, dee, GroupRole::Owner)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("google_groups/add-member");
		groups.add_member(kiln, "Dee", None).await.xpect_err();
		failed(groups.add_member("closed@example.com", dee, None).await)
			.xpect_eq(ApiFailureKind::Forbidden);
		google.state().written.len().xpect_eq(0);
		OK
	})
	.await;
}

/// Google may refuse within a success, or take what it has not yet done.
#[beet::test]
async fn reads_what_became_of_an_act() {
	let mock = GoogleGroupsMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let groups = scene.own::<GoogleGroupsClient>().await?;
		let (kiln, dee) = ("kiln@example.com", "dee@example.com");
		google.state().refused = Some(7);
		failed(groups.add_member(kiln, dee, None).await)
			.xpect_eq(ApiFailureKind::Forbidden);
		failed(groups.remove_member(kiln, "cam@example.com").await)
			.xpect_eq(ApiFailureKind::Forbidden);
		google.state().refused = None;
		google.state().is_slow = true;
		groups
			.add_member(kiln, dee, None)
			.await?
			.is_pending
			.xpect_true();
		// a role is changed at once
		groups
			.set_role(kiln, dee, GroupRole::Manager)
			.await?
			.is_pending
			.xpect_false();
		groups
			.remove_member(kiln, dee)
			.await?
			.is_pending
			.xpect_true();
		OK
	})
	.await;
}

/// However its replies are spoiled, an act that was done is told as done.
#[beet::test(timeout_ms = 60_000)]
async fn acts_settle() {
	let mock = GoogleGroupsMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let groups = scene.own::<GoogleGroupsClient>().await?;
		let checks = ContractChecks::new(&scene.mock);
		let kiln = GoogleGroupsMock::KILN;
		let person = |act: usize| format!("act{act}@example.com");
		checks
			.settles(
				"google_groups/add-member",
				|_| Box::pin(async { OK }),
				|act| {
					let groups = groups.clone();
					Box::pin(async move {
						groups.add_member(kiln, &person(act), None).await
					})
				},
				|act| {
					let is_in = google.roles(&person(act)).is_some();
					Box::pin(async move { is_in.xok() })
				},
			)
			.await?;
		let join = |act: usize| -> Reply {
			google.state().join(kiln, &person(act), &["MEMBER"]);
			Box::pin(async { OK })
		};
		checks
			.settles(
				"google_groups/set-role",
				join,
				|act| {
					let groups = groups.clone();
					Box::pin(async move {
						groups
							.set_role(kiln, &person(act), GroupRole::Manager)
							.await
					})
				},
				|act| {
					let is_raised = google
						.roles(&person(act))
						.is_some_and(|roles| roles.len() == 2);
					Box::pin(async move { is_raised.xok() })
				},
			)
			.await?;
		checks
			.settles(
				"google_groups/remove-member",
				join,
				|act| {
					let groups = groups.clone();
					Box::pin(async move {
						groups.remove_member(kiln, &person(act)).await
					})
				},
				|act| {
					let is_out = google.roles(&person(act)).is_none();
					Box::pin(async move { is_out.xok() })
				},
			)
			.await
	})
	.await;
}

/// What whoever is asked to consent is told.
#[beet::test]
async fn shows_what_it_would_do() {
	with_scene(&GoogleGroupsMock::new(), "", |scene| async move {
		let tag = scene
			.world()
			.with_state::<Query<Entity, With<GoogleGroupsClient>>, _>(|query| {
				query.iter().next()
			})
			.await
			.unwrap();
		let tag = scene.world().entity(tag);
		let request = |group: &str, member: &str| {
			Request::post("act")
				.with_param("group", group)
				.with_param("member", member)
		};
		let add = |request: Request| {
			tag.call_detached(
				GoogleGroupsAddMember::describe.into_action(),
				request,
			)
		};
		let kiln = "kiln@example.com";
		add(request(kiln, "dee@example.com")).await?.xpect_eq(
			"`dee@example.com`, a member of Kiln team <kiln@example.com> from \
			 now",
		);
		add(request("keys@example.com", "dee@example.com")
			.with_param("role", "owner"))
		.await?
		.xpect_eq(
			"`dee@example.com`, an owner of the security group Keys \
			 <keys@example.com> from now",
		);
		add(request(kiln, "cam@example.com")).await?.xpect_eq(
			"nothing, `cam@example.com` being a manager of Kiln team \
			 <kiln@example.com>",
		);
		tag.call_detached(
			GoogleGroupsSetRole::describe.into_action(),
			request(kiln, "cam@example.com").with_param("role", "owner"),
		)
		.await?
		.xpect_eq(
			"`cam@example.com`, now a manager and then an owner of Kiln team \
			 <kiln@example.com>",
		);
		tag.call_detached(
			GoogleGroupsRemoveMember::describe.into_action(),
			request(kiln, "ann@example.com"),
		)
		.await?
		.xpect_eq(
			"`ann@example.com`, now an owner of Kiln team \
			 <kiln@example.com>, out of it",
		);
		OK
	})
	.await;
}

/// A sign in that may only read is asked for no more, and one that may write
/// reads too.
#[beet::test]
fn asks_for_the_least() {
	let scope = |name: &str| {
		ScopeSet::parse(&format!(
			"https://www.googleapis.com/auth/cloud-identity.{name}"
		))
	};
	for need in GoogleGroups::scopes() {
		let is_act = ["add-member", "set-role", "remove-member"]
			.iter()
			.any(|act| need.used_by.ends_with(act));
		need.is_met(&scope("groups.readonly")).xpect_eq(!is_act);
		need.is_met(&scope("groups")).xpect_true();
	}
}
