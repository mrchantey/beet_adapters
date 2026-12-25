//! [`GoogleContactsMock`], answering as the
//! [reference](https://developers.google.com/people/api/rest/v1/people) has
//! each method. The form of a refusal's body beyond its reason is `assumed`.
use super::api::*;
use super::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The contacts a pottery's owner keeps.
#[derive(Clone)]
struct GoogleContactsMock(Arc<Mutex<PeopleState>>);

struct PeopleState {
	/// As Google holds them, the earliest changed first.
	people: Vec<Json>,
	/// What a sync tells, in the order it happened.
	log: Vec<Json>,
	/// Counts the writes, which makes each contact's `etag`.
	writes: usize,
	/// How many updates to come another's change is to get in before.
	races: usize,
	/// Whether the next first page holds nobody, with more to come.
	is_gap_due: bool,
}

/// A status, its reason and its message.
#[derive(Debug, Clone, Copy)]
struct PeopleRefusal(u16, &'static str, &'static str);

type Answered = Result<Json, PeopleRefusal>;

impl PeopleRefusal {
	const NOT_FOUND: Self =
		Self(404, "notFound", "Requested entity was not found.");
	const STALE: Self = Self(
		400,
		"failedPrecondition",
		"Request person.etag is different than the current person.etag.",
	);

	const fn invalid(message: &'static str) -> Self {
		Self(400, "badRequest", message)
	}

	fn respond(&self) -> Response {
		let Self(code, reason, message) = self;
		Self::with_body(
			*code,
			json!({
				"code": code, "message": message,
				"errors": [{ "reason": reason, "message": message }],
			}),
		)
	}

	fn with_body(code: u16, error: Json) -> Response {
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(code))
	}
}

impl PeopleState {
	/// Fields a contact has one of at most.
	const SINGLE: [&'static str; 4] =
		["names", "biographies", "birthdays", "genders"];

	/// Keep `person` as changed now, answering it.
	fn keep(&mut self, mut person: Json) -> Json {
		self.writes += 1;
		let id = person["resourceName"].clone();
		// each write a moment after the last
		let now = Timestamp::now()
			+ Duration::from_millis(u64::try_from(self.writes).unwrap());
		person["etag"] = format!("%person-{}", self.writes).into();
		person["metadata"] = json!({
			"sources": [{
				"type": "CONTACT",
				"id": id.as_str().unwrap().trim_start_matches("people/c"),
				"etag": format!("#source-{}", self.writes),
				"updateTime": now.format_iso8601(),
			}],
			"objectType": "PERSON",
		});
		self.people.retain(|held| held["resourceName"] != id);
		self.people.push(person.clone());
		self.log.push(person.clone());
		person
	}

	fn find(&self, id: &str) -> Result<Json, PeopleRefusal> {
		let name = format!("people/{id}");
		self.people
			.iter()
			.find(|person| person["resourceName"] == name)
			.cloned()
			.ok_or(PeopleRefusal::NOT_FOUND)
	}

	/// Put `fields` of `body` in `person`, whole.
	fn write(
		person: &mut Json,
		body: &Json,
		fields: &[&str],
	) -> Result<(), PeopleRefusal> {
		for field in fields {
			let mut items =
				body[*field].as_array().cloned().unwrap_or_default();
			if Self::SINGLE.contains(field) && items.len() > 1 {
				return Err(PeopleRefusal::invalid(
					"A contact has one of this field.",
				));
			}
			for item in &mut items {
				let Some(item) = item.as_object_mut() else {
					return Err(PeopleRefusal::invalid(
						"An item is no object.",
					));
				};
				// "Output only", so ignored
				for output in ["formattedType", "canonicalForm"] {
					item.remove(output);
				}
				if *field == "names" {
					item.remove("displayName");
				}
			}
			person[*field] = items.into();
		}
		Ok(())
	}

	fn create(&mut self, body: &Json) -> Answered {
		let mut person =
			json!({ "resourceName": format!("people/c9{}", self.writes) });
		let fields = body
			.as_object()
			.ok_or(PeopleRefusal::invalid("No person."))?
			.keys()
			.map(String::as_str)
			.collect::<Vec<_>>();
		Self::write(&mut person, body, &fields)?;
		Ok(self.keep(person))
	}

	fn update(&mut self, id: &str, mask: &str, body: &Json) -> Answered {
		let mut person = self.find(id)?;
		if self.races > 0 {
			self.races -= 1;
			person["emailAddresses"] =
				json!([{ "value": "raced@example.com" }]);
			person = self.keep(person);
		}
		let source = body["metadata"]["sources"]
			.as_array()
			.into_iter()
			.flatten()
			.find(|source| source["type"] == "CONTACT")
			.ok_or(PeopleRefusal::invalid("No contact source."))?;
		if source["etag"] != person["metadata"]["sources"][0]["etag"] {
			return Err(PeopleRefusal::STALE);
		}
		let fields = mask.split(',').collect::<Vec<_>>();
		if fields.iter().any(|field| {
			!GoogleContactsMock::FIELDS.contains(field) || *field == "metadata"
		}) {
			return Err(PeopleRefusal::invalid("updatePersonFields"));
		}
		Self::write(&mut person, body, &fields)?;
		Ok(self.keep(person))
	}
}

impl GoogleContactsMock {
	/// The most on a page, "the number of connections to include" being no
	/// promise of as many.
	const PAGE: usize = 2;
	/// The most addresses, or numbers, of one contact a listing holds.
	const LISTED: usize = 100;
	const FIELDS: [&'static str; 6] = [
		"metadata",
		"names",
		"emailAddresses",
		"phoneNumbers",
		"organizations",
		"userDefined",
	];
	/// With two of each, the second first.
	const MANY: &'static str = "c1002";
	/// With a name in one piece.
	const WHOLE: &'static str = "c1003";
	/// With nothing at all.
	const BARE: &'static str = "c1004";
	/// A profile, which is nobody's contact.
	const PROFILE: &'static str = "1100";
	const TAG: &'static str =
		r#"verbs=["contacts", "contacts/create", "contacts/update"]"#;

