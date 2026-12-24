//! Airtable as its [reference](https://airtable.com/developers/web/api/introduction)
//! has it, with one base of three tables.
use crate::feed::*;
use crate::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map as JsonMap;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Clone)]
struct MockAirtable(Arc<Mutex<MockBase>>);

#[derive(Default)]
struct MockBase {
	tables: Vec<MockTable>,
	webhooks: Vec<MockWebhook>,
	/// Ids given out, of rows and webhooks.
	made: usize,
	transactions: u64,
	/// How many more rows there is room for.
	room: Option<usize>,
}

struct MockTable {
	id: &'static str,
	name: &'static str,
	/// The first being the primary one.
	fields: Vec<Json>,
	rows: Vec<MockRow>,
}

#[derive(Clone)]
struct MockRow {
	id: String,
	cells: JsonMap<String, Json>,
}

struct MockWebhook {
	/// As `List webhooks` tells it.
	told: Json,
	payloads: Vec<Json>,
}

struct AirtableRefusal(u16, Json);

type Answered<T = Json> = Result<T, AirtableRefusal>;

impl AirtableRefusal {
	/// By [errors](https://airtable.com/developers/web/api/errors).
	fn new(status: u16, code: &str, message: &str) -> Self {
		Self(
			status,
			json!({ "error": { "type": code, "message": message } }),
		)
	}
	fn invalid(code: &str, message: impl Into<String>) -> Self {
		Self::new(422, code, &message.into())
	}
	fn not_found() -> Self { Self(404, json!({ "error": "NOT_FOUND" })) }
	fn model() -> Self {
		Self::new(
			403,
			"INVALID_PERMISSIONS_OR_MODEL_NOT_FOUND",
			"Invalid permissions, or the requested model was not found. Check \
			 that both your user and your token have the required permissions, \
			 and that the model names and/or ids are correct.",
		)
	}
	fn respond(&self) -> Response {
		Response::with_json(&self.1)
			.unwrap()
			.with_status(StatusCode::new(self.0))
	}
}

const TOKEN: &str = "mock-credential-pat";
const BASE: &str = "appOrders00000001";
const ORDERS: &str = "tblOrders00000001";
const TWINS: &str = "tblTwins000000001";
const STATES: [&str; 3] = ["New", "Fired", "Collected"];
const HOOK_URL: &str = "https://example.com/changes/hook/airtable";

/// A field of the orders by its name.
fn field(name: &str) -> String { format!("fldOrders{name}") }

impl MockTable {
	fn field(&self, id: &str) -> Option<&Json> {
		self.fields.iter().find(|field| field["id"] == id)
	}

	/// A row by each field's id, what is worked out with it.
	fn record(&self, row: &MockRow) -> Json {
		let mut fields = row.cells.clone();
		if self.id == ORDERS
			&& let Some(cups) = fields.get(&field("Cups"))
		{
			let double = cups.as_f64().unwrap() * 2.;
			// one that comes to no number is an object saying so, as in the
			// vendor's client: https://pypi.org/project/pyairtable/3.5.1/
			let double = match double.is_finite() {
				true => json!(double),
				false => json!({ "error": "#ERROR!" }),
			};
			fields.insert(field("Double"), double);
		}
		json!({
			"id": row.id,
			"createdTime": "2027-02-01T00:00:00.000Z",
			"fields": fields,
		})
	}

	/// Refuses a value of another type, there being no `typecast`, by
	/// [cell values](https://airtable.com/developers/web/api/field-model).
	fn check(&self, fields: &Json) -> Answered<JsonMap<String, Json>> {
		let fields = fields.as_object().ok_or_else(|| {
			AirtableRefusal::invalid(
				"INVALID_REQUEST_UNKNOWN",
				"Invalid request: parameter validation failed.",
			)
		})?;
		for (id, value) in fields {
			let field = self.field(id).ok_or_else(|| {
				AirtableRefusal::invalid(
					"UNKNOWN_FIELD_NAME",
					format!("Unknown field name: \"{id}\""),
				)
			})?;
			if value.is_null() {
				continue;
			}
			let fits = match field["type"].as_str().unwrap() {
				"singleLineText" | "multilineText" | "email" => {
					value.is_string()
				}
				"number" => value.is_number(),
				"checkbox" => value.is_boolean(),
				"date" => {
					value.as_str().is_some_and(|day| Date::parse(day).is_ok())
				}
				"singleSelect" => {
					if !STATES.map(Json::from).contains(value) {
						return Err(AirtableRefusal::invalid(
							"INVALID_MULTIPLE_CHOICE_OPTIONS",
							format!(
								"Insufficient permissions to create new \
								 select option {value}"
							),
						));
					}
					true
				}
				_ => false,
			};
			if !fits {
				return Err(AirtableRefusal::invalid(
					"INVALID_VALUE_FOR_COLUMN",
					format!("Field \"{id}\" cannot accept the provided value"),
				));
			}
		}
		fields.clone().xok()
	}

