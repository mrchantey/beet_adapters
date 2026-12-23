//! [`MockWix`], one site.
//!
//! Written from the schemas and examples of Wix's
//! [reference](https://dev.wix.com/docs/api-reference), each page cited where
//! it is answered.
use super::rows::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

pub const SITE: &str = "6f3a1c52-0d4e-4b8a-9c71-2e5d8f60ab14";
/// How many there are of most things, over three pages.
pub const MANY: usize = 230;
pub const DAY: i64 = 24 * 60 * 60 * 1_000;

/// A clone is the same site.
#[derive(Clone)]
pub struct MockWix(Arc<Mutex<MockSite>>);

pub struct MockSite {
	/// Each draft post, those that are out included.
	pub drafts: Vec<Json>,
	/// What readers see, under the ids of their drafts.
	pub posts: Vec<Json>,
	pub forms: Vec<Json>,
	pub submissions: Vec<Json>,
	/// `V1_CATALOG`, `V3_CATALOG` or `STORES_NOT_INSTALLED`.
	pub version: &'static str,
	pub products_one: Vec<Json>,
	pub products_three: Vec<Json>,
	pub orders: Vec<Json>,
	/// The transactions of each of `orders`.
	pub transactions: Vec<Json>,
	pub contacts: Vec<Json>,
	/// How many more writes of a contact come just after another's.
	pub races: usize,
	/// Whether its cursors lead nowhere new.
	pub is_circling: bool,
	/// Every cursor told.
	pub cursors: Vec<SiteCursor>,
	/// How many things were made since.
	pub made: usize,
}

/// A status, a code and what is said.
pub type Refused = (u16, &'static str, &'static str);
pub type SiteAnswer = std::result::Result<Json, Refused>;

pub const MISSING: Refused = (404, "NOT_FOUND", "Not found.");
pub const INVALID: Refused =
	(400, "INVALID_ARGUMENT", "The request is not valid.");
const DUPLICATE: Refused = (
	409,
	"DUPLICATE_CONTACT_EXISTS",
	"A contact with this email or phone already exists.",
);

pub fn time(millis: i64) -> String {
	Timestamp::from_millis(millis).format_iso8601()
}

pub fn millis(time: &Json) -> i64 {
	Timestamp::parse_rfc3339(time.as_str().unwrap())
		.unwrap()
		.millis()
}

pub fn now() -> i64 { Timestamp::now().millis() }

/// Dollars by cents, as text.
pub fn usd(cents: i64) -> Json {
	let amount = format!("{}.{:02}", cents / 100, cents % 100);
	json!({ "amount": amount, "formattedAmount": format!("${amount}") })
}

/// The id of the row of this number, of the shape its own have.
pub fn id(kind: &str, index: usize) -> String {
	format!("{kind}-0000-4000-8000-{index:012}")
}

pub const POST: &str = "aaaaaaaa";
pub const FORM: &str = "bbbbbbbb";
pub const SUBMISSION: &str = "cccccccc";
pub const PRODUCT: &str = "dddddddd";
pub const VARIANT: &str = "eeeeeeee";
pub const ORDER: &str = "11111111";
pub const PAYMENT: &str = "22222222";
pub const REFUND: &str = "33333333";
pub const CONTACT: &str = "44444444";

/// Set each field of `row` that `change` names.
pub fn merge(row: &mut Json, change: Json) {
	for (key, value) in change.as_object().unwrap() {
		row[key] = value.clone();
	}
}

pub fn by_id<'a>(rows: &'a [Json], id: &str) -> Result<&'a Json, Refused> {
	rows.iter().find(|row| row["id"] == id).ok_or(MISSING)
}

pub fn by_id_mut<'a>(
	rows: &'a mut [Json],
	id: &str,
) -> std::result::Result<&'a mut Json, Refused> {
	rows.iter_mut().find(|row| row["id"] == id).ok_or(MISSING)
}