	fn new() -> Self {
		let person = |id: &str, day: u8, fields: Json| {
			let mut person = fields;
			person["resourceName"] = format!("people/{id}").into();
			person["etag"] = format!("%{id}").into();
			person["metadata"] = json!({
				"sources": [{
					"type": "CONTACT",
					"id": id.trim_start_matches('c'),
					"etag": format!("#{id}"),
					"updateTime":
						format!("2026-03-0{day}T09:00:00.123456789Z"),
				}],
				"objectType": "PERSON",
			});
			person
		};
		Self(Arc::new(Mutex::new(PeopleState {
			people: vec![
				person(
					"c1001",
					1,
					json!({
						"names": [{"givenName": "Ann", "familyName": "Ash"}],
						"emailAddresses": [{"value": "Ann@Example.com"}],
					}),
				),
				person(
					Self::MANY,
					2,
					json!({
						"names": [{
							"givenName": "Robin", "familyName": "Reed",
							"middleName": "Jay",
							"unstructuredName": "Robin Jay Reed",
						}],
						"emailAddresses": [
							{"value": "robin@example.net", "type": "home"},
							{
								"value": "robin@example.com", "type": "work",
								"metadata": {"sourcePrimary": true},
							},
						],
						"phoneNumbers": [
							{"value": "0255501111", "type": "home"},
							{
								"value": "0255502222", "type": "mobile",
								"metadata": {"sourcePrimary": true},
							},
						],
						"organizations": [{
							"name": "Reed & Co", "title": "Potter",
						}],
						"userDefined": [
							{"key": "Kiln", "value": "north"},
							{"key": "Glaze", "value": "ash"},
							{"key": "Kiln", "value": "south"},
						],
					}),
				),
				person(
					Self::WHOLE,
					3,
					json!({"names": [{"unstructuredName": "The Clay Shed"}]}),
				),
				person(Self::BARE, 4, json!({})),
				person("c1005", 5, json!({"names": [{"givenName": "Kit"}]})),
			],
			log: Vec::new(),
			writes: 0,
			races: 0,
			is_gap_due: false,
		})))
	}