	/// Whether `formula` is true of `row`, the three this adapter writes:
	/// `{Name}="text"`, `{Name}=5` and `RECORD_ID()="rec1"`.
	fn matches(&self, formula: &str, row: &MockRow) -> Answered<bool> {
		let refuse = || {
			AirtableRefusal::invalid(
				"INVALID_FILTER_BY_FORMULA",
				"The formula for filtering records is invalid",
			)
		};
		// one row by its id, by the formula functions reference:
		// https://support.airtable.com/docs/formula-field-reference
		if let Some(id) = formula
			.strip_prefix("RECORD_ID()=\"")
			.and_then(|rest| rest.strip_suffix('"'))
		{
			return (row.id == id).xok();
		}
		let (name, value) = formula
			.strip_prefix('{')
			.and_then(|rest| rest.split_once("}="))
			.ok_or_else(refuse)?;
		let field = self
			.fields
			.iter()
			.find(|field| field["name"] == name)
			.ok_or_else(refuse)?;
		let cell = &self.record(row)["fields"][field["id"].as_str().unwrap()];
		match value.strip_prefix('"') {
			Some(text) => {
				let mut read = String::new();
				let mut chars = text.chars();
				loop {
					match chars.next().ok_or_else(refuse)? {
						'"' if chars.as_str().is_empty() => break,
						'"' => return Err(refuse()),
						'\\' => read.push(chars.next().ok_or_else(refuse)?),
						char => read.push(char),
					}
				}
				cell.as_str().is_some_and(|cell| cell == read)
			}
			None => {
				let number = value.parse::<f64>().map_err(|_| refuse())?;
				cell.as_f64() == Some(number)
			}
		}
		.xok()
	}
}

impl MockBase {
	fn id(&mut self, kind: &str) -> String {
		self.made += 1;
		format!("{kind}Made{:010}", self.made)
	}

	fn table(&mut self, id: &str) -> Answered<&mut MockTable> {
		self.tables
			.iter_mut()
			.find(|table| table.id == id)
			.ok_or_else(AirtableRefusal::model)
	}

	/// Write down what one act did, for each webhook, by
	/// [its payload](https://airtable.com/developers/web/api/model/webhooks-payload).
	fn tell(&mut self, mut payload: Json) {
		self.transactions += 1;
		payload["timestamp"] = json!("2027-03-01T09:30:00.000Z");
		payload["baseTransactionNumber"] = json!(self.transactions);
		payload["payloadFormat"] = json!("v0");
		for webhook in &mut self.webhooks {
			webhook.payloads.push(payload.clone());
			webhook.told["cursorForNextPayload"] =
				json!(webhook.payloads.len() + 1);
		}
	}

	fn tell_row(&mut self, table: &str, row: &str, what: &str) {
		let change = match what {
			"destroyedRecordIds" => json!([row]),
			"createdRecordsById" => json!({ row: {
				"createdTime": "2027-03-01T09:30:00.000Z",
				"cellValuesByFieldId": {},
			} }),
			_ => json!({ row: {
				"current": { "cellValuesByFieldId": {} }
			} }),
		};
		self.tell(json!({
			"changedTablesById": { table: { what: change } }
		}));
	}

	fn create(&mut self, table: &str, fields: &Json) -> Answered {
		let id = self.id("rec");
		let table = self.table(table)?;
		let row = MockRow {
			cells: Self::kept(table.check(fields)?),
			id,
		};
		let record = table.record(&row);
		let (table, row_id) = (table.id, row.id.clone());
		self.table(table)?.rows.push(row);
		self.tell_row(table, &row_id, "createdRecordsById");
		record.xok()
	}

	/// A cell with nothing in it is kept, and told, as none.
	fn kept(mut cells: JsonMap<String, Json>) -> JsonMap<String, Json> {
		cells.retain(|_, value| {
			!(value.is_null() || *value == "" || *value == false)
		});
		cells
	}

	fn write(&mut self, table: &str, row: &str, fields: &Json) -> Answered {
		let table = self.table(table)?;
		let checked = table.check(fields)?;
		let held = table
			.rows
			.iter_mut()
			.find(|held| held.id == row)
			.ok_or_else(AirtableRefusal::model)?;
		for (id, value) in checked {
			held.cells.insert(id, value);
		}
		held.cells = Self::kept(core::mem::take(&mut held.cells));
		let held = held.clone();
		let record = table.record(&held);
		let table = table.id;
		self.tell_row(table, row, "changedRecordsById");
		record.xok()
	}

