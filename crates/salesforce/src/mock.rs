//! [`MockSalesforce`], an org at Salesforce, and the suites run over it.
//!
//! Written from the
//! [REST guide](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/intro_rest.htm)
//! and the
//! [SOQL reference](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql.htm),
//! each page cited where it is followed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// More than fit two pages of 200.
const CONTACTS: usize = 405;
/// The org's own fields of a contact.
const CUSTOM: [&str; 3] = ["Languages__c", "Level__c", "Is_Member__c"];
/// What else a query here may ask of a contact.
const STANDARD: [&str; 9] = [
	"Id",
	"FirstName",
	"LastName",
	"Email",
	"Phone",
	"Account.Name",
	"IsDeleted",
	"MasterRecordId",
	"SystemModstamp",
];

/// A clone is the same org.
#[derive(Clone, Default)]
struct MockSalesforce(Arc<Mutex<MockOrg>>);

struct MockOrg {
	/// In order of id.
	contacts: Vec<MockContact>,
	/// Its accounts by id, each a company's name.
	accounts: BTreeMap<String, String>,
	/// Whether a rule of the org's own keeps out a second contact of one
	/// address.
	refuses_duplicates: bool,
	/// Since when what was deleted is known.
	recycled: Timestamp,
}

#[derive(Clone)]
struct MockContact {
	id: String,
	fields: BTreeMap<String, Json>,
	modified: Timestamp,
	deleted: Option<Timestamp>,
	/// The one it was merged into.
	master: Option<String>,
}

/// A status and a body.
type MockAnswer = (StatusCode, Json);

/// By [errors](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/errorcodes.htm).
fn refused(
	status: StatusCode,
	code: &str,
	message: &str,
	fields: &[&str],
) -> MockAnswer {
	let mut body = json!([{ "message": message, "errorCode": code }]);
	if !fields.is_empty() {
		body[0]["fields"] = json!(fields);
	}
	(status, body)
}

fn invalid(code: &str, message: &str, field: &str) -> MockAnswer {
	refused(StatusCode::BAD_REQUEST, code, message, &[field])
}

fn not_found() -> MockAnswer {
	refused(
		StatusCode::NOT_FOUND,
		"NOT_FOUND",
		"The requested resource does not exist",
		&[],
	)
}

fn hours_ago(hours: usize) -> Timestamp {
	Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60)
}

/// As Salesforce writes a time, ie `2013-05-07T22:07:19.000+0000`.
fn time(time: Timestamp) -> String {
	Timestamp::from_secs(time.secs())
		.format_iso8601_secs()
		.replace('Z', ".000+0000")
}

/// 18 characters, `003` being a contact's and the last three a suffix to the
/// 15 that are the id.
fn contact_id(index: usize) -> String { format!("003RO0000{index:06}AAA") }

/// Whether `given` names `id`, by either of its
/// [lengths](https://developer.salesforce.com/docs/atlas.en-us.api.meta/api/field_types.htm).
fn names(id: &str, given: &str) -> bool {
	id == given || (given.len() == 15 && id.starts_with(given))
}

/// One comparison of a query.
struct MockCondition {
	field: String,
	operator: String,
	value: String,
}

/// A query as Salesforce would read it.
struct MockQuery {
	fields: Vec<String>,
	object: String,
	conditions: Vec<MockCondition>,
	limit: usize,
}

impl MockQuery {
	/// By [its syntax](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select.htm),
	/// `None` for what is malformed.
	fn parse(query: &str) -> Option<Self> {
		let (fields, rest) =
			query.strip_prefix("SELECT ")?.split_once(" FROM ")?;
		let words = Self::words(rest)?;
		let mut words = words.into_iter().peekable();
		let object = words.next()?;
		let mut conditions = Vec::new();
		if words.next_if(|word| word == "WHERE").is_some() {
			loop {
				conditions.push(MockCondition {
					field: words.next()?,
					operator: words.next()?,
					value: words.next()?,
				});
				if words.next_if(|word| word == "AND").is_none() {
					break;
				}
			}
		}
		for expected in ["ORDER", "BY", "Id", "LIMIT"] {
			words.next_if(|word| word == expected)?;
		}
		let limit = words.next()?.parse().ok()?;
		words.next().is_none().then_some(Self {
			fields: fields.split(',').map(|name| name.trim().into()).collect(),
			object,
			conditions,
			limit,
		})
	}