	fn state(&self) -> MutexGuard<'_, PeopleState> { self.0.lock().unwrap() }

	/// `person` as answered to a mask: only what it names, each field that is
	/// not empty having one that is primary.
	fn shown(person: &Json, mask: &str) -> Answered {
		let mut shown = json!({
			"resourceName": person["resourceName"], "etag": person["etag"],
		});
		for field in mask.split(',') {
			if !Self::FIELDS.contains(&field) {
				return Err(PeopleRefusal::invalid("personFields"));
			}
			if field == "metadata" {
				shown[field] = person[field].clone();
				continue;
			}
			let mut items =
				person[field].as_array().cloned().unwrap_or_default();
			// an empty list is left out
			if items.is_empty() {
				continue;
			}
			let first = items
				.iter()
				.position(|item| item["metadata"]["sourcePrimary"] == true)
				.unwrap_or(0);
			items[first]["metadata"]["primary"] = true.into();
			for item in &mut items {
				if field == "names" {
					let part = |key: &str| item[key].as_str();
					let parts = [
						part("givenName"),
						part("middleName"),
						part("familyName"),
					]
					.into_iter()
					.flatten()
					.collect::<Vec<_>>()
					.join(" ");
					item["displayName"] = part("unstructuredName")
						.map(ToString::to_string)
						.unwrap_or(parts)
						.into();
				}
			}
			shown[field] = items.into();
		}
		Ok(shown)
	}

	/// The parameters that must match from one call to the next.
	fn asked(parts: &RequestParts) -> String {
		[
			"personFields",
			"pageSize",
			"sortOrder",
			"sources",
			"requestSyncToken",
		]
		.map(|name| parts.get_param(name).unwrap_or_default().to_string())
		.join("|")
	}

	/// The number in a token of `kind` that this same request was given.
	fn place(
		parts: &RequestParts,
		name: &str,
	) -> Result<Option<usize>, PeopleRefusal> {
		let Some(token) = parts.get_param(name) else {
			return Ok(None);
		};
		token
			.split_once('~')
			.filter(|(_, asked)| *asked == Self::asked(parts))
			.and_then(|(place, _)| place.parse().ok())
			.map(Some)
			.ok_or(PeopleRefusal::invalid("All parameters must match."))
	}

	/// As [`shown`](Self::shown), the long fields cut as a listing has them.
	fn listed(person: &Json, mask: &str) -> Answered {
		let mut shown = Self::shown(person, mask)?;
		for field in ["emailAddresses", "phoneNumbers"] {
			if let Some(items) = shown[field].as_array_mut() {
				items.truncate(Self::LISTED);
			}
		}
		Ok(shown)
	}