impl MockSite {
	fn new() -> Self {
		let mut this = Self {
			drafts: Vec::new(),
			posts: Vec::new(),
			forms: Vec::new(),
			submissions: Vec::new(),
			version: "V3_CATALOG",
			products_one: Vec::new(),
			products_three: Vec::new(),
			orders: Vec::new(),
			transactions: Vec::new(),
			contacts: Vec::new(),
			races: 0,
			is_circling: false,
			cursors: Vec::new(),
			made: 0,
		};
		// one a day, the last of them two days ago
		let made = |index: usize| now() - (MANY + 1 - index) as i64 * DAY;
		this.ask();
		for index in 0..MANY {
			this.write(made(index));
			this.submit(made(index));
			this.sell_one(made(index));
			this.order(made(index));
			this.meet(made(index));
		}
		// fewer, each being read alone
		for index in MANY - 60..MANY {
			this.sell_three(made(index));
		}
		// one bought long ago
		this.order(now() - 500 * DAY);
		this
	}

	/// The forms of its editor, and one of another app's. By
	/// [Get Form](https://dev.wix.com/docs/api-reference/crm/forms/form-schemas/get-form).
	fn ask(&mut self) {
		let rich = |text: &str| {
			json!({ "nodes": [{
				"type": "PARAGRAPH",
				"nodes": [{ "type": "TEXT", "textData": { "text": text } }],
			}] })
		};
		let options = |options: &[(&str, &str)]| {
			options
				.iter()
				.map(|(value, label)| {
					json!({ "id": id("55555555", 0), "value": value,
						"label": label })
				})
				.collect::<Vec<_>>()
		};
		let sizes = options(&[("size-s", "Small"), ("size-l", "Large")]);
		let labeled = |label: &str| json!({ "label": label });
		let mut fields = Vec::new();
		let mut field = |target: &str,
		                 identifier: &str,
		                 (kind, kind_options): (&str, &str),
		                 (component, component_options): (&str, &str),
		                 validation: Json,
		                 shown: Json| {
			let index = fields.len();
			fields.push(json!({
				"id": id("66666666", index),
				"hidden": false,
				"identifier": identifier,
				"fieldType": "INPUT",
				"inputOptions": {
					"target": target,
					"pii": false,
					"required": index == 0,
					"inputType": kind,
					"readOnly": false,
					kind_options: {
						"validation": validation,
						"componentType": component,
						component_options: shown,
					},
				},
			}));
		};
		const STRING: (&str, &str) = ("STRING", "stringOptions");
		const NUMBER: (&str, &str) = ("NUMBER", "numberOptions");
		const ARRAY: (&str, &str) = ("ARRAY", "arrayOptions");
		const TEXT: (&str, &str) = ("TEXT_INPUT", "textInputOptions");
		field(
			"first_name_1a2b",
			"CONTACTS_FIRST_NAME",
			STRING,
			TEXT,
			json!({}),
			json!({ "label": "First name", "description": rich("As on your card.") }),
		);
		field(
			"story",
			"TEXT_AREA",
			STRING,
			TEXT,
			json!({}),
			labeled("Story"),
		);
		field(
			"email",
			"CONTACTS_EMAIL",
			STRING,
			TEXT,
			json!({ "format": "EMAIL" }),
			labeled("Email"),
		);
		field(
			"phone",
			"CONTACTS_PHONE",
			STRING,
			("PHONE_INPUT", "phoneInputOptions"),
			json!({ "format": "PHONE", "phoneOptions": {} }),
			labeled("Phone"),
		);
		field(
			"guests",
			"NUMBER_INPUT",
			NUMBER,
			("NUMBER_INPUT", "numberInputOptions"),
			json!({ "minimum": 1.0, "maximum": 8.0 }),
			labeled("Guests"),
		);
		field(
			"rating",
			"RATING_INPUT",
			NUMBER,
			("RATING_INPUT", "ratingInputOptions"),
			json!({ "enum": [1, 2, 3, 4, 5] }),
			labeled("How was it?"),
		);
		field(
			"agree",
			"CHECKBOX",
			("BOOLEAN", "booleanOptions"),
			("CHECKBOX", "checkboxOptions"),
			json!({}),
			json!({ "label": rich("I agree to the terms") }),
		);
		field(
			"day",
			"DATE_PICKER",
			STRING,
			("DATE_PICKER", "datePickerOptions"),
			json!({ "format": "DATE" }),
			labeled("Day"),
		);
		field(
			"hour",
			"TIME_INPUT",
			STRING,
			("TIME_INPUT", "timeInputOptions"),
			json!({ "format": "TIME" }),
			labeled("Hour"),
		);
		field(
			"size",
			"RADIO_GROUP",
			STRING,
			("RADIO_GROUP", "radioGroupOptions"),
			json!({ "enum": ["size-s", "size-l"] }),
			json!({ "label": "Size", "options": sizes }),
		);
		field(
			"color",
			"DROPDOWN",
			STRING,
			("DROPDOWN", "dropdownOptions"),
			json!({}),
			json!({ "label": "Color", "options": options(&[("red", "Red")]),
				"customOption": { "label": "Another" } }),
		);
		field(
			"extras",
			"CHECKBOX_GROUP",
			ARRAY,
			("CHECKBOX_GROUP", "checkboxGroupOptions"),
			json!({ "items": { "stringOptions": {} } }),
			json!({ "label": "Extras",
				"options": options(&[("w", "Wrapping"), ("c", "Card")]) }),
		);
		field(
			"plan",
			"FILE_UPLOAD",
			("WIX_FILE", "wixFileOptions"),
			("FILE_UPLOAD", "fileUploadOptions"),
			json!({}),
			labeled("Plan"),
		);
		field(
			"address",
			"MULTILINE_ADDRESS",
			("ADDRESS", "addressOptions"),
			("MULTILINE_ADDRESS", "multilineAddressOptions"),
			json!({}),
			labeled("Address"),
		);
		let items = fields
			.iter()
			.enumerate()
			.map(|(row, field)| {
				json!({ "fieldId": field["id"], "row": row, "column": 0,
					"width": 12, "height": 1 })
			})
			.collect::<Vec<_>>();
		// a button, and all of them in no order
		fields.push(json!({
			"id": id("66666666", 99),
			"identifier": "SUBMIT_BUTTON",
			"fieldType": "DISPLAY",
			"displayOptions": { "displayFieldType": "PAGE_NAVIGATION" },
		}));
		fields.reverse();
		for (index, name, namespace) in [
			(0, "Order a print", "wix.form_app.form"),
			(1, "Ask us", "wix.form_app.form"),
			(2, "Book a room", "wix.bookings.v2.bookings"),
		] {
			self.forms.push(json!({
				"id": id(FORM, index),
				"revision": "3",
				"namespace": namespace,
				"name": name,
				"createdDate": time(now() - 900 * DAY + index as i64),
				"updatedDate": time(now() - 800 * DAY),
				"enabled": true,
				"formFields": fields,
				"steps": [{ "id": id("77777777", 0), "name": "One",
					"hidden": false, "layout": { "large": {
						"items": items, "columns": 12 } } }],
				"formRules": [],
			}));
		}
	}