	/// The words of `text`, one in quotes being read by its
	/// [escapes](https://developer.salesforce.com/docs/atlas.en-us.soql_sosl.meta/soql_sosl/sforce_api_calls_soql_select_quotedstringescapes.htm).
	fn words(text: &str) -> Option<Vec<String>> {
		let mut words = Vec::new();
		let mut word = String::new();
		let mut chars = text.chars();
		while let Some(char) = chars.next() {
			match char {
				' ' => words.push(core::mem::take(&mut word)),
				'\'' if word.is_empty() => loop {
					match chars.next()? {
						'\'' => break,
						'\\' => match chars.next()? {
							escaped @ ('\\' | '\'' | '"') => word.push(escaped),
							'n' => word.push('\n'),
							'u' => {
								let code =
									chars.by_ref().take(4).collect::<String>();
								word.push(char::from_u32(
									u32::from_str_radix(&code, 16).ok()?,
								)?);
							}
							_ => return None,
						},
						char => word.push(char),
					}
				},
				'\'' => return None,
				char => word.push(char),
			}
		}
		words.push(word);
		words
			.into_iter()
			.filter(|word| !word.is_empty())
			.collect::<Vec<_>>()
			.xsome()
	}
}

impl MockContact {
	/// What a query asks of it.
	fn read(&self, name: &str, org: &MockOrg) -> Json {
		match name {
			"Id" => json!(self.id),
			"IsDeleted" => json!(self.deleted.is_some()),
			"MasterRecordId" => json!(self.master),
			"SystemModstamp" => json!(time(self.modified)),
			"Account.Name" => match self.fields.get("AccountId") {
				Some(Json::String(id)) => json!({
					"attributes": {
						"type": "Account",
						"url": format!("/services/data/v67.0/sobjects/Account/{id}"),
					},
					"Name": org.accounts[id],
				}),
				_ => Json::Null,
			},
			name => self.fields.get(name).cloned().unwrap_or(Json::Null),
		}
	}

	fn wire(&self, asked: &[String], org: &MockOrg) -> Json {
		let mut wire = json!({ "attributes": {
			"type": "Contact",
			"url": format!("/services/data/v67.0/sobjects/Contact/{}", self.id),
		} });
		for name in asked {
			let key = name.strip_suffix(".Name").unwrap_or(name);
			wire[key] = self.read(name, org);
		}
		wire
	}

	/// "Comparisons on strings are case-insensitive", but for ids.
	fn meets(&self, condition: &MockCondition, org: &MockOrg) -> bool {
		let MockCondition {
			field,
			operator,
			value,
		} = condition;
		let held = self.read(field, org);
		let held = held.as_str().unwrap_or_default();
		match (field.as_str(), operator.as_str()) {
			("Id", "=") => names(held, value),
			("Id", ">") => held > value.as_str(),
			("SystemModstamp", ">=") => {
				self.modified.secs()
					>= Timestamp::parse_iso8601(value).unwrap().secs()
			}
			("Email", "=") => held.to_lowercase() == value.to_lowercase(),
			(field, operator) => {
				panic!("`{field} {operator}` is not asked here")
			}
		}
	}
}

impl Default for MockOrg {
	fn default() -> Self {
		let mut contacts = (1..=CONTACTS)
			.map(|index| MockContact {
				id: contact_id(index),
				fields: [
					("FirstName", format!("Person{index}")),
					("LastName", "Example".to_string()),
					("Email", format!("Person{index}@example.com")),
				]
				.map(|(name, value)| (name.to_string(), json!(value)))
				.into(),
				modified: hours_ago(index),
				deleted: None,
				master: None,
			})
			.collect::<Vec<_>>();
		// 1. one in the recycle bin
		contacts.push(MockContact {
			id: contact_id(CONTACTS + 1),
			deleted: Some(hours_ago(3)),
			modified: hours_ago(3),
			..contacts[0].clone()
		});
		// 2. one merged into the first
		contacts.push(MockContact {
			id: contact_id(CONTACTS + 2),
			deleted: Some(hours_ago(4)),
			modified: hours_ago(4),
			master: Some(contact_id(1)),
			..contacts[0].clone()
		});
		Self {
			contacts,
			accounts: (0..200)
				.map(|index| {
					let id = format!("001RO00000{index:08}");
					(id, format!("Company {index}"))
				})
				// two of one name
				.chain((200..202).map(|index| {
					(format!("001RO00000{index:08}"), "Twice".into())
				}))
				.collect(),
			refuses_duplicates: false,
			recycled: Timestamp::now() - Duration::from_secs(15 * 24 * 60 * 60),
		}
	}
}