	fn list(
		state: &mut PeopleState,
		parts: &RequestParts,
		mask: &str,
	) -> Answered {
		let is_sync = parts.get_param("requestSyncToken") == Some("true");
		// 1. everyone, or whoever changed since a token
		let mut people = match Self::place(parts, "syncToken")? {
			Some(since) => state.log[since..].to_vec(),
			None => state.people.clone(),
		};
		match parts.get_param("sortOrder") {
			None | Some("LAST_MODIFIED_ASCENDING") => {}
			Some("LAST_MODIFIED_DESCENDING") => people.reverse(),
			_ => return Err(PeopleRefusal::invalid("sortOrder")),
		}
		// 2. a page of them
		let token = Self::place(parts, "pageToken")?;
		let start = token.unwrap_or(0);
		let is_gap = token.is_none() && std::mem::take(&mut state.is_gap_due);
		let size = if is_gap { 0 } else { Self::PAGE };
		let end = people.len().min(start + size);
		let page = people[start..end]
			.iter()
			.map(|person| Self::listed(person, mask))
			.collect::<Result<Vec<_>, _>>()?;
		let mut answer = json!({ "totalItems": people.len() });
		if !page.is_empty() {
			answer["connections"] = page.into();
		}
		// 3. and what comes next
		let asked = Self::asked(parts);
		if end < people.len() {
			answer["nextPageToken"] = format!("{end}~{asked}").into();
		} else if is_sync {
			answer["nextSyncToken"] =
				format!("{}~{asked}", state.log.len()).into();
		}
		Ok(answer)
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Answered {
		let mut state = self.state();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		if path == ["oauth2", "v2", "userinfo"] {
			return Ok(json!({"id": "1100", "email": "ann@example.com"}));
		}
		let mask = parts
			.get_param("personFields")
			.ok_or(PeopleRefusal::invalid("personFields is required."))?
			.to_string();
		// a profile's own data would be merged in
		if parts.get_param("sources") != Some("READ_SOURCE_TYPE_CONTACT") {
			return Err(PeopleRefusal::invalid("sources"));
		}
		let body = || {
			serde_json::from_slice::<Json>(body)
				.map_err(|_| PeopleRefusal::invalid("No person."))
		};
		match (*parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["v1", "people", "me", "connections"]) => {
				Self::list(&mut state, parts, &mask)
			}
			(HttpMethod::Get, ["v1", "people:batchGet"]) => {
				let name = parts
					.get_param("resourceNames")
					.ok_or(PeopleRefusal::invalid("resourceNames"))?;
				let person = state.find(name.trim_start_matches("people/"))?;
				Ok(json!({ "responses": [{
					"requestedResourceName": name,
					"person": Self::shown(&person, &mask)?,
					"status": {},
				}]}))
			}
			(HttpMethod::Get, ["v1", "people", Self::PROFILE]) => Ok(json!({
				"resourceName": "people/1100", "etag": "%profile",
				"metadata": {"sources": []},
			})),
			(HttpMethod::Get, ["v1", "people", id]) => {
				// no page says whether this cuts them too
				Self::listed(&state.find(id)?, &mask)
			}
			(HttpMethod::Post, ["v1", "people:createContact"]) => {
				Self::shown(&state.create(&body()?)?, &mask)
			}
			(HttpMethod::Patch, ["v1", "people", act]) => {
				let id = act
					.strip_suffix(":updateContact")
					.ok_or(PeopleRefusal::NOT_FOUND)?;
				let update = parts
					.get_param("updatePersonFields")
					.ok_or(PeopleRefusal::invalid("updatePersonFields"))?;
				Self::shown(&state.update(id, update, &body()?)?, &mask)
			}
			_ => Err(PeopleRefusal::NOT_FOUND),
		}
	}
}

impl VendorMock for GoogleContactsMock {
	fn install(&self, app: &mut App) {
		app.add_plugins(crate::plugin::GooglePlugin);
	}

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

	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let detail = |code: u16, status: &str, message: &str, reason: &str| {
			PeopleRefusal::with_body(
				code,
				json!({
					"code": code, "status": status, "message": message,
					"details": [{
						"@type": "type.googleapis.com/google.rpc.ErrorInfo",
						"reason": reason, "domain": "googleapis.com",
					}],
				}),
			)
		};
		match refusal {
			MockRefusal::LapsedToken => detail(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
				"ACCESS_TOKEN_EXPIRED",
			),
			MockRefusal::RefusedScope => detail(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
				"ACCESS_TOKEN_SCOPE_INSUFFICIENT",
			),
			MockRefusal::Forbidden => PeopleRefusal(
				403,
				"forbidden",
				"The caller does not have permission",
			)
			.respond(),
			MockRefusal::Throttled { .. } => detail(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Critical read requests'",
				"RATE_LIMIT_EXCEEDED",
			),
			MockRefusal::NotFound => PeopleRefusal::NOT_FOUND.respond(),
			MockRefusal::Unavailable => PeopleRefusal(
				503,
				"backendError",
				"The service is currently unavailable.",
			)
			.respond(),
			// the reason is the reference's
			MockRefusal::CursorExpired => detail(
				400,
				"FAILED_PRECONDITION",
				"Sync token is expired. Clear local cache and retry call \
				 without the sync token.",
				"EXPIRED_SYNC_TOKEN",
			),
			MockRefusal::QuotaSpent => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		match event {
			MockEvent::Arrives { .. } => {
				let body = json!({"names": [{"givenName": "Wren"}]});
				state.create(&body).unwrap();
			}
			MockEvent::Changes { .. } => {
				let person = state.people[0].clone();
				state.keep(person);
			}
			MockEvent::Vanishes { .. } => {
				let gone = state.people.remove(0);
				state.log.push(json!({
					"resourceName": gone["resourceName"],
					"etag": gone["etag"],
					"metadata": {"deleted": true, "objectType": "PERSON"},
				}));
			}
		}
	}
}

// ---- its tests ----

/// Run `test` with the contacts, their account and the tag declaring `tag` too.
async fn with_scene<Fut>(
	mock: &GoogleContactsMock,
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
	<GoogleContacts account=$entity:office {tag}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

fn contact(id: &str) -> ContactId { ContactId::parse(id).unwrap() }

#[beet::test(timeout_ms = 60_000)]
async fn keeps_contacts() {
	let mock = GoogleContactsMock::new();
	let ids = ContactMockIds {
		contacts: ["c1001", "c1002", "c1003", "c1004", "c1005"]
			.map(contact)
			.to_vec(),
		archived: None,
		contact: contact("c1001"),
		email: "Ann@Example.com".into(),
		details: ContactDetails {
			given_name: Some("Wren".into()),
			family_name: Some("Hill".into()),
			display_name: None,
			email: Some("wren@example.com".into()),
			phone: Some("+61 2 5550 1234".into()),
			company_name: Some("Hill & Co".into()),
			custom_fields: [("Desk".into(), Value::Str("north".into()))].into(),
		},
	};
	with_scene(&mock, GoogleContactsMock::TAG, |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		ContactBook::run(contacts, scene.mock.clone(), ids).await
	})
	.await;
}

/// The first of each field is Google's, a name in one piece is not split, and
/// a contact with nothing is one.
#[beet::test]
async fn reads_what_a_contact_holds() {
	with_scene(&GoogleContactsMock::new(), "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let read = |id: &str| contacts.get(contact(id));
		let many = read(GoogleContactsMock::MANY).await?.unwrap();
		many.updated
			.unwrap()
			.format_iso8601_secs()
			.xpect_eq("2026-03-02T09:00:00Z");
		many.details.xpect_eq(ContactDetails {
			given_name: Some("Robin".into()),
			family_name: Some("Reed".into()),
			display_name: None,
			email: Some("robin@example.com".into()),
			phone: Some("0255502222".into()),
			company_name: Some("Reed & Co".into()),
			custom_fields: [
				("Glaze".into(), Value::Str("ash".into())),
				("Kiln".into(), Value::Str("north".into())),
			]
			.into(),
		});
		let whole = read(GoogleContactsMock::WHOLE).await?.unwrap().details;
		whole.xpect_eq(ContactDetails {
			display_name: Some("The Clay Shed".into()),
			..default()
		});
		let bare = read(GoogleContactsMock::BARE).await?.unwrap().details;
		bare.xpect_eq(ContactDetails::default());
		// a profile is no contact
		read(GoogleContactsMock::PROFILE).await?.xpect_none();
		// an address that is not the first finds its contact too
		let found = contacts.find_by_email("Robin@Example.net".into()).await?;
		found.len().xpect_eq(1);
		found[0].id.as_str().xpect_eq(GoogleContactsMock::MANY);
		OK
	})
	.await;
}