	/// By [Get Submission](https://dev.wix.com/docs/api-reference/crm/forms/form-submissions/get-submission).
	pub fn submit(&mut self, submitted: i64) {
		let index = self.submissions.len();
		self.submissions.push(json!({
			"id": id(SUBMISSION, index),
			"formId": id(FORM, 0),
			"namespace": "wix.form_app.form",
			"status": match index {
				1 => "PENDING",
				2 => "PAYMENT_WAITING",
				_ => "CONFIRMED",
			},
			"submissions": {
				"first_name_1a2b": format!("Wren {index}"),
				"story": "",
				"email": "wren@example.com",
				"guests": 2,
				"rating": 5,
				"agree": true,
				"day": "2027-03-01",
				"hour": "14:30:00",
				"size": "size-l",
				"color": "Teal",
				"extras": ["w", "c"],
				"plan": [{ "fileId": "plan.pdf", "displayName": "plan.pdf",
					"url": "https://files.example.com/plan.pdf" }],
				"address": { "city": "Wollongong", "country": "AU" },
				// of a question the form asks no more
				"nickname": "Wrenny",
			},
			"createdDate": time(submitted),
			"updatedDate": time(submitted),
			"seen": false,
			"extendedFields": {},
		}));
	}

	/// By [Contact Object](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/contact-object).
	pub fn meet(&mut self, changed: i64) {
		let index = self.contacts.len();
		self.contacts.push(json!({
			"id": id(CONTACT, index),
			"revision": "1",
			"createdDate": time(changed - DAY),
			"updatedDate": time(changed),
			"name": { "first": format!("Given {index}"),
				"last": format!("Family {index}") },
			"email": { "email": format!("person{index}@example.com"),
				"subscriptionStatus": { "status": "NOT_SET" } },
			"phone": { "tag": "MOBILE", "phone": format!("02555{index:05}"),
				"subscriptionStatus": { "status": "NOT_SET" } },
			"company": { "name": "Paper Shop", "jobTitle": "Printer" },
		}));
	}

