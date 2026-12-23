//! [`MockHubSpot`], an account at HubSpot, and the suites run over it.
//!
//! Written from
//! [its reference](https://developers.hubspot.com/docs/api-reference/latest/overview),
//! each page cited where it is followed. What an email counts is by the names
//! [Airbyte's connector](https://pypi.org/project/airbyte-source-hubspot/)
//! reads, the reference giving three of them.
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

/// Its subscription types, by [the guide](https://developers.hubspot.com/docs/api-reference/latest/communication-preferences/guide),
/// the first of a brand of its own.
const MARKETING: u64 = 33583163;
const RECIPES: u64 = 39644612;
const BRAND: u64 = 41857;
/// More than fit three pages.
const CONTACTS: usize = 305;
const EMAILS: usize = 120;

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockHubSpot(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// In order of id.
	contacts: Vec<MockContact>,
	/// The id left after a merge, by the one merged into it.
	merged: HashMap<String, String>,
	/// The type of each property, and whether it is HubSpot's own.
	properties: BTreeMap<String, (&'static str, bool)>,
	/// By address and subscription type.
	statuses: HashMap<(String, u64), (&'static str, Timestamp)>,
	/// Who opted out of everything, or of what one brand sends.
	opted_out: HashMap<String, Option<u64>>,
	/// Who leaves just before they are next subscribed.
	leaving: Option<String>,
	/// The oldest first.
	emails: Vec<Json>,
}

#[derive(Clone)]
struct MockContact {
	id: u64,
	properties: BTreeMap<String, String>,
	modified: Timestamp,
	is_archived: bool,
}

/// A status and a body.
type MockAnswer = (StatusCode, Json);

fn ok(body: Json) -> MockAnswer { (StatusCode::OK, body) }

/// By [errors](https://developers.hubspot.com/docs/api-reference/latest/error-handling).
fn refused(status: StatusCode, category: &str, message: &str) -> MockAnswer {
	let body = json!({
		"status": "error",
		"message": message,
		"category": category,
		"correlationId": "aeb5f871-7f07-4993-9211-075dc63e7cbf",
	});
	(status, body)
}

fn invalid(code: &str, property: &str, message: &str) -> MockAnswer {
	let (status, mut body) =
		refused(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", message);
	body["errors"] = json!([{
		"message": message,
		"code": code,
		"context": { "propertyName": [property] },
	}]);
	(status, body)
}

fn not_found() -> MockAnswer {
	refused(
		StatusCode::NOT_FOUND,
		"OBJECT_NOT_FOUND",
		"resource not found",
	)
}

fn hours_ago(hours: usize) -> Timestamp {
	Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60)
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

/// What is asked for a page at a time, `after` being how many came before.
fn page(items: Vec<Json>, limit: usize, after: usize) -> Json {
	let total = items.len();
	let results = items
		.into_iter()
		.skip(after)
		.take(limit)
		.collect::<Vec<_>>();
	let next = after + results.len();
	let mut page = json!({ "results": results });
	if next < total {
		page["paging"] = json!({ "next": {
			"after": next.to_string(),
			"link": format!("https://api.hubapi.com/?after={next}"),
		} });
	}
	page
}

/// What a batch and an operation answer.
fn complete(results: Vec<Json>) -> MockAnswer {
	ok(json!({
		"status": "COMPLETE",
		"results": results,
		"startedAt": "2024-08-02T19:25:35.063Z",
		"completedAt": "2024-08-02T19:25:35.114Z",
	}))
}

impl MockContact {
	/// Properties sent whatever was asked for.
	const ALWAYS: [&'static str; 3] =
		["createdate", "hs_object_id", "lastmodifieddate"];
	/// Those sent where nothing was asked for.
	const DEFAULT: [&'static str; 3] = ["email", "firstname", "lastname"];

	fn property(&self, name: &str) -> Option<String> {
		match name {
			"createdate" => Some("2022-06-01T14:31:48.469Z".into()),
			"hs_object_id" => Some(self.id.to_string()),
			"lastmodifieddate" => Some(self.modified.format_iso8601()),
			name => self.properties.get(name).cloned(),
		}
	}

	/// "If a requested property isn't defined, it won't be included", and is
	/// null where it is defined and empty.
	fn wire(
		&self,
		asked: &[String],
		defined: &BTreeMap<String, (&'static str, bool)>,
	) -> Json {
		let properties = Self::ALWAYS
			.into_iter()
			.chain(
				asked
					.iter()
					.map(String::as_str)
					.filter(|name| defined.contains_key(*name)),
			)
			.map(|name| (name.to_string(), json!(self.property(name))))
			.collect::<serde_json::Map<_, _>>();
		json!({
			"id": self.id.to_string(),
			"properties": properties,
			"createdAt": "2022-06-01T14:31:48.469Z",
			"updatedAt": self.modified.format_iso8601(),
			"archived": self.is_archived,
		})
	}
}

impl Default for MockAccount {
	fn default() -> Self {
		// 1. contacts, one of them archived
		let contacts = (1..=CONTACTS + 1)
			.map(|index| MockContact {
				// of nine digits and then ten, so no order but by number works
				id: 999_999_900 + index as u64,
				properties: [
					("email", format!("person{index}@example.com")),
					("firstname", format!("Person{index}")),
					("lastname", "Example".to_string()),
				]
				.map(|(name, value)| (name.to_string(), value))
				.into(),
				modified: hours_ago(index),
				is_archived: index == CONTACTS + 1,
			})
			.collect();
		// 2. properties, two of the account's own
		let properties = [
			("email", "string", true),
			("firstname", "string", true),
			("lastname", "string", true),
			("phone", "string", true),
			("company", "string", true),
			("jobtitle", "string", true),
			("favorite_food", "string", false),
			("visits", "number", false),
			("is_member", "bool", false),
		]
		.map(|(name, kind, is_own)| (name.to_string(), (kind, is_own)))
		.into();
		// 3. what a few said of being mailed
		let statuses = [
			("ada@example.com", "SUBSCRIBED"),
			("left@example.com", "UNSUBSCRIBED"),
			("everything@example.com", "SUBSCRIBED"),
		]
		.map(|(email, status)| {
			((email.to_string(), RECIPES), (status, hours_ago(5)))
		})
		.into_iter()
		.collect();
		// 4. emails
		let emails = (1..=EMAILS)
			.map(|index| {
				let state = match index {
					// the newest
					EMAILS => "DRAFT",
					119 => "SCHEDULED",
					118 => "PROCESSING",
					117 => "AUTOMATED",
					_ => "PUBLISHED",
				};
				let mut email = json!({
					"id": (5_000 + index).to_string(),
					"name": format!("Issue {index}"),
					"state": state,
					"isAb": false,
					"createdAt": hours_ago(1_000 - index).format_iso8601(),
				});
				if state == "PUBLISHED" {
					email["stats"] = json!({
						"counters": {
							"sent": 1_000, "delivered": 985, "open": 298,
							"click": 132, "unsubscribed": 43, "bounce": 15,
							"hardbounced": 5, "softbounced": 10,
							"spamreport": 1, "notsent": 7,
						},
						"deviceBreakdown": {}, "qualifierStats": {},
						"ratios": { "openratio": 30.25 },
					});
				}
				email
			})
			.collect();
		Self {
			contacts,
			merged: default(),
			properties,
			statuses,
			opted_out: [("everything@example.com".to_string(), None)]
				.into_iter()
				.collect(),
			leaving: None,
			emails,
		}
	}
}

impl MockAccount {
	/// By id, or by the property named, a merged one being what is left.
	fn find(&self, id: &str, by: Option<&str>) -> Option<usize> {
		let id = self.merged.get(id).map_or(id, String::as_str);
		self.contacts.iter().position(|contact| match by {
			Some(name) => {
				!contact.is_archived
					&& contact.property(name).as_deref() == Some(id)
			}
			None => contact.id.to_string() == id,
		})
	}

	/// Write `properties` as [updating](https://developers.hubspot.com/docs/api-reference/latest/crm/properties/guide#update-or-clear-a-property-s-values)
	/// says, to the contact at `own` or to a new one.
	fn write(&mut self, own: Option<usize>, body: &Json) -> MockAnswer {
		let Some(written) = body["properties"].as_object() else {
			return refused(
				StatusCode::BAD_REQUEST,
				"VALIDATION_ERROR",
				"Invalid input JSON",
			);
		};
		// 1. what is wrong with them
		for (name, value) in written {
			let Some((kind, _)) = self.properties.get(name) else {
				return invalid(
					"PROPERTY_DOESNT_EXIST",
					name,
					&format!("Property \"{name}\" does not exist"),
				);
			};
			let value = value.as_str().unwrap_or("not a string");
			let is_valid = value.is_empty()
				|| match *kind {
					"number" => value.parse::<f64>().is_ok(),
					"bool" => ["true", "false"].contains(&value),
					_ => true,
				};
			if !is_valid {
				let message = format!("{value} was not a valid {kind}");
				return invalid("INVALID_VALUE", name, &message);
			}
		}
		let has = |name: &str| {
			written
				.get(name)
				.and_then(Json::as_str)
				.is_some_and(|value| !value.is_empty())
		};
		if own.is_none()
			&& !["email", "firstname", "lastname"].map(has).contains(&true)
		{
			return invalid(
				"REQUIRED_PROPERTY",
				"email",
				"one of email, firstname and lastname is required",
			);
		}
		// 2. "email address is the primary unique identifier"
		let email = written
			.get("email")
			.and_then(Json::as_str)
			.unwrap_or_default()
			.to_lowercase();
		if !email.is_empty()
			&& let Some(holder) = self.find(&email, Some("email"))
			&& Some(holder) != own
		{
			return refused(
				StatusCode::CONFLICT,
				"CONFLICT",
				&format!(
					"Contact already exists. Existing ID: {}",
					self.contacts[holder].id
				),
			);
		}
		// 3. write them
		let index = own.unwrap_or_else(|| {
			self.contacts.push(MockContact {
				id: self.contacts.last().map_or(1, |last| last.id + 1),
				properties: default(),
				modified: Timestamp::now(),
				is_archived: false,
			});
			self.contacts.len() - 1
		});
		let contact = &mut self.contacts[index];
		contact.modified = Timestamp::now();
		for (name, value) in written {
			let value = value.as_str().unwrap_or_default().to_string();
			let value = match name.as_str() {
				"email" => value.to_lowercase(),
				_ => value,
			};
			match value.is_empty() {
				true => contact.properties.remove(name),
				false => contact.properties.insert(name.clone(), value),
			};
		}
		// 4. and answer those alone
		let asked = written.keys().cloned().collect::<Vec<_>>();
		let status = match own {
			Some(_) => StatusCode::OK,
			None => StatusCode::CREATED,
		};
		(status, self.contacts[index].wire(&asked, &self.properties))
	}

	/// By [searching](https://developers.hubspot.com/docs/api-reference/latest/crm/search-the-crm),
	/// for the filters asked of it here.
	fn search(&self, body: &Json) -> MockAnswer {
		if body.to_string().len() > 3_000 {
			return invalid("TOO_LONG", "query", "a query is 3,000 characters");
		}
		let limit = body["limit"].as_u64().unwrap_or(10) as usize;
		if limit > 200 {
			return invalid("INVALID_LIMIT", "limit", "at most 200");
		}
		let groups =
			body["filterGroups"].as_array().cloned().unwrap_or_default();
		let number = |contact: &MockContact, name: &str| match name {
			"hs_object_id" => contact.id as i64,
			"lastmodifieddate" => contact.modified.millis(),
			name => panic!("`{name}` is not searched here"),
		};
		let is_met = |contact: &MockContact, filter: &Json| {
			let held = number(contact, text(filter, "propertyName"));
			let value = text(filter, "value").parse::<i64>().unwrap();
			match text(filter, "operator") {
				"GTE" => held >= value,
				"GT" => held > value,
				operator => panic!("`{operator}` is not searched here"),
			}
		};
		let mut found = self
			.contacts
			.iter()
			.filter(|contact| !contact.is_archived)
			.filter(|contact| {
				groups.iter().any(|group| {
					group["filters"]
						.as_array()
						.unwrap()
						.iter()
						.all(|filter| is_met(contact, filter))
				})
			})
			.collect::<Vec<_>>();
		let sort = &body["sorts"][0];
		found
			.sort_by_key(|contact| number(contact, text(sort, "propertyName")));
		if text(sort, "direction") == "DESCENDING" {
			found.reverse();
		}
		let total = found.len();
		let asked = MockContact::DEFAULT.map(String::from);
		let found = found
			.into_iter()
			.map(|contact| contact.wire(&asked, &self.properties))
			.collect();
		let after = text(body, "after").parse().unwrap_or_default();
		let mut answer = page(found, limit, after);
		answer["total"] = json!(total);
		ok(answer)
	}

	/// By [contacts](https://developers.hubspot.com/docs/api-reference/latest/crm/objects/contacts/guide).
	fn contacts(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let asked = match params.get("properties") {
			Some(names) => names.split(',').map(String::from).collect(),
			None => MockContact::DEFAULT.map(String::from).to_vec(),
		};
		let is_archived = params.get("archived") == Some("true");
		match (method, path) {
			(HttpMethod::Get, []) => {
				let limit =
					params.get("limit").unwrap_or("10").parse().unwrap();
				// "you can retrieve up to 100 contacts in one request"
				if limit > 100 {
					return invalid("INVALID_LIMIT", "limit", "at most 100");
				}
				// "the Record ID of the next contact"
				let after = params
					.get("after")
					.map_or(0, |after| after.parse::<u64>().unwrap());
				let left = self
					.contacts
					.iter()
					.filter(|contact| {
						contact.is_archived == is_archived
							&& contact.id >= after
					})
					.collect::<Vec<_>>();
				let next =
					left.get(limit).map(|contact: &&MockContact| contact.id);
				let results = left
					.into_iter()
					.take(limit)
					.map(|contact| contact.wire(&asked, &self.properties))
					.collect::<Vec<_>>();
				let mut page = json!({ "results": results });
				if let Some(next) = next {
					page["paging"] =
						json!({ "next": { "after": next.to_string() } });
				}
				ok(page)
			}
			(HttpMethod::Post, []) => self.write(None, &body),
			(HttpMethod::Post, ["search"]) => self.search(&body),
			(HttpMethod::Post, ["batch", "read"]) => {
				let inputs = body["inputs"].as_array().unwrap();
				if inputs.len() > 100 {
					return invalid("INVALID_LIMIT", "inputs", "at most 100");
				}
				let asked = body["properties"]
					.as_array()
					.unwrap()
					.iter()
					.map(|name| name.as_str().unwrap().to_string())
					.collect::<Vec<_>>();
				// in no order that is promised
				inputs
					.iter()
					.rev()
					.filter_map(|input| self.find(text(input, "id"), None))
					.map(|index| &self.contacts[index])
					.filter(|contact| !contact.is_archived)
					.map(|contact| contact.wire(&asked, &self.properties))
					.collect::<Vec<_>>()
					.xmap(complete)
			}
			(HttpMethod::Get, [id]) => {
				let found = self
					.find(id, params.get("idProperty"))
					.map(|index| &self.contacts[index])
					.filter(|contact| contact.is_archived == is_archived);
				match found {
					Some(contact) => ok(contact.wire(&asked, &self.properties)),
					None => not_found(),
				}
			}
			(HttpMethod::Patch, [id]) => match self.find(id, None) {
				Some(index) if !self.contacts[index].is_archived => {
					self.write(Some(index), &body)
				}
				_ => not_found(),
			},
			_ => not_found(),
		}
	}

	fn status(&self, email: &str, subscription: u64) -> Json {
		let held = self.statuses.get(&(email.to_string(), subscription));
		let (status, time) =
			held.copied().unwrap_or(("NOT_SPECIFIED", Timestamp::now()));
		json!({
			"businessUnitId": match subscription == MARKETING {
				true => BRAND,
				false => 0,
			},
			"channel": "EMAIL",
			"subscriberIdString": email,
			"subscriptionId": subscription,
			"status": status,
			"source": "Public status API",
			"legalBasis": null,
			"legalBasisExplanation": null,
			"setStatusSuccessReason": null,
			"timestamp": time.format_iso8601(),
		})
	}

	/// By [communication preferences](https://developers.hubspot.com/docs/api-reference/latest/communication-preferences/guide),
	/// the account's data privacy settings being on.
	fn preferences(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let is_email = params.get("channel") == Some("EMAIL");
		match (method, path) {
			(HttpMethod::Get, ["definitions"]) => {
				let definition = |id: u64, name: &str, is_active: bool| {
					json!({
						"id": id.to_string(), "name": name, "description": "",
						"purpose": "Marketing", "communicationMethod": "Email",
						"isActive": is_active, "isDefault": true,
						"isInternal": false,
						"createdAt": "2022-02-09T21:06:59.247Z",
						"updatedAt": "2022-02-09T21:06:59.247Z",
					})
				};
				complete(vec![
					definition(MARKETING, "Marketing Information", true),
					definition(RECIPES, "New recipe newsletter", true),
					definition(88249125, "test", false),
				])
			}
			(HttpMethod::Get, ["statuses", ..]) if !is_email => {
				invalid("REQUIRED_PARAMETER", "channel", "channel is required")
			}
			(HttpMethod::Get, ["statuses", email]) => complete(vec![
				self.status(email, MARKETING),
				self.status(email, RECIPES),
			]),
			(HttpMethod::Get, ["statuses", email, "unsubscribe-all"]) => {
				// "if a contact has not opted out of all communications, the
				// `results` array will be empty"
				self.opted_out
					.get(*email)
					.map(|brand| {
						json!({
							"businessUnitId": brand.unwrap_or(0),
							"wideStatusType": match brand {
								Some(_) => "BUSINESS_UNIT_WIDE",
								None => "PORTAL_WIDE",
							},
							"subscriberIdString": email,
							"status": "UNSUBSCRIBED",
							"channel": "EMAIL",
							"timestamp": hours_ago(2).format_iso8601(),
						})
					})
					.into_iter()
					.collect::<Vec<_>>()
					.xmap(complete)
			}
			(HttpMethod::Post, ["statuses", email]) => {
				let id = body["subscriptionId"].as_u64().unwrap_or_default();
				let status = match text(&body, "statusState") {
					"SUBSCRIBED" => "SUBSCRIBED",
					"UNSUBSCRIBED" => "UNSUBSCRIBED",
					_ => return invalid("INVALID", "statusState", "unknown"),
				};
				if ![MARKETING, RECIPES].contains(&id) {
					return invalid("INVALID", "subscriptionId", "unknown");
				}
				if text(&body, "legalBasis").is_empty()
					|| text(&body, "legalBasisExplanation").is_empty()
					|| text(&body, "channel") != "EMAIL"
				{
					return invalid("REQUIRED", "legalBasis", "required");
				}
				let key = (email.to_string(), id);
				if status == "SUBSCRIBED"
					&& self
						.leaving
						.take_if(|leaving| leaving == email)
						.is_some()
				{
					self.statuses.insert(
						key.clone(),
						("UNSUBSCRIBED", Timestamp::now()),
					);
				}
				let held = self
					.statuses
					.insert(key, (status, Timestamp::now()))
					.map(|(status, _)| status);
				let mut answer = self.status(email, id);
				answer["setStatusSuccessReason"] = json!(match held {
					Some(held) if held == status => "NO_STATUS_CHANGE",
					Some("UNSUBSCRIBED") => "RESUBSCRIBE_OCCURRED",
					_ => "REQUESTED_CHANGE_OCCURRED",
				});
				complete(vec![answer])
			}
			_ => not_found(),
		}
	}

	/// By [marketing emails](https://developers.hubspot.com/docs/api-reference/latest/marketing/marketing-emails/guide).
	fn emails(&self, path: &[&str], params: &RequestParams) -> MockAnswer {
		let is_counted = params.get("includeStats") == Some("true");
		let wire = |email: &Json| {
			let mut email = email.clone();
			if !is_counted {
				email.as_object_mut().unwrap().remove("stats");
			}
			email
		};
		match path {
			[] => {
				let mut emails =
					self.emails.iter().map(wire).collect::<Vec<_>>();
				if params.get("sort") == Some("-createdAt") {
					emails.reverse();
				}
				let number = |name: &str, default: usize| {
					params
						.get(name)
						.map_or(default, |value| value.parse().unwrap())
				};
				ok(page(emails, number("limit", 10), number("after", 0)))
			}
			[id] => {
				match self.emails.iter().find(|email| text(email, "id") == *id)
				{
					Some(email) => ok(wire(email)),
					None => not_found(),
				}
			}
			_ => not_found(),
		}
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match path {
			// by [details](https://developers.hubspot.com/docs/api-reference/latest/account/account-information/get-account-details)
			["account-info", "2026-09", "details"] => ok(json!({
				"portalId": 891936587,
				"accountType": "DEVELOPER_TEST",
				"timeZone": "Australia/Sydney",
				"companyCurrency": "AUD",
				"additionalCurrencies": [],
				"utcOffset": "+10:00",
				"utcOffsetMilliseconds": 36_000_000,
				"uiDomain": "app.hubspot.com",
				"dataHostingLocation": "na1",
			})),
			["crm", "properties", "2026-09", "contacts"] => {
				let results = self
					.properties
					.iter()
					.map(|(name, (kind, is_own))| {
						json!({
							"name": name, "label": name, "type": kind,
							"fieldType": "text", "description": "",
							"groupName": "contactinformation", "options": [],
							"hubspotDefined": is_own,
						})
					})
					.collect::<Vec<_>>();
				ok(json!({ "results": results }))
			}
			["crm", "objects", "2026-09", "contacts", path @ ..] => {
				self.contacts(method, path, params, body)
			}
			["communication-preferences", "2026-09", path @ ..] => {
				self.preferences(method, path, params, body)
			}
			["marketing", "emails", "2026-09", path @ ..] => {
				self.emails(path, params)
			}
			_ => not_found(),
		}
	}
}

impl MockHubSpot {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		Response::from_status_body(status, body.to_string(), MediaType::Json)
	}
}

impl VendorMock for MockHubSpot {
	fn install(&self, app: &mut App) { app.add_plugins(HubSpotPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path =
				parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
			let params = parts.url().params();
			let answer =
				this.account().answer(*parts.method(), &path, params, body);
			Self::response(answer).xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let limited = |policy: &str| {
			let (status, mut body) = refused(
				StatusCode::TOO_MANY_REQUESTS,
				"RATE_LIMITS",
				"You have reached your limit.",
			);
			body["errorType"] = json!("RATE_LIMIT");
			body["policyName"] = json!(policy);
			Self::response((status, body))
		};
		let answer = match refusal {
			MockRefusal::LapsedToken => refused(
				StatusCode::UNAUTHORIZED,
				"INVALID_AUTHENTICATION",
				"Authentication credentials not found.",
			),
			MockRefusal::RefusedScope => {
				let (status, mut body) = refused(
					StatusCode::FORBIDDEN,
					"MISSING_SCOPES",
					"This app hasn't been granted all required scopes.",
				);
				body["errors"] = json!([{
					"message": "One or more of the following is required.",
					"context": {
						"missingScopes": ["crm.objects.contacts.read"],
					},
				}]);
				(status, body)
			}
			MockRefusal::Forbidden => refused(
				StatusCode::FORBIDDEN,
				"BANNED",
				"You do not have permission.",
			),
			// by its [headers](https://developers.hubspot.com/docs/developer-tooling/platform/usage-guidelines),
			// none of which says when to ask again but by its interval, and
			// search answers with none of them, so there `retry-after` stands
			// in for the wait
			MockRefusal::Throttled { wait } => {
				let mut response = limited("TEN_SECONDLY_ROLLING");
				let is_search =
					request.path().last().is_some_and(|part| part == "search");
				let (name, value) = match is_search {
					true => (
						"retry-after",
						wait.as_secs_f64().ceil().to_string(),
					),
					false => (
						"X-HubSpot-RateLimit-Interval-Milliseconds",
						wait.as_millis().to_string(),
					),
				};
				response.parts.headers.set_raw(name, &value);
				return response.xsome();
			}
			MockRefusal::QuotaSpent => return limited("DAILY").xsome(),
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => refused(
				StatusCode::SERVICE_UNAVAILABLE,
				"SERVICE_UNAVAILABLE",
				"HubSpot is temporarily unavailable.",
			),
			// a page is an id or a place, and none is said to lapse
			MockRefusal::CursorExpired => return None,
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				let body = json!({ "properties": { "firstname": "Wren" } });
				account.write(None, &body);
			}
			MockEvent::Changes { .. } => {
				account.contacts[0].modified = Timestamp::now();
			}
			MockEvent::Vanishes { .. } => {
				account.contacts[0].is_archived = true;
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<HubSpotAccount bx:ref="hubspot" name="studio" secret="hubspot"/>
			<HubSpot account=$entity:hubspot {product}/>"#
		)
	}

	fn audience(id: u64) -> AudienceId {
		AudienceId::parse(&id.to_string()).unwrap()
	}

	fn contact(id: u64) -> ContactId {
		ContactId::parse(&id.to_string()).unwrap()
	}

	fn evidence() -> ConsentEvidence {
		ConsentEvidence {
			source: "ticked the box".into(),
			agreed: Timestamp::now(),
		}
	}

	fn withheld<T: core::fmt::Debug>(answer: Result<T>) -> SubscriptionState {
		match answer.unwrap_err().downcast_ref::<NewsletterError>() {
			Some(NewsletterError::Withheld { state }) => state.clone(),
			other => panic!("{other:?} withholds nobody"),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_newsletters() {
		let campaigns = (1..=EMAILS)
			.rev()
			.map(|index| Campaign {
				id: CampaignId::parse(&(5_000 + index).to_string()).unwrap(),
				name: format!("Issue {index}").into(),
				state: match index {
					120 => CampaignState::Draft,
					119 => CampaignState::Scheduled,
					118 => CampaignState::Sending,
					117 => CampaignState::Unknown("AUTOMATED".into()),
					_ => CampaignState::Sent,
				},
			})
			.collect();
		let ids = NewsletterMockIds {
			audiences: vec![audience(MARKETING), audience(RECIPES)],
			audience: audience(RECIPES),
			confirmed: None,
			missing: audience(12345678),
			subscriptions: [
				("ada@example.com", SubscriptionState::Subscribed),
				("left@example.com", SubscriptionState::Unsubscribed),
			]
			.map(|(email, state)| (email.into(), state))
			.into(),
			campaigns,
			report: Some((
				CampaignId::parse("5007").unwrap(),
				CampaignReport {
					recipients: 1_000,
					unique_opens: 298,
					clicks: 132,
					unsubscribed: 43,
					bounced: 15,
				},
			)),
		};
		MockTransport::new(MockHubSpot::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				NewsletterClient::run(news, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let mock = MockHubSpot::default();
		let (archived, contacts) =
			mock.account()
				.contacts
				.clone()
				.into_iter()
				.partition::<Vec<_>, _>(|held| held.is_archived);
		let ids = ContactMockIds {
			archived: Some(contact(archived[0].id)),
			contact: contact(contacts[0].id),
			contacts: contacts.iter().map(|held| contact(held.id)).collect(),
			email: "person1@example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("+15005550006".into()),
				company_name: Some("Example Corporation".into()),
				custom_fields: [
					("favorite_food".into(), Value::from("burger")),
					("visits".into(), Value::parse_json("3").unwrap()),
					("is_member".into(), Value::Bool(false)),
				]
				.into(),
				..default()
			},
		};
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		MockTransport::new(MockHubSpot::default())
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let feed = scene.feed("contacts").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// An import changes thousands in one moment, and one of them changing
	/// again as they are read moves no other past a page.
	#[beet::test(timeout_ms = 30_000)]
	async fn pages_what_changed_at_once() {
		let mock = MockHubSpot::default();
		let since = hours_ago(1);
		for held in &mut mock.account().contacts {
			held.modified = since;
		}
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let mut seen = Vec::new();
				let mut page = None;
				loop {
					let found = contacts.list_updated(since, page).await?;
					seen.extend(found.items.into_iter().map(|held| held.id));
					account.account().contacts[0].modified = Timestamp::now();
					match found.next {
						Some(next) => page = Some(next),
						None => break,
					}
				}
				seen.len().xpect_eq(CONTACTS);
				seen.iter().collect::<HashSet<_>>().len().xpect_eq(CONTACTS);
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever opted out of everything is out of each, though each still says
	/// they are in, and out of one brand is out of that brand's alone.
	#[beet::test]
	async fn heeds_who_opted_out_of_all() {
		let mock = MockHubSpot::default();
		{
			let mut account = mock.account();
			let email = "brand@example.com".to_string();
			for id in [MARKETING, RECIPES] {
				account
					.statuses
					.insert((email.clone(), id), ("SUBSCRIBED", hours_ago(9)));
			}
			account.opted_out.insert(email, Some(BRAND));
		}
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				let state = async |id: u64, email: &str| {
					news.subscription(audience(id), email.into())
						.await
						.unwrap()
						.state
				};
				let all = "Everything@example.com";
				for id in [MARKETING, RECIPES] {
					state(id, all)
						.await
						.xpect_eq(SubscriptionState::Unsubscribed);
				}
				withheld(
					news.subscribe(audience(RECIPES), all, evidence()).await,
				)
				.xpect_eq(SubscriptionState::Unsubscribed);
				state(MARKETING, "brand@example.com")
					.await
					.xpect_eq(SubscriptionState::Unsubscribed);
				state(RECIPES, "brand@example.com")
					.await
					.xpect_eq(SubscriptionState::Subscribed);
				OK
			})
			.await
			.unwrap();
	}

	/// Who leaves between being read and being added is taken out again.
	#[beet::test]
	async fn puts_nobody_back() {
		let mock = MockHubSpot::default();
		let email = "wren@example.com";
		mock.account().leaving = Some(email.into());
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				withheld(
					news.subscribe(audience(RECIPES), email, evidence()).await,
				)
				.xpect_eq(SubscriptionState::Unsubscribed);
				account.account().statuses[&(email.to_string(), RECIPES)]
					.0
					.xpect_eq("UNSUBSCRIBED");
				OK
			})
			.await
			.unwrap();
	}

	/// What was never sent has no numbers, which is not that nobody read it.
	#[beet::test]
	async fn reports_no_draft() {
		MockTransport::new(MockHubSpot::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				news.campaign_report(CampaignId::parse("5120")?)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no statistics");
				OK
			})
			.await
			.unwrap();
	}

	/// The id of a contact merged into another answers the one left.
	#[beet::test]
	async fn follows_a_merge() {
		let mock = MockHubSpot::default();
		let ids = mock.account().contacts[..2]
			.iter()
			.map(|held| held.id)
			.collect::<Vec<_>>();
		{
			let mut account = mock.account();
			account
				.merged
				.insert(ids[1].to_string(), ids[0].to_string());
			account.contacts.remove(1);
		}
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let left = contact(ids[0]);
				contacts
					.get(contact(ids[1]))
					.await?
					.unwrap()
					.id
					.xpect_eq(left.clone());
				let update = ContactUpdate {
					phone: FieldUpdate::Set("+15005550006".into()),
					..default()
				};
				contacts
					.update(contact(ids[1]), update)
					.await?
					.id
					.xpect_eq(left);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn refuses_an_address_taken() {
		MockTransport::new(MockHubSpot::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let refused = |answer: Result<Contact>| {
					answer
						.unwrap_err()
						.downcast_ref::<ContactError>()
						.cloned()
						.unwrap()
				};
				let taken = ContactError::Taken {
					field: "email".into(),
				};
				// 1. known by a name alone
				let details = |email: Option<&str>| ContactDetails {
					given_name: Some("Wren".into()),
					email: email.map(SmolStr::new),
					..default()
				};
				let held =
					contacts.create(details(None), CallToken::mint()).await?;
				held.details.email.clone().xpect_none();
				// 2. as another is
				let email = "Person2@example.com";
				let answer = contacts
					.create(details(Some(email)), CallToken::mint())
					.await;
				refused(answer).xpect_eq(taken.clone());
				let update = ContactUpdate {
					email: FieldUpdate::Set(email.into()),
					..default()
				};
				refused(contacts.update(held.id, update).await).xpect_eq(taken);
				// 3. by nothing HubSpot takes one by
				let phone = ContactDetails {
					phone: Some("+15005550006".into()),
					..default()
				};
				let answer = contacts.create(phone, CallToken::mint()).await;
				refused(answer).xpect_eq(ContactError::Missing {
					field: "email".into(),
				});
				OK
			})
			.await
			.unwrap();
	}

	/// A property made since the last look is found, one cleared is gone, and
	/// one that is not the account's own is refused with nothing sent.
	#[beet::test]
	async fn keeps_custom_fields() {
		let mock = MockHubSpot::default();
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let id = contact(account.account().contacts[0].id);
				let set = |fields: Vec<(&str, FieldUpdate<Value>)>| {
					contacts.update(id.clone(), ContactUpdate {
						custom_fields: fields
							.into_iter()
							.map(|(name, value)| (name.into(), value))
							.collect(),
						..default()
					})
				};
				set(vec![("favorite_food", FieldUpdate::Set("burger".into()))])
					.await?;
				account
					.account()
					.properties
					.insert("desk".into(), ("string", false));
				set(vec![
					("favorite_food", FieldUpdate::Clear),
					("desk", FieldUpdate::Set("7".into())),
				])
				.await?
				.details
				.custom_fields
				.xpect_eq([("desk".into(), Value::from("7"))].into());
				for (name, value) in [
					("jobtitle", Value::from("Manager")),
					("desk", Value::List(vec!["7".into()])),
				] {
					let writes = || {
						scene
							.mock
							.calls()
							.iter()
							.filter(|call| {
								call.method.eq_ignore_ascii_case("patch")
							})
							.count()
					};
					let before = writes();
					set(vec![(name, FieldUpdate::Set(value))])
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(name);
					writes().xpect_eq(before);
				}
				OK
			})
			.await
			.unwrap();
	}
}