/// Each change is to the first of a field, and the rest of it is not lost.
#[beet::test]
async fn keeps_the_rest_of_a_field() {
	let mock = GoogleContactsMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let many = contact(GoogleContactsMock::MANY);
		let held = || google.state().find(GoogleContactsMock::MANY).unwrap();
		// 1. set
		let update = ContactUpdate {
			given_name: FieldUpdate::Set("Rob".into()),
			email: FieldUpdate::Set("rob@example.com".into()),
			company_name: FieldUpdate::Clear,
			custom_fields: [
				("Kiln".into(), FieldUpdate::Set(Value::Str("east".into()))),
				("Glaze".into(), FieldUpdate::Clear),
			]
			.into(),
			..default()
		};
		contacts.update(many.clone(), update).await?;
		let after = held();
		after["names"][0]["givenName"].xpect_eq("Rob");
		after["names"][0]["middleName"].xpect_eq("Jay");
		// or it would say the old one
		after["names"][0]["unstructuredName"].is_null().xpect_true();
		after["emailAddresses"][0]["value"].xpect_eq("robin@example.net");
		after["emailAddresses"][1]["value"].xpect_eq("rob@example.com");
		after["emailAddresses"][1]["type"].xpect_eq("work");
		after["organizations"][0]["title"].xpect_eq("Potter");
		after["organizations"][0]["name"].is_null().xpect_true();
		let custom = after["userDefined"].as_array().unwrap();
		custom.len().xpect_eq(2);
		custom[0]["value"].xpect_eq("east");
		custom[1]["value"].xpect_eq("south");
		after["phoneNumbers"].as_array().unwrap().len().xpect_eq(2);
		// 2. cleared, so the next is first
		let clear = || ContactUpdate {
			phone: FieldUpdate::Clear,
			..default()
		};
		let cleared = contacts.update(many.clone(), clear()).await?;
		cleared
			.details
			.phone
			.as_deref()
			.xpect_eq(Some("0255501111"));
		let cleared = contacts.update(many.clone(), clear()).await?;
		cleared.details.phone.xpect_none();
		// 3. a name in one piece is not lost to a part that is not there
		let update = ContactUpdate {
			given_name: FieldUpdate::Clear,
			..default()
		};
		let whole = contact(GoogleContactsMock::WHOLE);
		let kept = contacts.update(whole, update).await?;
		kept.details
			.display_name
			.as_deref()
			.xpect_eq(Some("The Clay Shed"));
		OK
	})
	.await;
}