impl MockOrg {
	/// By [query](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/resources_query.htm)
	/// and [queryAll](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/resources_queryall.htm).
	fn query(&self, query: &str, with_deleted: bool) -> MockAnswer {
		let malformed = |message: &str| {
			refused(StatusCode::BAD_REQUEST, "MALFORMED_QUERY", message, &[])
		};
		let Some(query) = MockQuery::parse(query) else {
			return malformed("unexpected token");
		};
		let records = match query.object.as_str() {
			"Contact" => {
				// 1. the fields, each once
				let mut asked = Vec::<String>::new();
				for name in &query.fields {
					match name.as_str() {
						"FIELDS(CUSTOM)" if query.limit > 200 => {
							return malformed(
								"The SOQL FIELDS function must have a LIMIT \
								 of at most 200",
							);
						}
						"FIELDS(CUSTOM)" => {
							asked.extend(CUSTOM.map(String::from));
						}
						name if STANDARD.contains(&name)
							&& !asked.iter().any(|had| had == name) =>
						{
							asked.push(name.into());
						}
						name => {
							return invalid(
								"INVALID_FIELD",
								&format!("No such column '{name}'"),
								name,
							);
						}
					}
				}
				// 2. whoever meets every condition
				self.contacts
					.iter()
					.filter(|contact| with_deleted || contact.deleted.is_none())
					.filter(|contact| {
						query
							.conditions
							.iter()
							.all(|condition| contact.meets(condition, self))
					})
					.take(query.limit)
					.map(|contact| contact.wire(&asked, self))
					.collect::<Vec<_>>()
			}
			"Account" => self
				.accounts
				.iter()
				.filter(|(_, name)| {
					query.conditions.iter().all(|condition| {
						condition.field == "Name"
							&& name.eq_ignore_ascii_case(&condition.value)
					})
				})
				.take(query.limit)
				.map(|(id, name)| json!({ "Id": id, "Name": name }))
				.collect(),
			"User" => vec![json!({
				"attributes": { "type": "User" },
				"Id": "005RO000000HfnkYAC",
				"Name": "Ada Example",
			})],
			_ => {
				return refused(
					StatusCode::BAD_REQUEST,
					"INVALID_TYPE",
					"sObject type is not supported.",
					&[],
				);
			}
		};
		(
			StatusCode::OK,
			json!({
				"totalSize": records.len(), "done": true, "records": records,
			}),
		)
	}

	/// By [deleted](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/resources_getdeleted.htm),
	/// whose rules are its
	/// [older twin's](https://developer.salesforce.com/docs/atlas.en-us.api.meta/api/sforce_api_calls_getdeleted.htm).
	fn deleted(&self, params: &RequestParams) -> MockAnswer {
		// "ignores the seconds portion"
		let minute = |name: &str| {
			params
				.get(name)
				.and_then(Timestamp::parse_iso8601)
				.map(|time| Timestamp::from_secs(time.secs() / 60 * 60))
		};
		let (Some(start), Some(end)) = (minute("start"), minute("end")) else {
			return invalid("INVALID_FIELD", "a time is no time", "start");
		};
		// "by more than one minute", and not before all is known
		if end.secs() - start.secs() <= 60 || start < self.recycled {
			return refused(
				StatusCode::BAD_REQUEST,
				"INVALID_REPLICATION_DATE",
				"The date for replication is out of the allowed range",
				&[],
			);
		}
		let deleted = self
			.contacts
			.iter()
			.filter_map(|contact| Some((contact, contact.deleted?)))
			.filter(|(_, deleted)| *deleted >= start && *deleted <= end)
			.map(|(contact, deleted)| {
				json!({ "id": contact.id, "deletedDate": time(deleted) })
			})
			.collect::<Vec<_>>();
		(
			StatusCode::OK,
			json!({
				"deletedRecords": deleted,
				"earliestDateAvailable": time(self.recycled),
				"latestDateCovered": time(end),
			}),
		)
	}