	/// By [List records](https://airtable.com/developers/web/api/list-records).
	fn list(&mut self, table: &str, asked: &Json) -> Answered {
		let table = self.table(table)?;
		let size = asked["pageSize"].as_u64().unwrap_or(100) as usize;
		if !(1..=100).contains(&size) || asked["returnFieldsByFieldId"] != true
		{
			return Err(AirtableRefusal::invalid(
				"INVALID_REQUEST_UNKNOWN",
				"Invalid request: parameter validation failed.",
			));
		}
		let mut rows = Vec::new();
		for row in &table.rows {
			let is_match = match asked["filterByFormula"].as_str() {
				Some(formula) => table.matches(formula, row)?,
				None => true,
			};
			if is_match {
				rows.push(table.record(row));
			}
		}
		if let Some(only) = asked["fields"].as_array() {
			for row in &mut rows {
				row["fields"]
					.as_object_mut()
					.unwrap()
					.retain(|id, _| only.contains(&json!(id)));
			}
		}
		// `itrsample/rec1`, the row it stopped before
		let start = match asked["offset"].as_str() {
			Some(offset) => offset
				.strip_prefix("itr/")
				.and_then(|id| rows.iter().position(|row| row["id"] == id))
				.ok_or_else(|| {
					AirtableRefusal::invalid(
						"LIST_RECORDS_ITERATOR_NOT_AVAILABLE",
						"The iterator is no longer available",
					)
				})?,
			None => 0,
		};
		let mut answer = json!({});
		if let Some(next) = rows.get(start + size) {
			answer["offset"] =
				json!(format!("itr/{}", next["id"].as_str().unwrap()));
		}
		answer["records"] = rows.into_iter().skip(start).take(size).collect();
		answer.xok()
	}

	/// By `performUpsert` of
	/// [Update multiple records](https://airtable.com/developers/web/api/update-multiple-records).
	fn upsert(&mut self, id: &str, body: &Json) -> Answered {
		let merge = body["performUpsert"]["fieldsToMergeOn"]
			.as_array()
			.filter(|fields| (1..=3).contains(&fields.len()))
			.ok_or_else(|| {
				AirtableRefusal::invalid(
					"INVALID_REQUEST_UNKNOWN",
					"Invalid request: parameter validation failed.",
				)
			})?;
		let (mut records, mut created, mut updated) =
			default::<(Vec<Json>, Vec<Json>, Vec<Json>)>();
		for record in body["records"].as_array().unwrap() {
			let table = self.table(id)?;
			let mut found = table.rows.iter().collect::<Vec<_>>();
			for merge in merge {
				let merge = merge.as_str().unwrap();
				let kind = table
					.field(merge)
					.and_then(|field| field["type"].as_str())
					.unwrap_or_default();
				if !["singleLineText", "number", "singleSelect", "date"]
					.contains(&kind)
				{
					return Err(AirtableRefusal::invalid(
						"INVALID_VALUE_FOR_COLUMN",
						format!("Cannot merge on a field of type {kind}"),
					));
				}
				found.retain(|row| {
					row.cells.get(merge) == Some(&record["fields"][merge])
				});
			}
			let answer = match found.as_slice() {
				[] => {
					let answer = self.create(id, &record["fields"])?;
					created.push(answer["id"].clone());
					answer
				}
				[row] => {
					let row = row.id.clone();
					let answer = self.write(id, &row, &record["fields"])?;
					updated.push(answer["id"].clone());
					answer
				}
				_ => {
					return Err(AirtableRefusal::invalid(
						"INVALID_REQUEST_UNKNOWN",
						"Cannot update more than one record with the same \
						 merge values",
					));
				}
			};
			records.push(answer);
		}
		json!({
			"records": records,
			"createdRecords": created,
			"updatedRecords": updated,
		})
		.xok()
	}