	/// Write `contact` over the row of this place, refused where another has
	/// its email or phone, by
	/// [Matching Contacts](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/matching-contacts).
	fn keep_contact(&mut self, index: usize, body: &Json) -> SiteAnswer {
		let change = body["contact"].as_object().ok_or(INVALID)?;
		let mut row = self.contacts.get(index).cloned().unwrap_or_else(|| {
			json!({
				"id": id(CONTACT, index),
				"revision": "0",
				"createdDate": time(now()),
			})
		});
		for (key, value) in change {
			match key.as_str() {
				"revision" => continue,
				"email" if value["email"].is_string() => {
					let email = value["email"].as_str().unwrap().trim();
					row["email"] = json!({ "email": email.to_lowercase() });
				}
				"phone" if value["phone"].is_string() => {
					row["phone"] = value.clone();
				}
				"email" | "phone" if !value.is_null() => return Err(INVALID),
				"name" | "company" | "email" | "phone" => {
					row[key] = value.clone();
				}
				_ => return Err(INVALID),
			}
		}
		if ["name", "email", "phone"]
			.iter()
			.all(|key| row[key].is_null())
		{
			return Err((
				400,
				"INSUFFICIENT_CONTACT_DATA",
				"A name, an email or a phone is needed.",
			));
		}
		let is_taken = self.contacts.iter().any(|held| {
			held["id"] != row["id"]
				&& [("email", "email"), ("phone", "phone")].iter().any(
					|(key, name)| {
						!row[key][name].is_null()
							&& held[key][name] == row[key][name]
					},
				)
		});
		if is_taken && body["allowDuplicates"] != true {
			return Err(DUPLICATE);
		}
		let revision =
			row["revision"].as_str().unwrap().parse::<usize>().unwrap();
		row["revision"] = (revision + 1).to_string().into();
		row["updatedDate"] = time(now()).into();
		match self.contacts.get_mut(index) {
			Some(held) => *held = row.clone(),
			None => self.contacts.push(row.clone()),
		}
		Ok(json!({ "contact": row }))
	}