	/// Write `body` to the contact at `own` or to a new one, by
	/// [creating](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/dome_sobject_create.htm)
	/// and [updating](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/dome_update_fields.htm).
	fn write(&mut self, own: Option<usize>, body: &Json) -> MockAnswer {
		let written = body.as_object().unwrap();
		// 1. what is wrong with them, by the
		// [fields](https://developer.salesforce.com/docs/atlas.en-us.object_reference.meta/object_reference/sforce_api_objects_contact.htm)
		for (name, value) in written {
			let is_valid = match name.as_str() {
				"Level__c" => value.is_null() || value.is_number(),
				"Is_Member__c" => value.is_boolean(),
				"AccountId" => {
					value.is_null()
						|| value
							.as_str()
							.is_some_and(|id| self.accounts.contains_key(id))
				}
				"FirstName" | "LastName" | "Email" | "Phone"
				| "Languages__c" => value.is_null() || value.is_string(),
				_ => {
					let message = format!(
						"No such column '{name}' on sobject of type Contact"
					);
					return invalid("INVALID_FIELD", &message, name);
				}
			};
			if !is_valid {
				let message = format!("{name}: value not of required type");
				return invalid(
					"INVALID_TYPE_ON_FIELD_IN_RECORD",
					&message,
					name,
				);
			}
		}
		let is_nameless = match written.get("LastName") {
			Some(name) => name.is_null(),
			None => own.is_none(),
		};
		if is_nameless {
			return invalid(
				"REQUIRED_FIELD_MISSING",
				"Required fields are missing: [LastName]",
				"LastName",
			);
		}
		// 2. a rule against a second, of an address or a number
		let is_held = ["Email", "Phone"].into_iter().any(|field| {
			let Some(text) = written.get(field).and_then(Json::as_str) else {
				return false;
			};
			self.contacts.iter().enumerate().any(|(index, contact)| {
				Some(index) != own
					&& contact.deleted.is_none()
					&& contact
						.fields
						.get(field)
						.and_then(Json::as_str)
						.is_some_and(|held| held.eq_ignore_ascii_case(text))
			})
		});
		if self.refuses_duplicates && is_held {
			return refused(
				StatusCode::BAD_REQUEST,
				"DUPLICATES_DETECTED",
				"Use one of these records?",
				&[],
			);
		}
		// 3. write them, null emptying one
		let index = own.unwrap_or_else(|| {
			self.contacts.push(MockContact {
				id: contact_id(self.contacts.len() + 1),
				fields: default(),
				modified: Timestamp::now(),
				deleted: None,
				master: None,
			});
			self.contacts.len() - 1
		});
		let contact = &mut self.contacts[index];
		contact.modified = Timestamp::now();
		for (name, value) in written {
			contact.fields.insert(name.clone(), value.clone());
		}
		match own {
			Some(_) => (StatusCode::new(204), Json::Null),
			None => (
				StatusCode::CREATED,
				json!({ "id": contact.id, "errors": [], "success": true }),
			),
		}
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let Some(path) = path.strip_prefix(&["services", "data", "v67.0"])
		else {
			return not_found();
		};
		match (method, path) {
			// by [its list](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/dome_discoveryresource.htm)
			(HttpMethod::Get, []) => (
				StatusCode::OK,
				json!({
					"query": "/services/data/v67.0/query",
					"identity": "https://example.my.salesforce.com/id/00DRO0000008aXd2AI/005RO000000HfnkYAC",
				}),
			),
			(HttpMethod::Get, ["query"]) => {
				self.query(params.get("q").unwrap_or_default(), false)
			}
			(HttpMethod::Get, ["queryAll"]) => {
				self.query(params.get("q").unwrap_or_default(), true)
			}
			(HttpMethod::Get, ["sobjects", "Contact", "deleted"]) => {
				self.deleted(params)
			}
			(HttpMethod::Post, ["sobjects", "Contact"]) => {
				self.write(None, &body)
			}
			(HttpMethod::Patch, ["sobjects", "Contact", id]) => {
				match self.contacts.iter().position(|held| names(&held.id, id))
				{
					Some(index) if self.contacts[index].deleted.is_none() => {
						self.write(Some(index), &body)
					}
					Some(_) => refused(
						StatusCode::NOT_FOUND,
						"ENTITY_IS_DELETED",
						"entity is deleted",
						&[],
					),
					None => not_found(),
				}
			}
			_ => not_found(),
		}
	}
}