	/// By [webhooks](https://airtable.com/developers/web/api/webhooks-overview).
	fn webhook(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> Answered {
		const LAPSE: &str = "2041-03-08T09:30:00.000Z";
		let index = path
			.first()
			.map(|id| {
				self.webhooks
					.iter()
					.position(|webhook| webhook.told["id"] == *id)
					.ok_or_else(AirtableRefusal::not_found)
			})
			.transpose()?;
		match (method, path, index) {
			(HttpMethod::Get, [], _) => json!({
				"webhooks": self
					.webhooks
					.iter()
					.map(|webhook| webhook.told.clone())
					.collect::<Vec<_>>(),
			})
			.xok(),
			(HttpMethod::Post, [], _) => {
				let kinds =
					&body["specification"]["options"]["filters"]["dataTypes"];
				if !kinds.as_array().is_some_and(|kinds| !kinds.is_empty()) {
					return Err(AirtableRefusal::invalid(
						"INVALID_REQUEST_UNKNOWN",
						"Invalid request: parameter validation failed.",
					));
				}
				let id = self.id("ach");
				let mut told = json!({
					"id": id,
					"areNotificationsEnabled": true,
					"cursorForNextPayload": 1,
					"isHookEnabled": true,
					"lastSuccessfulNotificationTime": null,
					"expirationTime": LAPSE,
					"specification": body["specification"],
				});
				if let Some(url) = body["notificationUrl"].as_str() {
					told["notificationUrl"] = json!(url);
				}
				self.webhooks.push(MockWebhook {
					told,
					payloads: default(),
				});
				json!({
					"id": id,
					"macSecretBase64": Self::key(&id),
					"expirationTime": LAPSE,
				})
				.xok()
			}
			(HttpMethod::Post, [_, "refresh"], _) => {
				json!({ "expirationTime": LAPSE }).xok()
			}
			(HttpMethod::Delete, [_], Some(index)) => {
				self.webhooks.remove(index);
				json!({}).xok()
			}
			(HttpMethod::Get, [_, "payloads"], Some(index)) => {
				let number = |name: &str| {
					params.get(name).and_then(|text| text.parse::<usize>().ok())
				};
				let payloads = &self.webhooks[index].payloads;
				let start = number("cursor").unwrap_or(1).max(1) - 1;
				let page = payloads
					.iter()
					.skip(start)
					.take(number("limit").unwrap_or(50).min(50))
					.cloned()
					.collect::<Vec<_>>();
				let next = start + page.len();
				json!({
					"cursor": next + 1,
					"mightHaveMore": next < payloads.len(),
					"payloads": page,
				})
				.xok()
			}
			_ => Err(AirtableRefusal::not_found()),
		}
	}

	/// The key of a webhook, whose bytes are no text.
	fn key(webhook: &str) -> String {
		STANDARD.encode([&[0xff, 0x00], webhook.as_bytes()].concat())
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> Answered {
		match (method, path) {
			(HttpMethod::Get, ["meta", "whoami"]) => {
				json!({ "id": "usrMock0000000001" }).xok()
			}
			(HttpMethod::Get, ["meta", "bases"]) => {
				match params.get("offset") {
					None => json!({
						"bases": [{
							"id": "appSpare000000001", "name": "Spare",
							"permissionLevel": "read",
						}],
						"offset": "itrBases",
					}),
					Some(_) => json!({
						"bases": [{
							"id": BASE, "name": "Pottery",
							"permissionLevel": "create",
						}],
					}),
				}
				.xok()
			}
			(HttpMethod::Get, ["meta", "bases", BASE, "tables"]) => json!({
				"tables": self
					.tables
					.iter()
					.map(|table| json!({
						"id": table.id,
						"name": table.name,
						"primaryFieldId": table.fields[0]["id"],
						"fields": table.fields,
						"views": [],
					}))
					.collect::<Vec<_>>(),
			})
			.xok(),
			(method, ["bases", BASE, "webhooks", rest @ ..]) => {
				self.webhook(method, rest, params, body)
			}
			(HttpMethod::Post, [BASE, table, "listRecords"]) => {
				self.list(table, body)
			}
			(HttpMethod::Post, [BASE, table]) => {
				let records = body["records"].as_array().unwrap();
				if !(1..=10).contains(&records.len()) {
					return Err(AirtableRefusal::invalid(
						"INVALID_REQUEST_UNKNOWN",
						"Invalid request: you can only create 10 records at \
						 a time.",
					));
				}
				if let Some(room) = &mut self.room {
					*room =
						room.checked_sub(records.len()).ok_or_else(|| {
							AirtableRefusal::invalid(
								"LIMIT_CHECK",
								"This base has reached its limit of records",
							)
						})?;
				}
				// all or none
				let held = self.table(table)?;
				for record in records {
					held.check(&record["fields"])?;
				}
				let mut made = Vec::new();
				for record in records {
					made.push(self.create(table, &record["fields"])?);
				}
				json!({ "records": made }).xok()
			}
			(HttpMethod::Patch, [BASE, table]) => self.upsert(table, body),
			(HttpMethod::Patch, [BASE, table, row]) => {
				self.write(table, row, &body["fields"])
			}
			(HttpMethod::Get, [BASE, table, row]) => {
				// one the table lacks is looked for over the whole base:
				// https://airtable.com/developers/web/api/get-record
				let named = self.table(table)?.id;
				let mut tables = self.tables.iter().collect::<Vec<_>>();
				tables.sort_by_key(|table| table.id != named);
				tables
					.into_iter()
					.find_map(|table| {
						table
							.rows
							.iter()
							.find(|held| held.id == *row)
							.map(|held| table.record(held))
					})
					.ok_or_else(AirtableRefusal::model)
			}
			(HttpMethod::Delete, [BASE, table, row]) => {
				let table = self.table(table)?;
				let index = table
					.rows
					.iter()
					.position(|held| held.id == *row)
					.ok_or_else(AirtableRefusal::model)?;
				table.rows.remove(index);
				let table = table.id;
				self.tell_row(table, row, "destroyedRecordIds");
				json!({ "id": row, "deleted": true }).xok()
			}
			_ => Err(AirtableRefusal::not_found()),
		}
	}
}

impl MockAirtable {
	/// How many orders, one of them blank.
	const ORDERS: usize = 230;

	fn new() -> Self {
		let field = |table: &str, name: &str, kind: &str, options: Json| {
			let mut field = json!({
				"id": format!("fld{table}{name}"), "name": name, "type": kind,
			});
			if !options.is_null() {
				field["options"] = options;
			}
			field
		};
		let order = |name, kind, options| field("Orders", name, kind, options);
		let rows = (0..Self::ORDERS)
			.map(|index| MockRow {
				id: format!("recOrder{index:09}"),
				cells: match index {
					57 => default(),
					_ => json!({
						"fldOrdersName": format!("Order {index}"),
						"fldOrdersCups": index % 7 + 1,
						"fldOrdersState": STATES[index % 3],
						"fldOrdersDay": format!("2027-03-{:02}", index % 28 + 1),
						"fldOrdersEmail": format!("guest{index}@example.com"),
					})
					.as_object()
					.unwrap()
					.clone(),
				},
			})
			.collect();
		let choices = STATES
			.map(|name| json!({ "id": format!("sel{name}"), "name": name }));
		let orders = MockTable {
			id: ORDERS,
			name: "Orders, Ann's",
			fields: vec![
				order("Name", "singleLineText", Json::Null),
				order("Cups", "number", json!({ "precision": 0 })),
				order("State", "singleSelect", json!({ "choices": choices })),
				order(
					"Day",
					"date",
					json!({ "dateFormat": {
						"name": "european", "format": "D/M/YYYY"
					} }),
				),
				order(
					"Paid",
					"checkbox",
					json!({ "icon": "check", "color": "greenBright" }),
				),
				order("Email", "email", Json::Null),
				order(
					"Double",
					"formula",
					json!({
						"isValid": true,
						"formula": "{fldOrdersCups}*2",
						"referencedFieldIds": ["fldOrdersCups"],
						"result": {
							"type": "number", "options": { "precision": 0 }
						},
					}),
				),
			],
			rows,
		};
		// two columns are never of one name, two rows may be
		let twins = MockTable {
			id: TWINS,
			name: "Twins",
			fields: vec![field("Twins", "Name", "singleLineText", Json::Null)],
			rows: (1..=2)
				.map(|index| MockRow {
					id: format!("recTwin{index:010}"),
					cells: json!({ "fldTwinsName": "Twin" })
						.as_object()
						.unwrap()
						.clone(),
				})
				.collect(),
		};
		Self(Arc::new(Mutex::new(MockBase {
			tables: vec![orders, twins],
			..default()
		})))
	}

	fn base(&self) -> std::sync::MutexGuard<'_, MockBase> {
		self.0.lock().unwrap()
	}

	fn ids(&self) -> SharedTableMockIds {
		let mock = self.clone();
		SharedTableMockIds {
			table: table(ORDERS),
			name: "Orders, Ann's".into(),
			rows: Self::ORDERS - 1,
			label: "Name".into(),
			number: "Cups".into(),
			computed: Some("Double".into()),
			choice: Some(("State".into(), STATES.map(SmolStr::new).to_vec())),
			day: Some("Day".into()),
			// Airtable keeps two columns from one name
			twins: None,
			insert_first: Arc::new(move |label| {
				let mut base = mock.base();
				let id = base.id("rec");
				base.table(ORDERS).ok().unwrap().rows.insert(0, MockRow {
					id,
					cells: json!({ "fldOrdersName": label })
						.as_object()
						.unwrap()
						.clone(),
				});
			}),
		}
	}
}

impl VendorMock for MockAirtable {
	fn install(&self, app: &mut App) { app.add_plugins(AirtablePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			if parts.headers.first_raw("authorization")
				!= Some(format!("Bearer {TOKEN}")).as_deref()
			{
				let request = Request::from_parts(parts, body);
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			// after `v0`
			let path = parts
				.path()
				.iter()
				.skip(1)
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			let answer = this.base().answer(
				*parts.method(),
				&path,
				parts.url().params(),
				&body,
			);
			match answer {
				Ok(answer) => Response::with_json(&answer),
				Err(refusal) => refusal.respond().xok(),
			}
		})
	}