/// Another's change is read again once, and is not written over.
#[beet::test]
async fn changes_what_it_read() {
	let mock = GoogleContactsMock::new();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let rename_to = |name: &str| ContactUpdate {
			given_name: FieldUpdate::Set(name.into()),
			..default()
		};
		let rename = || rename_to("Annie");
		google.state().races = 1;
		let ann = contacts.update(contact("c1001"), rename_to("Anna")).await?;
		ann.details.given_name.as_deref().xpect_eq(Some("Anna"));
		let email = ann.details.email;
		email.as_deref().xpect_eq(Some("raced@example.com"));
		google.state().races = 2;
		contacts
			.update(contact("c1001"), rename())
			.await
			.unwrap_err()
			.downcast_ref::<ContactError>()
			.xpect_eq(Some(&ContactError::Conflict {
				id: contact("c1001"),
			}));
		// nobody by that id, and a profile
		for id in ["c404", GoogleContactsMock::PROFILE] {
			let err = contacts.update(contact(id), rename()).await.unwrap_err();
			GoogleContactsApi::is(&err, ApiFailureKind::NotFound).xpect_true();
		}
		OK
	})
	.await;
}

/// A listing holds a hundred addresses of a contact, and a search looks at
/// the rest.
#[beet::test]
async fn keeps_what_a_listing_leaves_out() {
	let mock = GoogleContactsMock::new();
	mock.state().people[0]["emailAddresses"] = (0..=100)
		.map(|i| json!({ "value": format!("ann{i}@example.com") }))
		.collect::<Vec<_>>()
		.into();
	let google = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let found = contacts.find_by_email("ann100@example.com".into()).await?;
		found.len().xpect_eq(1);
		found[0].id.as_str().xpect_eq("c1001");
		// nor does a change lose what is past the hundred
		let update = ContactUpdate {
			email: FieldUpdate::Set("ann@example.net".into()),
			..default()
		};
		contacts.update(contact("c1001"), update).await?;
		let after = google.state().find("c1001").unwrap();
		let held = after["emailAddresses"].as_array().unwrap();
		held.len().xpect_eq(101);
		held[0]["value"].xpect_eq("ann@example.net");
		held[100]["value"].xpect_eq("ann100@example.com");
		OK
	})
	.await;
}