impl MockSalesforce {
	fn org(&self) -> MutexGuard<'_, MockOrg> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		let response = Response::from_status(status);
		match body {
			Json::Null => response,
			body => response
				.with_body(body.to_string())
				.with_content_type(MediaType::Json),
		}
	}
}

impl VendorMock for MockSalesforce {
	fn install(&self, app: &mut App) { app.add_plugins(SalesforcePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				.map(SmolStr::as_str)
				.filter(|part| !part.is_empty())
				.collect::<Vec<_>>();
			let params = parts.url().params();
			let answer =
				this.org().answer(*parts.method(), &path, params, body);
			Self::response(answer).xok()
		})
	}

	/// None says when to ask again, Salesforce giving no such header.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let (status, code, message) = match refusal {
			MockRefusal::LapsedToken => (
				StatusCode::UNAUTHORIZED,
				"INVALID_SESSION_ID",
				"Session expired or invalid",
			),
			MockRefusal::RefusedScope => (
				StatusCode::UNAUTHORIZED,
				"INVALID_SESSION_ID",
				"This session is not valid for use with the REST API",
			),
			MockRefusal::Forbidden => (
				StatusCode::FORBIDDEN,
				"INSUFFICIENT_ACCESS",
				"insufficient access rights",
			),
			MockRefusal::Throttled { .. } => (
				StatusCode::FORBIDDEN,
				"REQUEST_LIMIT_EXCEEDED",
				"ConcurrentRequests (Concurrent API Requests) Limit exceeded.",
			),
			MockRefusal::QuotaSpent => (
				StatusCode::FORBIDDEN,
				"REQUEST_LIMIT_EXCEEDED",
				"TotalRequests Limit exceeded.",
			),
			MockRefusal::NotFound => {
				return Self::response(not_found()).xsome();
			}
			MockRefusal::Unavailable => (
				StatusCode::SERVICE_UNAVAILABLE,
				"SERVER_UNAVAILABLE",
				"The server is unavailable to handle the request.",
			),
			// of the one call that has any
			MockRefusal::CursorExpired
				if request.path().iter().any(|part| part == "deleted") =>
			{
				(
					StatusCode::BAD_REQUEST,
					"INVALID_REPLICATION_DATE",
					"The date for replication is out of the allowed range",
				)
			}
			MockRefusal::CursorExpired => return None,
		};
		Self::response(refused(status, code, message, &[])).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut org = self.org();
		match event {
			MockEvent::Arrives { .. } => {
				org.write(None, &json!({ "LastName": "Wren" }));
			}
			MockEvent::Changes { .. } => {
				org.contacts[0].modified = Timestamp::now();
			}
			// long enough ago for a span of whole minutes to hold it
			MockEvent::Vanishes { .. } => {
				let deleted = Timestamp::now() - Duration::from_secs(120);
				org.contacts[0].deleted = Some(deleted);
				org.contacts[0].modified = deleted;
			}
		}
	}
}

mod test {
	use super::*;