	/// By [errors](https://airtable.com/developers/web/api/errors) and
	/// [rate limits](https://airtable.com/developers/web/api/rate-limits),
	/// which name no time to wait but the half minute they say.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = match refusal {
			MockRefusal::LapsedToken => AirtableRefusal::new(
				401,
				"AUTHENTICATION_REQUIRED",
				"Authentication required",
			),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				AirtableRefusal::new(
					403,
					"INVALID_PERMISSIONS",
					"You are not permitted to perform this operation",
				)
			}
			MockRefusal::NotFound => AirtableRefusal::model(),
			MockRefusal::Unavailable => {
				AirtableRefusal(503, json!({ "error": "RETRIABLE_ERROR" }))
			}
			MockRefusal::CursorExpired => {
				match request.path().last().map(SmolStr::as_str) {
					// one long lapsed is gone
					Some("payloads") => AirtableRefusal::not_found(),
					_ => AirtableRefusal::invalid(
						"LIST_RECORDS_ITERATOR_NOT_AVAILABLE",
						"The iterator is no longer available",
					),
				}
			}
			// a month's calls spent, its code by
			// https://support.airtable.com/docs/airtable-api-common-troubleshooting
			// and its body shaped as the other 429
			MockRefusal::QuotaSpent => AirtableRefusal::new(
				429,
				"PUBLIC_API_BILLING_LIMIT_EXCEEDED",
				"The monthly API call limit is exceeded",
			),
			// it says no time, and waiting its half minute is the reader's
			MockRefusal::Throttled { .. } => return None,
		};
		refused.respond().xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut base = self.base();
		match event {
			MockEvent::Arrives { .. } => {
				base.create(ORDERS, &json!({ "fldOrdersName": "Newcomer" }))
					.ok()
					.unwrap();
			}
			MockEvent::Changes { .. } => {
				base.write(
					ORDERS,
					"recOrder000000001",
					&json!({ "fldOrdersName": "Changed" }),
				)
				.ok()
				.unwrap();
			}
			MockEvent::Vanishes { .. } => {
				base.answer(
					HttpMethod::Delete,
					&[BASE, ORDERS, "recOrder000000002"],
					&default(),
					&Json::Null,
				)
				.ok()
				.unwrap();
			}
		}
	}
}