/// What changes nothing is not written.
#[beet::test]
async fn writes_nothing_for_no_change() {
	with_scene(&GoogleContactsMock::new(), "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let update = ContactUpdate {
			phone: FieldUpdate::Clear,
			custom_fields: [("Desk".into(), FieldUpdate::Clear)].into(),
			..default()
		};
		let sent = scene.mock.calls().len();
		contacts.update(contact("c1001"), update).await?;
		// the one read
		scene.mock.calls().len().xpect_eq(sent + 1);
		OK
	})
	.await;
}

/// What Google cannot hold is refused with nothing sent.
#[beet::test]
async fn refuses_a_custom_field_of_no_text() {
	with_scene(&GoogleContactsMock::new(), "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let sent = scene.mock.calls().len();
		for value in [Value::Bool(true), Value::Str(" ".into())] {
			let details = ContactDetails {
				custom_fields: [("Desk".into(), value)].into(),
				..default()
			};
			contacts
				.create(details, CallToken::mint())
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("`Desk`");
		}
		scene.mock.calls().len().xpect_eq(sent);
		OK
	})
	.await;
}

/// Only what changed since, however many pages that is, one of them empty.
#[beet::test]
async fn lists_what_changed_since() {
	let mock = GoogleContactsMock::new();
	mock.state().is_gap_due = true;
	with_scene(&mock, "", |scene| async move {
		let contacts = scene.handle::<ContactBook>().await?;
		let since = Timestamp::parse_iso8601("2026-03-03T00:00:00Z").unwrap();
		let mut found = Vec::new();
		let mut page = None;
		loop {
			let updated = contacts.list_updated(since, page).await?;
			found.extend(updated.items.into_iter().map(|one| one.id));
			page = updated.next;
			if page.is_none() {
				break;
			}
		}
		found.xpect_eq(["c1005", "c1004", "c1003"].map(contact).to_vec());
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	let mock = GoogleContactsMock::new();
	let google = mock.clone();
	with_scene(&mock, r#"watch=["contacts"]"#, |scene| async move {
		let feed = scene.feed("contacts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await?;
		let happen = |event: fn(SmolStr) -> MockEvent| {
			scene.mock.happen(event("contacts".into()));
		};
		// one changed, and one deleted
		let before = feed.pass().await?.landed;
		happen(|resource| MockEvent::Changes { resource });
		happen(|resource| MockEvent::Vanishes { resource });
		feed.pass().await?.landed.xpect_eq(before + 2);
		// one whose id changed is its old one gone, told once
		let mut state = google.state();
		let mut person = state.find("c1005").unwrap();
		person["resourceName"] = "people/c2005".into();
		state.keep(person);
		let told = state.log.last_mut().unwrap();
		told["metadata"]["previousResourceNames"] =
			json!(["people/c1005", "people/c2005"]);
		drop(state);
		feed.pass().await?.landed.xpect_eq(before + 4);
		OK
	})
	.await;
}

/// A sign in that may read asks for no more, and one that may write does both.
#[beet::test]
fn asks_for_the_least() {
	let read =
		ScopeSet::parse("https://www.googleapis.com/auth/contacts.readonly");
	let write = ScopeSet::parse("https://www.googleapis.com/auth/contacts");
	for need in GoogleContacts::scopes() {
		let is_write =
			["contacts/create", "contacts/update"].contains(&need.used_by);
		need.is_met(&read).xpect_eq(!is_write);
		need.is_met(&write).xpect_true();
	}
}