	fn people(
		&mut self,
		method: &str,
		path: &[&str],
		body: &Json,
	) -> SiteAnswer {
		const CONTACTS: Queried = Queried {
			name: "contacts",
			paging: "pagingMetadata",
			tells_next: true,
			filters: &[
				"id",
				"createdDate",
				"updatedDate",
				"email.email",
				"phone.phone",
				"externalId",
			],
			sorts: &["createdDate", "updatedDate"],
		};
		match (method, path) {
			("POST", ["query"]) => CONTACTS.page(
				&mut self.cursors,
				self.is_circling,
				&body["query"],
				&self.contacts,
			),
			("GET", [id]) => {
				Ok(json!({ "contact": by_id(&self.contacts, id)? }))
			}
			("POST", []) => self.keep_contact(self.contacts.len(), body),
			("PATCH", [id]) => {
				let index = self
					.contacts
					.iter()
					.position(|held| held["id"] == *id)
					.ok_or(MISSING)?;
				if self.races > 0 {
					self.races -= 1;
					let revision = 100 + self.races;
					self.contacts[index]["revision"] =
						revision.to_string().into();
				}
				if body["contact"]["revision"]
					!= self.contacts[index]["revision"]
				{
					return Err((409, "", ""));
				}
				self.keep_contact(index, body)
			}
			_ => Err(MISSING),
		}
	}

	/// The [form schemas](https://dev.wix.com/docs/api-reference/crm/forms/form-schemas/query-forms)
	/// and [submissions](https://dev.wix.com/docs/api-reference/crm/forms/form-submissions/query-submissions-by-namespace).
	fn answered(
		&mut self,
		method: &str,
		path: &[&str],
		body: &Json,
	) -> SiteAnswer {
		const FORMS: Queried = Queried {
			name: "forms",
			paging: "metadata",
			tells_next: true,
			filters: &["id", "namespace", "createdDate", "updatedDate", "name"],
			sorts: &["id", "createdDate", "updatedDate", "name"],
		};
		const SUBMISSIONS: Queried = Queried {
			name: "submissions",
			paging: "metadata",
			tells_next: true,
			filters: &[
				"id",
				"createdDate",
				"updatedDate",
				"formId",
				"namespace",
				"status",
			],
			sorts: &["id", "createdDate", "updatedDate"],
		};
		let query = &body["query"];
		let is_first = query["cursorPaging"]["cursor"].is_null();
		match (method, path) {
			("POST", ["form-schema-service", "v4", "forms", "query"]) => {
				let namespace = &body["namespace"];
				if namespace.is_string() != is_first {
					return Err(INVALID);
				}
				let rows = self
					.forms
					.iter()
					.filter(|form| !is_first || form["namespace"] == *namespace)
					.cloned()
					.collect::<Vec<_>>();
				FORMS.page(&mut self.cursors, self.is_circling, query, &rows)
			}
			("GET", ["form-schema-service", "v4", "forms", id]) => {
				Ok(json!({ "form": by_id(&self.forms, id)? }))
			}
			(
				"POST",
				[
					"form-submission-service",
					"v4",
					"submissions",
					"namespace",
					"query",
				],
			) => {
				if is_first && !query["filter"]["namespace"].is_string() {
					return Err(INVALID);
				}
				SUBMISSIONS.page(
					&mut self.cursors,
					self.is_circling,
					query,
					&self.submissions,
				)
			}
			("GET", ["form-submission-service", "v4", "submissions", id]) => {
				Ok(json!({ "submission": by_id(&self.submissions, id)? }))
			}
			_ => Err(MISSING),
		}
	}