	/// The org, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<SalesforceAccount bx:ref="salesforce" name="office" domain="example.my.salesforce.com" client_id="KEY" secret="salesforce"/>
			<Salesforce account=$entity:salesforce {product}/>"#
		)
	}

	fn contact(index: usize) -> ContactId {
		ContactId::parse(&contact_id(index)).unwrap()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ContactMockIds {
					contacts: (1..=CONTACTS).map(contact).collect(),
					archived: Some(contact(CONTACTS + 1)),
					contact: contact(7),
					email: "Person7@example.com".into(),
					details: ContactDetails {
						given_name: Some("Ada".into()),
						family_name: Some("Example".into()),
						display_name: None,
						email: Some("ada@example.com".into()),
						phone: Some("(212) 555-0142".into()),
						company_name: Some("Company 1".into()),
						custom_fields: [
							("Languages__c".into(), Value::from("English")),
							("Level__c".into(), Value::Float(2.5)),
							("Is_Member__c".into(), Value::Bool(true)),
						]
						.into(),
					},
				})
				.await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_contacts() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let feed = scene.feed("contacts").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// Two users of one org are never taken for each other.
	#[beet::test]
	async fn names_the_user() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|accounts| {
						accounts.iter().next().cloned()
					})
					.await
					.unwrap();
				let user = account.check().await?;
				user.id.xpect_eq(Some(
					"00DRO0000008aXd2AI-005RO000000HfnkYAC".into(),
				));
				user.name.xpect_eq(Some("Ada Example".into()));
				OK
			})
			.await
			.unwrap();
	}

	/// One deleted is told of as removed, once.
	#[beet::test]
	async fn feeds_a_removal() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let feed = scene.feed("contacts").await?;
				feed.pass().await?.landed.xpect_eq(0);
				scene.mock.happen(MockEvent::Vanishes {
					resource: "contacts".into(),
				});
				feed.pass().await?.landed.xpect_eq(1);
				feed.pass().await?.landed.xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}

	/// The id of a contact merged into another answers the one left.
	#[beet::test]
	async fn follows_a_merge() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				contacts
					.get(contact(CONTACTS + 2))
					.await?
					.unwrap()
					.id
					.xpect_eq(contact(1));
				OK
			})
			.await
			.unwrap();
	}

	/// A company is an account that is there already, and one alone.
	#[beet::test]
	async fn links_only_a_company_there_is() {
		let mock = MockSalesforce::default();
		let org = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				for (company, refused) in [
					("Nobody's", "no account has that name"),
					("Twice", "several accounts have that name"),
				] {
					contacts
						.create(
							ContactDetails {
								family_name: Some("Wren".into()),
								company_name: Some(company.into()),
								..default()
							},
							CallToken::mint(),
						)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(refused);
				}
				org.org().contacts.len().xpect_eq(CONTACTS + 2);
				OK
			})
			.await
			.unwrap();
	}

	/// Where the org's rule refuses a second it is said to be held, and where
	/// it has no rule there are two.
	#[beet::test]
	async fn heeds_the_rule_of_the_org() {
		let mock = MockSalesforce::default();
		let org = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let create = || {
					contacts.create(
						ContactDetails {
							family_name: Some("Wren".into()),
							email: Some("person2@example.com".into()),
							..default()
						},
						CallToken::mint(),
					)
				};
				let second = create().await?;
				contacts
					.find_by_email("person2@example.com".into())
					.await?
					.len()
					.xpect_eq(2);
				org.org().refuses_duplicates = true;
				let taken = ContactError::Taken {
					field: "email".into(),
				};
				let update = ContactUpdate {
					email: FieldUpdate::Set("person3@example.com".into()),
					..default()
				};
				for answer in
					[create().await, contacts.update(second.id, update).await]
				{
					answer
						.unwrap_err()
						.downcast_ref::<ContactError>()
						.xpect_eq(Some(&taken));
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A rule over a number is not said to be of the address the contact holds
	/// itself, however long its id is written.
	#[beet::test]
	async fn knows_itself_by_a_short_id() {
		let mock = MockSalesforce::default();
		let org = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let number = || FieldUpdate::Set("(212) 555-0142".into());
				contacts
					.update(contact(2), ContactUpdate {
						phone: number(),
						..default()
					})
					.await?;
				org.org().refuses_duplicates = true;
				let short = ContactId::parse(&contact_id(1)[..15]).unwrap();
				contacts
					.update(short, ContactUpdate {
						email: FieldUpdate::Set("Person1@example.com".into()),
						phone: number(),
						..default()
					})
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.xpect_eq(None);
				OK
			})
			.await
			.unwrap();
	}

	/// A field that is not the org's own, or holds several values, is refused
	/// with nothing sent, and one cleared is gone.
	#[beet::test]
	async fn keeps_custom_fields() {
		MockTransport::new(MockSalesforce::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let set = |name: &str, value: FieldUpdate<Value>| {
					contacts.update(contact(1), ContactUpdate {
						custom_fields: [(name.into(), value)].into(),
						..default()
					})
				};
				set("Languages__c", FieldUpdate::Set("Latin;Greek".into()))
					.await?
					.details
					.custom_fields
					.xpect_eq(
						[("Languages__c".into(), Value::from("Latin;Greek"))]
							.into(),
					);
				set("Languages__c", FieldUpdate::Clear)
					.await?
					.details
					.custom_fields
					.is_empty()
					.xpect_true();
				let sent = scene.mock.calls().len();
				for (name, value) in [
					("Title", Value::from("Manager")),
					("Languages__c", Value::List(vec!["Latin".into()])),
				] {
					set(name, FieldUpdate::Set(value))
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(name);
				}
				scene.mock.calls().len().xpect_eq(sent);
				OK
			})
			.await
			.unwrap();
	}
}