fn table(id: &str) -> SharedTableId { SharedTableId::parse(id).unwrap() }

fn transport(mock: &MockAirtable) -> MockTransport {
	MockTransport::new(mock.clone()).with_secret("STUDIO_AIRTABLE", TOKEN)
}

fn scene(product: &str) -> String {
	format!(
		r#"<AirtableAccount bx:ref="studio" name="studio" secret="STUDIO_AIRTABLE"/>
		<Airtable account=$entity:studio tenant="Pottery" {product}/>"#
	)
}

async fn with_tables<Fut>(
	mock: &MockAirtable,
	test: impl 'static + FnOnce(MockScene, SharedTables) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	transport(mock)
		.run(&scene(""), async move |scene| {
			let tables = scene.handle::<SharedTables>().await?;
			test(scene, tables).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_tables() {
	let mock = MockAirtable::new();
	let ids = mock.ids();
	with_tables(&mock, |scene, tables| {
		SharedTables::run(tables, scene.mock, ids)
	})
	.await;
}

/// By a formula, or by every row where there is none for the column.
#[beet::test(timeout_ms = 60_000)]
async fn finds_by_any_column() {
	let mock = MockAirtable::new();
	with_tables(&mock, async |scene, tables| {
		let update = Map::new([
			("Paid", Value::Bool(true)),
			("Name", "two\nlines \"said\" \\".into()),
		]);
		let row = RowRef::parse("recOrder000000200")?;
		tables.update(table(ORDERS), row, update).await?;
		for (column, value, count, pages) in [
			("Name", Value::from("Order 7"), 1, 1),
			// what is not quite it is not it
			("Name", "order 7".into(), 0, 1),
			("Name", "two\nlines \"said\" \\".into(), 1, 3),
			("Email", "guest9@example.com".into(), 1, 1),
			("Cups", Value::Int(7), 32, 1),
			("Double", Value::Float(14.), 32, 1),
			("Day", "2027-03-28".into(), 8, 3),
			("Paid", Value::Bool(true), 1, 3),
			("Paid", Value::Bool(false), 228, 3),
		] {
			let pages_read = || {
				scene
					.mock
					.calls()
					.iter()
					.filter(|call| call.path.ends_with("listRecords"))
					.count()
			};
			let before = pages_read();
			let found =
				tables.find(table(ORDERS), column.into(), value).await?;
			(column, found.len(), pages_read() - before)
				.xpect_eq((column, count, pages));
		}
		tables
			.find(table(ORDERS), "Nmae".into(), "Order 7".into())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`Name`, `Cups`");
		OK
	})
	.await;
}

/// By an email too, which Airtable's own upsert finds no row by.
#[beet::test(timeout_ms = 60_000)]
async fn upserts_by_an_email() {
	let mock = MockAirtable::new();
	with_tables(&mock, async |_, tables| {
		let upsert = |email: &str, cups: i64| {
			tables.upsert(
				table(ORDERS),
				"Email".into(),
				Map::new([
					("Email", Value::from(email)),
					("Cups", Value::Int(cups)),
				]),
			)
		};
		let row = upsert("guest3@example.com", 9).await?;
		row.reference.as_str().xpect_eq("recOrder000000003");
		row.cells.get("Double")?.as_f64()?.xpect_eq(18.);
		let made = upsert("new@example.com", 2).await?;
		upsert("new@example.com", 3)
			.await?
			.reference
			.xpect_eq(made.reference);
		// a key two rows hold, which Airtable refuses in words alone
		let err = tables
			.upsert(
				table(TWINS),
				"Name".into(),
				Map::new([("Name", Value::from("Twin"))]),
			)
			.await
			.unwrap_err();
		matches!(
			err.downcast_ref::<SharedTablesError>(),
			Some(SharedTablesError::Ambiguous { count: 2, .. })
		)
		.xpect_true();
		OK
	})
	.await;
}

/// A column of numbers holds none where Airtable could not work one out.
#[beet::test(timeout_ms = 60_000)]
async fn reads_an_error_as_nothing() {
	with_tables(&MockAirtable::new(), async |_, tables| {
		let row = RowRef::parse("recOrder000000003")?;
		let cells = Map::new([("Cups", Value::Float(1e308))]);
		let row = tables.update(table(ORDERS), row, cells).await?;
		row.cells.get("Double")?.clone().xpect_eq(Value::Null);
		OK
	})
	.await;
}

/// An update of nothing reads the row, one of another table being no row here.
#[beet::test(timeout_ms = 60_000)]
async fn reads_a_row_of_its_own_table() {
	with_tables(&MockAirtable::new(), async |_, tables| {
		let row = RowRef::parse("recOrder000000003")?;
		let read = tables
			.update(table(ORDERS), row.clone(), Map::default())
			.await?;
		read.cells.get("Name")?.as_str()?.xpect_eq("Order 3");
		let err = tables
			.update(table(TWINS), row, Map::default())
			.await
			.unwrap_err();
		err.downcast_ref::<ApiError>()
			.map(|err| err.failure.kind)
			.xpect_eq(Some(ApiFailureKind::NotFound));
		OK
	})
	.await;
}

/// A month's calls spent are no throttle to wait out.
#[beet::test(timeout_ms = 60_000)]
async fn tells_of_a_spent_month() {
	with_tables(&MockAirtable::new(), async |scene, tables| {
		tables.tables().await?;
		scene
			.mock
			.fail_next(MockFault::Refuse(MockRefusal::QuotaSpent));
		let err = tables.tables().await.unwrap_err();
		err.downcast_ref::<ApiError>()
			.map(|err| err.failure.kind)
			.xpect_eq(Some(ApiFailureKind::QuotaSpent));
		OK
	})
	.await;
}

/// Ten at a time, those written before one failed being named, and none where
/// any could not be.
#[beet::test(timeout_ms = 60_000)]
async fn appends_in_tens() {
	let mock = MockAirtable::new();
	let account = mock.clone();
	with_tables(&mock, async move |_, tables| {
		let rows = (0..23)
			.map(|index| Map::new([("Name", format!("Late {index}"))]))
			.collect::<Vec<_>>();
		let count = || account.base().tables[0].rows.len();
		// 1. one that cannot be written
		let mut bad = rows.clone();
		bad[22] = Map::new([("Cups", "many")]);
		tables
			.append(table(ORDERS), bad, CallToken::new("bad"))
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("holds numbers");
		count().xpect_eq(MockAirtable::ORDERS);
		// 2. all of them, in order
		let added = tables
			.append(table(ORDERS), rows.clone(), CallToken::new("all"))
			.await?;
		added.len().xpect_eq(23);
		added[22].cells.get("Name")?.as_str()?.xpect_eq("Late 22");
		// 3. room for some
		account.base().room = Some(15);
		let err = tables
			.append(table(ORDERS), rows, CallToken::new("some"))
			.await
			.unwrap_err();
		match err.downcast_ref::<SharedTablesError>() {
			Some(SharedTablesError::PartlyWritten { confirmed }) => {
				confirmed.len().xpect_eq(10);
			}
			_ => bevybail!("answered {err}"),
		}
		count().xpect_eq(MockAirtable::ORDERS + 33);
		OK
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	transport(&MockAirtable::new())
		.run(&scene(r#"watch=["table-rows"]"#), async |scene| {
			let feed = scene.feed(AirtableChanges::RESOURCE).await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
		.unwrap();
}

/// One webhook however often it begins, and another where that is broken.
#[beet::test(timeout_ms = 60_000)]
async fn keeps_one_log() {
	let mock = MockAirtable::new();
	let account = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["table-rows"]"#), async move |scene| {
			let feed = scene.feed(AirtableChanges::RESOURCE).await?;
			let webhooks = || {
				account
					.base()
					.webhooks
					.iter()
					.map(|webhook| webhook.told["id"].to_string())
					.collect::<Vec<_>>()
			};
			feed.pass().await?;
			let first = webhooks();
			first.len().xpect_eq(1);
			// 1. a table gone names no row, and all are listed
			account
				.base()
				.tell(json!({ "destroyedTableIds": ["tblGone1"] }));
			feed.pass().await?;
			webhooks().xpect_eq(first.clone());
			// 2. one that broke
			account
				.base()
				.tell(json!({ "error": true, "code": "INVALID_HOOK" }));
			feed.pass().await?;
			feed.pass().await?;
			let second = webhooks();
			second.len().xpect_eq(1);
			(second != first).xpect_true();
			// 3. and what comes after it is told
			let landed = feed.pass().await?.landed;
			account.happen(MockEvent::Vanishes {
				resource: AirtableChanges::RESOURCE.into(),
			});
			feed.pass().await?.landed.xpect_eq(landed + 1);
			OK
		})
		.await
		.unwrap();
}

/// A [notification](https://airtable.com/developers/web/api/webhooks-overview#webhook-notification-delivery)
/// of the webhook `id`, signed by the key of `signer`.
fn delivery(id: &str, signer: &str) -> Request {
	let body = json!({
		"base": { "id": BASE },
		"webhook": { "id": id },
		"timestamp": "2027-03-01T09:30:00.000Z",
	})
	.to_string();
	let key = STANDARD.decode(MockBase::key(signer)).unwrap();
	let mac = HmacSha256::sign(&key, body.as_bytes());
	Request::post(HOOK_URL)
		.with_header_raw(
			"X-Airtable-Content-MAC",
			&format!("hmac-sha256={}", digest_ext::to_hex(&mac)),
		)
		.with_body(body)
}

#[beet::test(timeout_ms = 60_000)]
async fn hears_of_changes() {
	let mock = MockAirtable::new();
	// another's, which is let be
	mock.base()
		.webhook(
			HttpMethod::Post,
			&[],
			&default(),
			&json!({
				"notificationUrl": "https://another.example.com/changes/hook/airtable",
				"specification": AirtableChanges::specification(),
			}),
		)
		.ok()
		.unwrap();
	let account = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["table-rows"]"#), async move |scene| {
			let hook = scene.hook().await?;
			let ids = || {
				account
					.base()
					.webhooks
					.iter()
					.map(|webhook| {
						webhook.told["id"].as_str().unwrap().to_string()
					})
					.collect::<Vec<_>>()
			};
			let register =
				|| hook.register(Url::parse("https://example.com").unwrap());
			// 1. one however often it is asked for
			register().await?;
			let made = ids();
			made.len().xpect_eq(2);
			register().await?;
			ids().xpect_eq(made.clone());
			let [another, held] = made.as_slice() else {
				unreachable!()
			};
			// 2. believed by its own key alone
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: delivery(held, held),
					old: None,
				})
				.await?;
			for (id, signer) in [(held, another), (another, another)] {
				let (parts, body) = delivery(id, signer).into_parts();
				let body = body.into_bytes().await?;
				hook.deliver(&parts, &body, Timestamp::now())
					.await?
					.xpect_none();
			}
			// 3. one Airtable stopped posting to is replaced
			account.base().webhooks[1].told["areNotificationsEnabled"] =
				json!(false);
			register().await?;
			let now = ids();
			now.len().xpect_eq(2);
			(now[1] != made[1]).xpect_true();
			hook.unregister().await?;
			ids().xpect_eq(vec![another.clone()]);
			OK
		})
		.await
		.unwrap();
}