	fn answer(&mut self, parts: &RequestParts, body: &Bytes) -> SiteAnswer {
		let header = |name: &str| parts.headers.first_raw(name);
		let url = parts.url();
		let path = url.path().iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let method = parts.method().as_str();
		// 1. a file, at an address signed for it and given no key
		if url.host() == Some("upload.wixmp.com") {
			assert_eq!(header("authorization"), None);
			assert_eq!(header("wix-site-id"), None);
			assert_eq!(
				(method, path.as_slice()),
				("PUT", &["upload", "signed"][..])
			);
			return self.keep_file(header("content-type").unwrap(), body);
		}
		// 2. a call, its key bare
		assert_eq!(url.host(), Some("www.wixapis.com"));
		if header("authorization")
			.is_none_or(|key| key.is_empty() || key.starts_with("Bearer"))
		{
			return Err((401, "", ""));
		}
		assert_eq!(header("wix-site-id"), Some(SITE));
		if ["POST", "PATCH"].contains(&method) {
			assert_eq!(header("content-type"), Some("application/json"));
		}
		let body = serde_json::from_slice::<Json>(body).unwrap_or_default();
		match (method, path.as_slice()) {
			// https://dev.wix.com/docs/api-reference/business-management/site-properties/properties/get-site-properties
			("GET", ["site-properties", "v4", "properties"]) => Ok(json!({
				"version": "12",
				"properties": {
					"siteDisplayName": "Paper Shop",
					"businessName": "Paper Shop Pty",
					"paymentCurrency": "USD",
					"language": "en",
				},
			})),
			(_, ["blog", "v3", path @ ..]) => {
				self.blog(method, path, url.params(), &body)
			}
			(
				"POST",
				["ricos", "v1", "ricos-document", "convert", "to-ricos"],
			) => Self::convert(&body),
			("POST", ["site-media", "v1", "files", "generate-upload-url"]) => {
				let is_whole = body["mimeType"].is_string()
					&& body["fileName"].is_string()
					&& body["sizeInBytes"].is_string();
				match is_whole {
					true => Ok(json!({
						"uploadUrl": "https://upload.wixmp.com/upload/signed",
					})),
					false => Err(INVALID),
				}
			}
			(_, ["form-schema-service" | "form-submission-service", ..]) => {
				self.answered(method, &path, &body)
			}
			(_, ["stores" | "stores-reader", ..]) => {
				self.sold(method, &path, url.params(), &body)
			}
			(_, ["ecom", "v1", path @ ..]) => self.bought(method, path, &body),
			(_, ["contacts", "v5", "contacts", path @ ..]) => {
				self.people(method, path, &body)
			}
			_ => Err(MISSING),
		}
	}
}

impl Default for MockWix {
	fn default() -> Self { Self(Arc::new(Mutex::new(MockSite::new()))) }
}

impl MockWix {
	pub fn site(&self) -> MutexGuard<'_, MockSite> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By [About Errors](https://dev.wix.com/docs/api-reference/articles/work-with-wix-apis/troubleshooting/about-errors),
	/// one of Wix's own saying nothing but its status.
	fn refused((status, code, message): Refused) -> Response {
		let details = match code {
			"" => json!({}),
			code => json!({ "applicationError": {
				"code": code, "description": message, "data": {},
			} }),
		};
		Response::from_status_body(
			StatusCode::new(status),
			json!({ "message": message, "details": details }).to_string(),
			MediaType::Json,
		)
	}
}

impl VendorMock for MockWix {
	fn install(&self, app: &mut App) { app.add_plugins(WixPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.site().answer(&parts, &body) {
				Ok(answer) => Response::from_status_body(
					StatusCode::OK,
					answer.to_string(),
					MediaType::Json,
				)
				.xok(),
				Err(refused) => Self::refused(refused).xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		Self::refused(match refusal {
			MockRefusal::LapsedToken => (401, "", ""),
			MockRefusal::RefusedScope => {
				(403, "PERMISSION_DENIED", "Permission denied.")
			}
			// which says no time
			MockRefusal::Throttled { .. } => (429, "", ""),
			MockRefusal::NotFound => MISSING,
			MockRefusal::Unavailable => (503, "", ""),
			// a permission is all it denies, it has no quota beside its pace,
			// and a cursor is not said to lapse
			MockRefusal::Forbidden
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		})
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut site = self.site();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"articles" => {
					site.write(now());
				}
				"form-responses" => site.submit(now()),
				"catalog" if site.version == "V1_CATALOG" => {
					site.sell_one(now())
				}
				"catalog" => site.sell_three(now()),
				"contacts" => site.meet(now()),
				_ => site.order(now()),
			},
			MockEvent::Changes { .. } => {
				site.orders[20]["updatedDate"] = time(now()).into();
			}
			MockEvent::Vanishes { .. } => {}
		}
	}
}
