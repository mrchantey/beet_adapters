//! [`MockTicketTailor`], one box office on Ticket Tailor, and the suites run
//! over it.
//!
//! Written from Ticket Tailor's own
//! [reference](https://developers.tickettailor.com/docs/intro). Where that does
//! not settle a thing the mock does the worst it leaves open, ie a flag left
//! out writes to people.
use crate::feed::*;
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

const KEY: &str = "sk_mock_1_key";
const HOOK_SECRET: &str = "ABCD123";

/// Fewer than the hundred a page may hold, so three pages take few records.
const A_PAGE: usize = 3;

/// The event tickets are sold to, and one in each state the API tells apart.
const FAIR: u64 = 1;
const DRAFT: u64 = 2;
const CLOSED: u64 = 3;
const UNPLACED: u64 = 4;
/// Every field that may be left out is.
const BARE: u64 = 5;
const EVENTS: u64 = 8;
/// A ticket type of the closed event, whose places are on a seating chart.
const SEATED: u64 = 4;

/// How many orders the fair has, each of one ticket of the same number.
const MANY: u64 = 8;
const CANCELED: u64 = 2;
const ARRIVED: u64 = 3;
const NAMELESS: u64 = 5;
/// Given by the API, so of no order.
const GIVEN: u64 = 9;
/// What a buyer shows for a product.
const VOUCHER: u64 = 10;
/// Of neither an order, a type nor a product.
const UNTYPED: u64 = 11;

/// Bought to be paid for offline, so issued its ticket while its order
/// [waits as pending](https://help.tickettailor.com/en/articles/3011516-how-to-set-up-offline-payments).
const OFFLINE: u64 = 12;

/// Orders of no completed purchase of tickets.
const UNPAID: u64 = 20;
const BASKET: u64 = 21;
const NEVER_PAID: u64 = 22;
const STORE: u64 = 23;

/// A clone is the same box office.
#[derive(Clone)]
struct MockTicketTailor(Arc<Mutex<MockBoxOffice>>);

/// Each record as Ticket Tailor answers it, the oldest first.
struct MockBoxOffice {
	events: Vec<Json>,
	orders: Vec<Json>,
	tickets: Vec<Json>,
	check_ins: Vec<Json>,
	/// Who was written to.
	mailed: Vec<SmolStr>,
	/// Tickets kept back from sale as they were voided.
	holds: Vec<Json>,
	/// What issuing a ticket is charged in.
	credits: u32,
	made: u64,
}

/// A refusal, by
/// [its table](https://developers.tickettailor.com/docs/intro#errors).
struct Refused {
	status: u16,
	code: &'static str,
	message: String,
	field: Option<&'static str>,
}

type Answer = std::result::Result<(u16, Json), Refused>;

/// The parameters of a request, or the fields of its form.
type Fields = BTreeMap<String, String>;

impl Refused {
	/// Only `VALIDATION_ERROR` is ever shown, the rest being spelled as the
	/// table names them.
	fn new(status: u16, code: &'static str, message: &str) -> Self {
		Self {
			status,
			code,
			message: message.into(),
			field: None,
		}
	}

	fn invalid(message: &str) -> Self { Self::new(400, "BAD_REQUEST", message) }

	fn missing() -> Self {
		Self::new(404, "NOT_FOUND", "The requested resource does not exist.")
	}

	fn field(field: &'static str, message: &str) -> Self {
		Self {
			field: Some(field),
			..Self::new(422, "VALIDATION_ERROR", message)
		}
	}

	fn respond(&self) -> Response {
		let mut body = json!({
			"status": self.status,
			"error_code": self.code,
			"message": self.message,
		});
		if let Some(field) = self.field {
			body["errors"] = json!([{
				"field": field,
				"value": null,
				"messages": [format!("{field} is refused")],
				"expected": [],
			}]);
		}
		Response::from_status_body(
			StatusCode::new(self.status),
			body.to_string(),
			MediaType::Json,
		)
	}
}

impl MockBoxOffice {
	const DAY: i64 = 24 * 60 * 60;
	/// Every list filters by these of the times it has.
	const BY_TIME: [&'static str; 5] = ["", ".gt", ".gte", ".lt", ".lte"];

	fn now() -> i64 { Timestamp::now().secs() }
	fn ago(days: u64) -> i64 { Self::now() - Self::DAY * days as i64 }

	fn moment(unix: i64) -> Json {
		let iso = Timestamp::from_secs(unix).format_iso8601_secs();
		json!({
			"date": iso[..10],
			"formatted": iso,
			"iso": iso,
			"time": iso[11..16],
			"timezone": "+00:00",
			"unix": unix,
		})
	}

	/// By [the reference's example](https://developers.tickettailor.com/docs/api/get-all-events),
	/// a day apart, the last two over long ago.
	fn event(index: u64) -> Json {
		let first = match index {
			7.. => "2020-05-01T17:00:00Z",
			_ => "2040-05-01T17:00:00Z",
		};
		let start = Timestamp::parse_rfc3339(first).unwrap().secs()
			+ Self::DAY * index as i64;
		let mut event = json!({
			"object": "event",
			"id": format!("ev_{index}"),
			"access_code": null,
			"call_to_action": "Buy tickets",
			"created_at": Self::ago(500),
			"currency": "gbp",
			"description": null,
			"end": Self::moment(start + 4 * 60 * 60),
			"event_series_id": "es_1",
			"hidden": "false",
			"max_tickets_sold_per_occurrence": null,
			"name": format!("Tulip festival {index}"),
			"online_event": "false",
			"online_link": null,
			"private": "false",
			"revenue": 0,
			"start": Self::moment(start),
			"status": "published",
			"ticket_groups": [],
			"ticket_types": [],
			"timezone": "Europe/London",
			"url": format!("https://www.tickettailor.com/events/tulips/{index}"),
			"venue": {
				"country": "GB",
				"name": "Flower festival gardens",
				"postal_code": "SW1 3BR",
			},
		});
		match index {
			FAIR => {
				event["ticket_types"] = json!([
					Self::ticket_type(1, "Adult", json!(800), "paid"),
					Self::ticket_type(2, "Child", json!(0), "free"),
					Self::ticket_type(3, "Presale", json!(600.0), "paid"),
				]);
				event["ticket_types"][2]["status"] = json!("hidden");
			}
			DRAFT => {
				event["status"] = json!("draft");
				event["online_event"] = json!(true);
				event["online_link"] = json!("https://example.com/tulips");
			}
			CLOSED => {
				event["status"] = json!("sales_closed");
				event["hidden"] = json!("true");
				event["venue"]["name"] = json!(null);
				event["ticket_types"] = json!([Self::ticket_type(
					SEATED,
					"Stalls",
					json!(1200),
					"paid"
				)]);
			}
			UNPLACED => {
				event["venue"] = json!({
					"country": "GB", "name": null, "postal_code": null,
				});
			}
			BARE => {
				let event = event.as_object_mut().unwrap();
				for name in ["end", "url", "venue", "ticket_types"] {
					event[name] = json!(null);
				}
				event.remove("online_event");
			}
			_ => {}
		}
		event
	}

	/// Its `quantity` is what is left.
	fn ticket_type(index: u64, name: &str, price: Json, kind: &str) -> Json {
		json!({
			"object": "ticket_type",
			"id": format!("tt_{index}"),
			"access_code": null,
			"booking_fee": 50,
			"description": null,
			"group_id": null,
			"max_per_order": 100,
			"min_per_order": 1,
			"name": name,
			"price": price,
			"status": "on_sale",
			"sort_order": index,
			"type": kind,
			"quantity": 40,
			"quantity_held": 0,
			"quantity_issued": 20,
			"quantity_total": 60,
		})
	}

	/// By [the reference's example](https://developers.tickettailor.com/docs/api/get-all-issued-tickets).
	fn ticket(index: u64, event: u64, created: i64) -> Json {
		json!({
			"object": "issued_ticket",
			"id": format!("it_{index}"),
			"add_on_id": null,
			"barcode": format!("al4R{index}"),
			"barcode_url": "",
			"checked_in": "false",
			"created_at": created,
			"custom_questions": [],
			"description": "Presale",
			"email": "ada@example.com",
			"event_id": format!("ev_{event}"),
			"event_series_id": "es_1",
			"group_ticket_barcode": null,
			"reference": null,
			"full_name": "Bo Sample",
			"first_name": "Bo",
			"last_name": "Sample",
			"reservation": null,
			"status": "valid",
			"source": null,
			"ticket_type_id": "tt_3",
			"updated_at": created,
			"voided_at": null,
			"order_id": format!("or_{index}"),
			"qr_code_url": "",
		})
	}

	/// By [the reference's example](https://developers.tickettailor.com/docs/api/get-all-orders-v-2).
	fn order(index: u64, event: u64, created: i64) -> Json {
		let created = Timestamp::from_secs(created)
			.format_iso8601_secs()
			.replace('Z', "+00:00");
		json!({
			"object": "order",
			"id": format!("or_{index}"),
			"buyer_details": {
				"custom_questions": [],
				"email": "ada@example.com",
				"first_name": "Ada",
				"last_name": "Sample",
				"name": "Ada Sample",
				"phone": null,
			},
			"created_at": created,
			"currency": { "base_multiplier": 100, "code": "GBP", "symbol": "£" },
			"line_items": [{
				"object": "line_item",
				"id": format!("li_{index}"),
				"booking_fee": 50,
				"description": "Presale",
				"event_summary": {
					"event_id": format!("ev_{event}"),
					"event_series_id": "es_1",
					"name": format!("Tulip festival {event}"),
				},
				"fulfilment": "issued_ticket",
				"fulfilments": [{
					"reference_id": format!("it_{index}"),
					"reference_name": format!("al4R{index}"),
				}],
				"item_id": "tt_3",
				"quantity": 1,
				"store_summary": null,
				"total": 650,
				"type": "ticket",
				"value": 600,
			}],
			"notes": null,
			"status": "completed",
			"status_message": null,
			"total": 650,
			"transactions": [{
				"transaction_id": format!("pi_{index}"),
				"type": "payment",
				"amount": 650,
				"currency": "GBP",
				"payment_method": "STRIPE",
				"pending": false,
				"created_at": created,
			}],
			"payment_plan": null,
		})
	}

	/// Sell a ticket to `event`, answering its number.
	fn sell(&mut self, event: u64) -> u64 {
		self.made += 1;
		let made = self.made;
		self.orders.push(Self::order(made, event, Self::now()));
		self.tickets.push(Self::ticket(made, event, Self::now()));
		made
	}

	/// Scan a ticket, which is not said to move its `updated_at`.
	fn scan(&mut self, ticket: &str, quantity: i64, unique: &str) -> Json {
		let same = |held: &&Json| held["local_unique_id"] == unique;
		if let Some(held) = self.check_ins.iter().find(same) {
			return held.clone();
		}
		self.made += 1;
		let made = self.made;
		let held = self
			.tickets
			.iter_mut()
			.find(|held| held["id"] == ticket)
			.unwrap();
		held["checked_in"] = json!((quantity == 1).to_string());
		let check_in = json!({
			"object": "check_in",
			"id": format!("ci_{made}"),
			"check_in_at": Self::now(),
			"created_at": Self::now(),
			"event_id": held["event_id"],
			"issued_ticket_id": ticket,
			"local_unique_id": unique,
			"quantity": quantity,
		});
		self.check_ins.push(check_in.clone());
		check_in
	}

	fn find<'a>(records: &'a [Json], id: &str) -> Option<&'a Json> {
		records.iter().find(|held| held["id"] == id)
	}

	/// Refuse any of `fields` but `known`.
	fn expect(
		fields: &Fields,
		known: &[&str],
		times: &[&str],
	) -> std::result::Result<(), Refused> {
		let is_known = |name: &str| {
			known.contains(&name)
				|| times.iter().any(|time| {
					name.strip_prefix(time)
						.is_some_and(|rest| Self::BY_TIME.contains(&rest))
				})
		};
		match fields.keys().find(|name| !is_known(name)) {
			Some(name) => {
				Err(Refused::invalid(&format!("`{name}` is no parameter")))
			}
			None => Ok(()),
		}
	}

	/// Whether `unix` is within what `fields` say of `time`.
	fn is_within(fields: &Fields, time: &str, unix: i64) -> bool {
		Self::BY_TIME.iter().all(|by| {
			let Some(limit) = fields.get(&format!("{time}{by}")) else {
				return true;
			};
			let limit = limit.parse::<i64>().expect("a time is in seconds");
			match *by {
				".gt" => unix > limit,
				".gte" => unix >= limit,
				".lt" => unix < limit,
				".lte" => unix <= limit,
				_ => unix == limit,
			}
		})
	}

	/// A page of `records`, the newest first, by
	/// [the guide](https://developers.tickettailor.com/docs/intro#pagination).
	/// Its `next` says nothing of the filters asked by.
	fn page(path: &str, records: Vec<&Json>, fields: &Fields) -> Answer {
		// how many are answered where nobody says is not told, so the fewest
		let limit = match fields.get("limit").map(|limit| limit.parse()) {
			None => 1,
			Some(Ok(limit @ 1..=100)) => A_PAGE.min(limit),
			Some(_) => return Err(Refused::invalid("limit is at most 100")),
		};
		let records = records.into_iter().rev().collect::<Vec<_>>();
		let first = match fields.get("starting_after") {
			None => 0,
			Some(after) => records
				.iter()
				.position(|held| held["id"] == after.as_str())
				.map(|index| index + 1)
				.ok_or_else(|| Refused::invalid("no such starting_after"))?,
		};
		let data = records
			.iter()
			.skip(first)
			.take(limit)
			.copied()
			.collect::<Vec<_>>();
		let next = data
			.last()
			.filter(|_| first + data.len() < records.len())
			.map(|last| {
				format!(
					"{path}?starting_after={}",
					last["id"].as_str().unwrap()
				)
			});
		Ok((
			200,
			json!({ "data": data, "links": { "next": next, "previous": null } }),
		))
	}

	/// The one status `fields` ask for, no list of them being taken, and the
	/// first of `known` where they ask for none.
	fn status<'a>(
		fields: &'a Fields,
		known: &[&'static str],
	) -> std::result::Result<&'a str, Refused> {
		let status = fields.get("status").map_or(known[0], String::as_str);
		match known.contains(&status) {
			true => Ok(status),
			false => Err(Refused::field("status", "no such status")),
		}
	}

	fn read(&self, path: &[&str], fields: &Fields) -> Answer {
		const PAGING: [&str; 3] = ["starting_after", "ending_before", "limit"];
		let find = |records: &[Json], id: &str| {
			Self::expect(fields, &[], &[])?;
			Self::find(records, id)
				.map(|held| (200, held.clone()))
				.ok_or_else(Refused::missing)
		};
		let is = |name: &str, held: &Json| {
			fields.get(name).is_none_or(|value| held == value.as_str())
		};
		match path {
			["v1", "api_key"] => Ok((
				200,
				json!({ "name": "My integration", "roles": ["admin"] }),
			)),
			["v1", "overview"] => Ok((
				200,
				json!({
					"box_office_name": "Example Gardens",
					"credits": self.credits,
					"currency": {
						"base_multiplier": 100, "code": "gbp", "symbol": "£",
					},
				}),
			)),
			["v1", "events"] => {
				let known = [&PAGING[..], &["status", "name", "venue"]];
				Self::expect(fields, &known.concat(), &["start_at", "end_at"])?;
				// which are answered where nobody says is not told
				let status = fields
					.get("status")
					.map_or("published", |status| status.as_str());
				let status = status.split(',').collect::<Vec<_>>();
				let records = self.events.iter().filter(|event| {
					let start = event["start"]["unix"].as_i64().unwrap();
					let end = event["end"]["unix"].as_i64().unwrap_or(start);
					status.contains(&event["status"].as_str().unwrap())
						&& Self::is_within(fields, "start_at", start)
						&& Self::is_within(fields, "end_at", end)
				});
				Self::page("/v1/events", records.collect(), fields)
			}
			["v1", "events", event] => find(&self.events, event),
			["v1", "issued_tickets"] => {
				let known = [&PAGING[..], &[
					"event_id",
					"event_series_id",
					"order_id",
					"barcode",
					"reference",
					"status",
				]];
				Self::expect(fields, &known.concat(), &["created_at"])?;
				// which are answered where nobody says is not told, so the
				// voided are left out
				let status = Self::status(fields, &["valid", "voided"])?;
				let records = self.tickets.iter().filter(|held| {
					is("event_id", &held["event_id"])
						&& is("order_id", &held["order_id"])
						&& is("reference", &held["reference"])
						&& held["status"] == status
						&& Self::is_within(
							fields,
							"created_at",
							held["created_at"].as_i64().unwrap(),
						)
				});
				Self::page("/v1/issued_tickets", records.collect(), fields)
			}
			["v1", "issued_tickets", ticket] => find(&self.tickets, ticket),
			["v1", "check_ins"] => {
				let known = [
					"starting_after",
					"limit",
					"event_id",
					"event_series_id",
					"issued_ticket_id",
				];
				Self::expect(fields, &known, &["created_at", "check_in_at"])?;
				let records = self.check_ins.iter().filter(|held| {
					is("event_id", &held["event_id"])
						&& is("issued_ticket_id", &held["issued_ticket_id"])
						&& Self::is_within(
							fields,
							"created_at",
							held["created_at"].as_i64().unwrap(),
						)
				});
				Self::page("/v1/check_ins", records.collect(), fields)
			}
			["v2", "orders"] => {
				let known = [&PAGING[..], &[
					"event_id",
					"event_series_id",
					"status",
					"store_id",
					"txn_id",
					"barcode",
					"referral_tag",
				]];
				Self::expect(fields, &known.concat(), &["created_at"])?;
				// nor told of these, so the canceled are left out
				let status = Self::status(fields, &[
					"completed",
					"pending",
					"cancelled",
				])?;
				let records = self.orders.iter().filter(|order| {
					let events = order["line_items"].as_array().unwrap();
					let is_of = fields.get("event_id").is_none_or(|asked| {
						events.iter().any(|line| {
							let event = &line["event_summary"]["event_id"];
							asked.split(',').any(|asked| *event == asked)
						})
					});
					is_of && order["status"] == status
				});
				Self::page("/v2/orders", records.collect(), fields)
			}
			["v2", "orders", order] => find(&self.orders, order),
			_ => Err(Refused::missing()),
		}
	}

	fn act(&mut self, path: &[&str], form: &Fields) -> Answer {
		let has = |name: &str| form.get(name).filter(|value| !value.is_empty());
		// each written `true` or `false` wherever one is taken
		let flag = |name: &'static str| match form.get(name).map(String::as_str)
		{
			Some("true") => Ok(Some(true)),
			Some("false") => Ok(Some(false)),
			None => Ok(None),
			Some(_) => Err(Refused::field(name, "true or false")),
		};
		match path {
			// https://developers.tickettailor.com/docs/api/create-check-in
			["v1", "check_ins"] => {
				Self::expect(
					form,
					&[
						"issued_ticket_id",
						"quantity",
						"check_in_at",
						"local_unique_id",
					],
					&[],
				)?;
				let ticket = has("issued_ticket_id").ok_or_else(|| {
					Refused::field("issued_ticket_id", "required")
				})?;
				let quantity = match has("quantity").map(String::as_str) {
					Some("1") => 1,
					Some("-1") => -1,
					_ => return Err(Refused::field("quantity", "-1 or 1")),
				};
				let held = Self::find(&self.tickets, ticket)
					.ok_or_else(Refused::missing)?;
				if held["status"] != "valid" {
					return Err(Refused::field("issued_ticket_id", "voided"));
				}
				let unique = match has("local_unique_id") {
					Some(unique) => unique.clone(),
					None => format!("made-{}", self.made),
				};
				Ok((201, self.scan(ticket, quantity, &unique)))
			}
			// https://developers.tickettailor.com/docs/api/create-issued-ticket
			["v1", "issued_tickets"] => {
				Self::expect(
					form,
					&[
						"event_id",
						"ticket_type_id",
						"hold_id",
						"full_name",
						"email",
						"send_email",
						"barcode",
						"reference",
					],
					&[],
				)?;
				let name = has("full_name")
					.ok_or_else(|| Refused::field("full_name", "required"))?;
				let event = has("event_id")
					.ok_or_else(|| Refused::field("event_id", "required"))?;
				let kind = has("ticket_type_id").ok_or_else(|| {
					Refused::field("ticket_type_id", "required")
				})?;
				// where nobody says is not told, so it is written
				let is_mailed = flag("send_email")?.unwrap_or(true);
				let kind = self
					.events
					.iter_mut()
					.find(|held| held["id"] == event.as_str())
					.and_then(|held| held["ticket_types"].as_array_mut())
					.and_then(|kinds| {
						kinds
							.iter_mut()
							.find(|held| held["id"] == kind.as_str())
					})
					.ok_or_else(Refused::missing)?;
				let left = kind["quantity"].as_i64().unwrap();
				let is_seated = kind["id"] == format!("tt_{SEATED}");
				if left == 0 || is_seated {
					return Err(Refused::invalid("none is available"));
				}
				kind["quantity"] = json!(left - 1);
				let (kind_id, kind_name) =
					(kind["id"].clone(), kind["name"].clone());
				self.credits -= 1;
				self.made += 1;
				let mut ticket = Self::ticket(self.made, 0, Self::now());
				ticket["event_id"] = json!(event);
				ticket["order_id"] = json!(null);
				ticket["ticket_type_id"] = kind_id;
				ticket["description"] = kind_name;
				ticket["full_name"] = json!(name);
				ticket["email"] = json!(has("email"));
				ticket["reference"] = json!(has("reference"));
				ticket["source"] = json!("api");
				if let (true, Some(email)) = (is_mailed, has("email")) {
					self.mailed.push(email.into());
				}
				self.tickets.push(ticket.clone());
				Ok((201, json!({ "data": [ticket] })))
			}
			// https://developers.tickettailor.com/docs/api/void-issued-ticket-by-id
			["v1", "issued_tickets", ticket, "void"] => {
				Self::expect(form, &["void_to_hold"], &[])?;
				// where nobody says is not told, so it is kept from sale
				let is_held = flag("void_to_hold")?.unwrap_or(true);
				let held = self
					.tickets
					.iter_mut()
					.find(|held| held["id"] == *ticket)
					.ok_or_else(Refused::missing)?;
				if held["status"] == "voided" {
					return Err(Refused::new(
						409,
						"CONFLICT",
						"voided already",
					));
				}
				held["status"] = json!("voided");
				held["voided_at"] = json!(Self::now());
				held["updated_at"] = json!(Self::now());
				let hold = is_held.then(|| json!("ho_1"));
				self.holds.extend(hold.clone());
				Ok((
					200,
					json!({
						"id": ticket,
						"hold_id": hold,
						"object": "issued_ticket",
						"voided": "true",
					}),
				))
			}
			_ => Err(Refused::missing()),
		}
	}
}

impl MockTicketTailor {
	fn office(&self) -> MutexGuard<'_, MockBoxOffice> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// `payload` as Ticket Tailor posts and
	/// [signs](https://developers.tickettailor.com/docs/webhook/security) it,
	/// `ago` seconds ago. What the two parts of the header are called is not
	/// told.
	fn delivery(event: &str, payload: &Json, ago: i64) -> Request {
		let body = json!({
			"id": "wh_15",
			"created_at": "2026-01-01 10:00:00",
			"event": event,
			"resource_url": "https://api.tickettailor.com/v1/events/ev_1",
			"payload": payload,
		})
		.to_string();
		let time = MockBoxOffice::now() - ago;
		let signature = HmacSha256::sign(
			HOOK_SECRET.as_bytes(),
			format!("{time}{body}").as_bytes(),
		);
		Request::post("https://example.com/changes/hook/ticket_tailor")
			.with_header_raw(
				"tickettailor-webhook-signature",
				&format!("t={time},v1={}", digest_ext::to_hex(&signature)),
			)
			.with_body(body)
	}

	/// The fields of a form or of an address.
	fn fields(text: &str) -> Fields {
		RequestParams::parse_query(text)
			.iter()
			.map(|param| match &param.input {
				ParamInput::Text(text) => {
					(param.key.to_string(), text.to_string())
				}
				input => panic!("a form holds text, not {input:?}"),
			})
			.collect()
	}
}

impl Default for MockTicketTailor {
	fn default() -> Self {
		let mut office = MockBoxOffice {
			events: (1..=EVENTS).map(MockBoxOffice::event).collect(),
			orders: Vec::new(),
			tickets: Vec::new(),
			check_ins: Vec::new(),
			mailed: Vec::new(),
			holds: Vec::new(),
			credits: 250,
			made: 100,
		};
		// 1. what the fair sold
		for index in 1..=MANY {
			let sold = MockBoxOffice::ago(30 - index);
			office.orders.push(MockBoxOffice::order(index, FAIR, sold));
			office
				.tickets
				.push(MockBoxOffice::ticket(index, FAIR, sold));
		}
		let [first, canceled, _, _, nameless, untotaled, part, both] =
			office.orders.as_mut_slice()
		else {
			unreachable!()
		};
		// as the reference's own, an hour ahead of utc
		first["created_at"] = json!("2026-04-16T13:51:31+01:00");
		canceled["status"] = json!("cancelled");
		nameless["buyer_details"] = json!({});
		untotaled["total"] = json!(null);
		// a refund, and a line of something a store sells
		let mut refund = part["transactions"][0].clone();
		refund["type"] = json!("refund");
		refund["amount"] = json!(-300);
		part["transactions"].as_array_mut().unwrap().push(refund);
		let lines = part["line_items"].as_array_mut().unwrap();
		lines.insert(
			0,
			json!({
				"object": "line_item",
				"id": "li_90",
				"event_summary": null,
				"fulfilment": "other",
				"fulfilments": [],
				"item_id": "pr_1",
				"store_summary": { "name": "Merchandise", "store_id": "st_1" },
				"total": 1500,
				"type": "product",
			}),
		);
		// two events at once
		let mut line = both["line_items"][0].clone();
		line["event_summary"]["event_id"] = json!(format!("ev_{CLOSED}"));
		both["line_items"].as_array_mut().unwrap().push(line);

		// 2. who holds its tickets
		let ticket = |office: &mut MockBoxOffice, index: u64| {
			let sold = MockBoxOffice::ago(15);
			office
				.tickets
				.push(MockBoxOffice::ticket(index, FAIR, sold));
			office.tickets.len() - 1
		};
		office.tickets[CANCELED as usize - 1]["status"] = json!("voided");
		let nameless = &mut office.tickets[NAMELESS as usize - 1];
		for name in ["full_name", "first_name", "last_name", "email"] {
			nameless[name] = json!(null);
		}
		let given = ticket(&mut office, GIVEN);
		office.tickets[given]["order_id"] = json!(null);
		office.tickets[given]["source"] = json!("api");
		let voucher = ticket(&mut office, VOUCHER);
		office.tickets[voucher]["ticket_type_id"] = json!(null);
		office.tickets[voucher]["add_on_id"] = json!("pr_1");
		office.tickets[voucher]["description"] = json!("Festival mug");
		let untyped = ticket(&mut office, UNTYPED);
		let untyped = office.tickets[untyped].as_object_mut().unwrap();
		for name in ["ticket_type_id", "order_id", "add_on_id", "description"] {
			untyped[name] = json!(null);
		}
		ticket(&mut office, OFFLINE);
		let mut offline =
			MockBoxOffice::order(OFFLINE, FAIR, MockBoxOffice::ago(15));
		offline["status"] = json!("pending");
		offline["transactions"][0]["payment_method"] = json!("OFFLINE");
		offline["transactions"][0]["pending"] = json!(true);
		office.orders.push(offline);
		let elsewhere =
			MockBoxOffice::ticket(30, CLOSED, MockBoxOffice::ago(9));
		office.tickets.push(elsewhere);
		office.scan(&format!("it_{ARRIVED}"), 1, "long-ago");
		office.check_ins[0]["created_at"] = json!(MockBoxOffice::ago(2));

		// 3. orders of no completed purchase of tickets
		let recent = MockBoxOffice::ago(3);
		for index in [UNPAID, BASKET, NEVER_PAID, STORE] {
			let mut order = MockBoxOffice::order(index, FAIR, recent);
			order["line_items"][0]["fulfilments"] = json!([]);
			order["transactions"] = json!([]);
			order["status"] = json!("pending");
			match index {
				BASKET => {
					order["currency"] = json!(null);
					order["total"] = json!(null);
				}
				NEVER_PAID => order["status"] = json!("cancelled"),
				STORE => {
					order["status"] = json!("completed");
					order["line_items"][0]["event_summary"] = json!(null);
				}
				_ => {}
			}
			office.orders.push(order);
		}
		Self(Arc::new(Mutex::new(office)))
	}
}

impl VendorMock for MockTicketTailor {
	fn install(&self, app: &mut App) { app.add_plugins(TicketTailorPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let header = |name: &str| parts.headers.first_raw(name);
			// base64 of `sk_mock_1_key:`, the key as a username
			if header("authorization") != Some("Basic c2tfbW9ja18xX2tleTo=") {
				return Refused::new(401, "UNAUTHORIZED", "not authenticated")
					.respond()
					.xok();
			}
			if header("accept") != Some("application/json") {
				return Refused::invalid("no accept header").respond().xok();
			}
			let path =
				parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
			let mut office = this.office();
			let answer = match parts.method().as_str() {
				"GET" => {
					office.read(&path, &Self::fields(&parts.query_string()))
				}
				_ if header("content-type")
					!= Some("application/x-www-form-urlencoded") =>
				{
					Err(Refused::invalid("not a form"))
				}
				_ => {
					let form = Self::fields(core::str::from_utf8(&body)?);
					office.act(&path, &form)
				}
			};
			match answer {
				Ok((status, answer)) => Response::from_status_body(
					StatusCode::new(status),
					answer.to_string(),
					MediaType::Json,
				)
				.xok(),
				Err(refused) => refused.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Refused::new(
				401,
				"UNAUTHORIZED",
				"Your request was not authenticated correctly.",
			),
			MockRefusal::RefusedScope => Refused::new(
				403,
				"FORBIDDEN",
				"You do not have permission to perform the request.",
			),
			MockRefusal::NotFound => Refused::missing(),
			MockRefusal::Unavailable => {
				Refused::new(503, "INTERNAL_SERVER_ERROR", "")
			}
			MockRefusal::Throttled { wait } => {
				let wait = wait.as_secs().to_string();
				return Refused::new(429, "TOO_MANY_REQUESTS", "")
					.respond()
					.with_header("retry-after", &wait)
					.with_header("x-rate-limit-reset", &wait)
					.xsome();
			}
			// a `403` is all there is, no limit is of a day, and a page is
			// after an object
			MockRefusal::Forbidden
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut office = self.office();
		match event {
			MockEvent::Arrives { .. } => {
				office.sell(FAIR);
			}
			// the worst there is, a scan that leaves `updated_at` as it was
			MockEvent::Changes { .. } => {
				let made = office.made;
				office.scan("it_1", 1, &format!("scan-{made}"));
			}
			MockEvent::Vanishes { .. } => {
				let void = Fields::from([(
					"void_to_hold".to_string(),
					"false".to_string(),
				)]);
				let answer = office
					.act(&["v1", "issued_tickets", "it_4", "void"], &void);
				assert!(answer.is_ok());
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An account of the mock, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<TicketTailorAccount bx:ref="gardens" name="gardens"
				secret="tailor" hook_secret="tailor-hook"/>
			<TicketTailor account=$entity:gardens {product}/>"#
		)
	}

	fn transport(mock: &MockTicketTailor) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("tailor", KEY)
			.with_secret("tailor-hook", HOOK_SECRET)
	}

	fn event(index: u64) -> TicketedEventId {
		TicketedEventId::parse(&format!("ev_{index}")).unwrap()
	}

	fn order(index: u64) -> OrderId {
		OrderId::parse(&format!("or_{index}")).unwrap()
	}

	fn attendee(index: u64) -> AttendeeId {
		AttendeeId::parse(&format!("it_{index}")).unwrap()
	}

	fn kind(index: u64) -> TicketTypeId {
		TicketTypeId::parse(&format!("tt_{index}")).unwrap()
	}

	fn session(event: u64) -> EventSessionId {
		EventSessionId::parse(&format!("ev_{event}")).unwrap()
	}

	fn gbp(amount: &str) -> Money {
		Money::parse(&format!("{amount} GBP")).unwrap()
	}

	fn is_refused<T>(answer: Result<T>, kind: ApiFailureKind) {
		let err = answer.err().unwrap();
		TicketTailorClient::refusal(&err).xpect_eq(Some(kind));
	}

	/// An event as [`MockBoxOffice::event`] has it.
	fn known(index: u64, place: EventPlace) -> TicketedEvent {
		let zone = TimeZoneId::parse("Europe/London").unwrap();
		let zoned = |hour: u64| {
			let day = 1 + index;
			let text = format!("2040-05-{day:02}T{hour}:00:00Z");
			ZonedTime::new(
				Timestamp::parse_rfc3339(&text).unwrap(),
				zone.clone(),
			)
		};
		TicketedEvent {
			id: event(index),
			name: format!("Tulip festival {index}").into(),
			url: (index != BARE).then(|| {
				Url::parse(format!(
					"https://www.tickettailor.com/events/tulips/{index}"
				))
				.unwrap()
			}),
			state: match index {
				DRAFT => TicketedEventState::Draft,
				_ => TicketedEventState::Published,
			},
			place,
			sessions: vec![EventSession {
				id: session(index),
				// one whose end was taken away is over as it starts
				span: TimeSpan::new(
					zoned(17),
					zoned(if index == BARE { 17 } else { 21 }),
				)
				.unwrap(),
			}],
		}
	}

	fn venue(name: &str, address: &str) -> EventPlace {
		EventPlace::Venue {
			name: name.into(),
			address: Some(address.into()),
		}
	}

	fn holder(index: u64) -> TicketAttendee {
		let is_untyped = index == UNTYPED;
		TicketAttendee {
			id: attendee(index),
			order: (index < GIVEN || index == OFFLINE).then(|| order(index)),
			event: event(FAIR),
			session: session(FAIR),
			ticket_type: (!is_untyped).then(|| kind(3)),
			ticket_type_name: if is_untyped { "" } else { "Presale" }.into(),
			name: (index != NAMELESS).then(|| "Bo Sample".into()),
			state: match index {
				CANCELED => TicketState::Canceled,
				_ => TicketState::Valid,
			},
			checked_in: index == ARRIVED,
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tickets() {
		let ticket_type = |index, name: &str, price| TicketType {
			id: kind(index),
			name: name.into(),
			price,
			quantity: Some(60),
		};
		let ids = TicketingMockIds {
			events: (1..=EVENTS).map(event).collect(),
			known: vec![
				known(FAIR, venue("Flower festival gardens", "SW1 3BR, GB")),
				known(DRAFT, EventPlace::Online),
				known(CLOSED, venue("SW1 3BR, GB", "SW1 3BR, GB")),
				known(UNPLACED, EventPlace::Unstated),
				known(BARE, EventPlace::Unstated),
			],
			event: event(FAIR),
			ticket_types: vec![
				ticket_type(1, "Adult", TicketPrice::Fixed(gbp("8.00"))),
				ticket_type(2, "Child", TicketPrice::Free),
				ticket_type(3, "Presale", TicketPrice::Fixed(gbp("6.00"))),
			],
			orders: (1..=MANY).chain([OFFLINE]).map(order).collect(),
			order: TicketOrder {
				id: order(1),
				event: event(FAIR),
				buyer: Buyer {
					contact: None,
					name: Some("Ada Sample".into()),
					email: Some("ada@example.com".into()),
				},
				total: gbp("6.50"),
				placed: Timestamp::parse_rfc3339("2026-04-16T12:51:31Z")
					.unwrap(),
			},
			unfinished: Some(order(UNPAID)),
			attendees: (1..=GIVEN)
				.chain([UNTYPED, OFFLINE])
				.map(attendee)
				.collect(),
			holders: [ARRIVED, CANCELED, NAMELESS, GIVEN, UNTYPED, OFFLINE]
				.map(holder)
				.to_vec(),
			attendance: (session(FAIR), Attendance {
				expected: 10,
				arrived: 1,
			}),
		};
		transport(&MockTicketTailor::default())
			.run(&scene(r#"verbs=["ticketing"]"#), async move |scene| {
				let tickets = scene.handle::<TicketingClient>().await?;
				TicketingClient::run(tickets, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// What is no purchase of a ticket is none however it is asked for, and
	/// what a purchase says is read whole.
	#[beet::test(timeout_ms = 60_000)]
	async fn tells_a_purchase_from_a_basket() {
		transport(&MockTicketTailor::default())
			.run(&scene(r#"verbs=["ticketing"]"#), async |scene| {
				let tickets = scene.handle::<TicketingClient>().await?;
				for index in [UNPAID, BASKET, NEVER_PAID, STORE] {
					tickets.order(order(index)).await?.xpect_none();
				}
				// 1. canceled since, and its total its lines'
				let read = async |index| -> Result<TicketOrder> {
					tickets.order(order(index)).await?.unwrap().xok()
				};
				read(CANCELED).await?.total.xpect_eq(gbp("6.50"));
				read(6).await?.total.xpect_eq(gbp("6.50"));
				// 2. a line of a store's before that of the event
				read(7).await?.event.xpect_eq(event(FAIR));
				// 3. one of two events is of whichever is asked about
				read(8).await?.event.xpect_eq(event(FAIR));
				let elsewhere = ContractChecks::new(&scene.mock)
					.listing("orders", |page| {
						tickets.orders(event(CLOSED), None, page)
					})
					.await?;
				elsewhere.len().xpect_eq(1);
				elsewhere[0].id.xpect_eq(order(8));
				elsewhere[0].event.xpect_eq(event(CLOSED));
				// 4. a voucher for a product lets nobody in
				tickets.attendee(attendee(VOUCHER)).await?.xpect_none();
				// 5. an id that would read as a list is never asked for
				let asked = scene.mock.calls().len();
				let two = TicketedEventId::parse("ev_1,ev_2")?;
				tickets.event(two.clone()).await?.xpect_none();
				is_refused(
					tickets.orders(two, None, None).await,
					ApiFailureKind::NotFound,
				);
				scene.mock.calls().len().xpect_eq(asked);
				OK
			})
			.await
			.unwrap();
	}

	/// The key is proven by what it opens, and the box office named where its
	/// roles allow.
	#[beet::test]
	async fn says_whose_the_key_is() {
		transport(&MockTicketTailor::default())
			.run(&scene(""), async |scene| {
				let client = scene.own::<TicketTailorClient>().await?;
				let identity = client.account.check().await?;
				identity.name.xpect_eq(Some("Example Gardens".into()));
				identity.id.xpect_none();
				let scope = MockFault::Refuse(MockRefusal::RefusedScope);
				scene.mock.fail_after(1, scope);
				client.account.check().await?.name.xpect_none();
				let lapsed = MockFault::Refuse(MockRefusal::LapsedToken);
				scene.mock.fail_next(lapsed);
				is_refused(
					client.account.check().await,
					ApiFailureKind::Unauthorized,
				);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for resource in [ATTENDEES, ORDERS] {
			transport(&MockTicketTailor::default())
				.run(
					&scene(&format!(r#"watch=["{resource}"]"#)),
					async move |scene| {
						let feed = scene.feed(resource).await?;
						ChangeChecks::new(&scene.mock).feed(&feed).await
					},
				)
				.await
				.unwrap();
		}
	}

	/// Each change told once, those the vendor gives no time of among them.
	#[beet::test(timeout_ms = 60_000)]
	async fn tells_what_no_list_goes_by() {
		let mock = MockTicketTailor::default();
		transport(&mock)
			.run(&scene(r#"watch=["attendees", "orders"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let tickets = scene.feed(ATTENDEES).await?;
					let orders = scene.feed(ORDERS).await?;
					let landed = async || -> Result<(u64, u64)> {
						(
							tickets.pass().await?.landed,
							orders.pass().await?.landed,
						)
							.xok()
					};
					landed().await?.xpect_eq((0, 0));
					// 1. a scan that leaves the ticket's own time as it was
					scene.mock.happen(MockEvent::Changes {
						resource: ATTENDEES.into(),
					});
					landed().await?.xpect_eq((1, 0));
					// 2. a ticket voided
					scene.mock.happen(MockEvent::Vanishes {
						resource: ATTENDEES.into(),
					});
					landed().await?.xpect_eq((2, 0));
					// 3. an order canceled, which says of itself no more
					mock.office().orders[3]["status"] = json!("cancelled");
					landed().await?.1.xpect_eq(1);
					// 4. a basket left behind is no order
					let mut basket =
						MockBoxOffice::order(90, FAIR, MockBoxOffice::now());
					basket["status"] = json!("pending");
					basket["line_items"][0]["fulfilments"] = json!([]);
					mock.office().orders.push(basket);
					landed().await?.1.xpect_eq(1);
					// 5. an offline payment confirmed
					mock.office()
						.orders
						.iter_mut()
						.find(|held| held["id"] == format!("or_{OFFLINE}"))
						.unwrap()["status"] = json!("completed");
					landed().await?.1.xpect_eq(2);
					OK
				}
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockTicketTailor::default();
		let ticket = mock.office().tickets[0].clone();
		transport(&mock)
			.run(&scene(r#"watch=["attendees"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let sign = |ago| {
					let event = "ISSUED_TICKET.CREATED";
					MockTicketTailor::delivery(event, &ticket, ago)
				};
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: sign(0),
						old: Some(sign(3_600)),
					})
					.await
			})
			.await
			.unwrap();
	}

	/// What is both delivered and polled is told once, and every kind of
	/// delivery is taken, one that does not read losing nothing.
	#[beet::test(timeout_ms = 60_000)]
	async fn tells_a_delivery_once() {
		let mock = MockTicketTailor::default();
		transport(&mock)
			.run(&scene(r#"watch=["attendees", "orders"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let tickets = scene.feed(ATTENDEES).await?;
					let orders = scene.feed(ORDERS).await?;
					tickets.pass().await?;
					orders.pass().await?;
					let hook = scene.hook().await?;
					let deliver = async |event: &str, body: &Json| -> Result {
						let (parts, body) =
							MockTicketTailor::delivery(event, body, 0)
								.into_parts();
						let body = body.into_bytes().await?;
						hook.deliver(&parts, &body, Timestamp::now())
							.await?
							.xpect_some();
						OK
					};
					let landed = async || -> Result<(u64, u64)> {
						(
							tickets.pass().await?.landed,
							orders.pass().await?.landed,
						)
							.xok()
					};
					// 1. sold, sent twice, and polled
					let made = mock.office().sell(FAIR);
					let ticket = mock.office().tickets.last().unwrap().clone();
					ticket["id"].xpect_eq(json!(format!("it_{made}")));
					for event in
						["ISSUED_TICKET.CREATED", "issued_ticket.created"]
					{
						deliver(event, &ticket).await?;
					}
					let order = mock.office().orders.last().unwrap().clone();
					deliver("ORDER_V2.CREATED", &order).await?;
					landed().await?.xpect_eq((1, 1));
					// 2. of what is not watched, whose payloads are their own
					for event in [
						"EVENT.CREATED",
						"EVENT.UPDATED",
						"EVENT.DELETED",
						"ISSUED_MEMBERSHIP.CREATED",
						"ISSUED_MEMBERSHIP.UPDATED",
						"WAITLIST_SIGNUP.CREATED",
						"BASKET.EXPIRED",
					] {
						deliver(event, &json!({ "id": "x_1" })).await?;
					}
					// 3. a voucher for a product, and a ticket cut short
					let voucher = mock.office().tickets[9].clone();
					voucher["add_on_id"].xpect_eq(json!("pr_1"));
					deliver("ISSUED_TICKET.UPDATED", &voucher).await?;
					deliver("ISSUED_TICKET.UPDATED", &json!({ "id": "it_1" }))
						.await?;
					landed().await?.xpect_eq((1, 1));
					OK
				}
			})
			.await
			.unwrap();
	}

	/// No call of Ticket Tailor's adds a webhook, so whoever would is told
	/// where.
	#[beet::test]
	async fn says_where_a_webhook_is_added() {
		transport(&MockTicketTailor::default())
			.run(
				r#"<TicketTailorAccount bx:ref="gardens" name="gardens"
					secret="tailor"/>
				<TicketTailor account=$entity:gardens watch=["orders"]/>"#,
				async |scene| {
					let hook = scene.hook().await?;
					let url = Url::parse("https://example.com/hook")?;
					hook.register(url)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("Settings > API > Webhooks")
						.xpect_contains("`hook_secret`");
					OK
				},
			)
			.await
			.unwrap();
	}

	/// The door, which may be asked twice of anybody, each scan being counted
	/// once.
	#[beet::test(timeout_ms = 60_000)]
	async fn lets_people_in() {
		let mock = MockTicketTailor::default();
		transport(&mock)
			.run(&scene(r#"verbs=["ticket_tailor"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let client = scene.own::<TicketTailorClient>().await?;
					let net = |index: u64| {
						let ticket = format!("it_{index}");
						mock.office()
							.check_ins
							.iter()
							.filter(|scan| {
								scan["issued_ticket_id"] == ticket.as_str()
							})
							.map(|scan| scan["quantity"].as_i64().unwrap())
							.collect::<Vec<_>>()
					};
					// 1. in and out and in, each asked twice
					for is_in in [true, false, true] {
						for _ in 0..2 {
							let held = match is_in {
								true => client.check_in(attendee(1)).await?,
								false => client.check_out(attendee(1)).await?,
							};
							held.checked_in.xpect_eq(is_in);
							held.xpect_eq(TicketAttendee {
								checked_in: is_in,
								..holder(1)
							});
						}
					}
					net(1).xpect_eq(vec![1, -1, 1]);
					// 2. a reply lost or spoiled, sent again under one id
					let tickets = [4, 5, 6, 7, 8];
					let checks = ContractChecks::new(&scene.mock);
					let ticket = move |act: usize| tickets[act % tickets.len()];
					checks
						.settles(
							"check in",
							|act| {
								let client = client.clone();
								Box::pin(async move {
									client
										.check_out(attendee(ticket(act)))
										.await?;
									OK
								})
							},
							|act| {
								let client = client.clone();
								Box::pin(async move {
									client.check_in(attendee(ticket(act))).await
								})
							},
							|act| {
								let sum = net(ticket(act)).iter().sum::<i64>();
								Box::pin(async move {
									assert!((0..=1).contains(&sum), "{sum}");
									(sum == 1).xok()
								})
							},
						)
						.await?;
					// 3. one voided is turned away, as is a voucher
					let asked = mock.office().check_ins.len();
					is_refused(
						client.check_in(attendee(CANCELED)).await,
						ApiFailureKind::Conflict,
					);
					for index in [VOUCHER, 999] {
						is_refused(
							client.check_in(attendee(index)).await,
							ApiFailureKind::NotFound,
						);
					}
					mock.office().check_ins.len().xpect_eq(asked);
					OK
				}
			})
			.await
			.unwrap();
	}

	/// A ticket is voided once and its place goes back on sale.
	#[beet::test(timeout_ms = 60_000)]
	async fn voids_a_ticket() {
		let mock = MockTicketTailor::default();
		transport(&mock)
			.run(&scene(r#"verbs=["ticket_tailor"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let client = scene.own::<TicketTailorClient>().await?;
					for _ in 0..2 {
						client.void_ticket(attendee(1)).await?.xpect_eq(
							TicketAttendee {
								state: TicketState::Canceled,
								..holder(1)
							},
						);
					}
					// each act has a ticket of its own
					let sold = Arc::new(Mutex::new(BTreeMap::new()));
					let ticket = {
						let (sold, mock) = (sold.clone(), mock.clone());
						move |act: usize| {
							*sold
								.lock()
								.unwrap()
								.entry(act)
								.or_insert_with(|| mock.office().sell(FAIR))
						}
					};
					ContractChecks::new(&scene.mock)
						.settles(
							"void ticket",
							|act| {
								ticket(act);
								Box::pin(async { OK })
							},
							|act| {
								let client = client.clone();
								let ticket = attendee(ticket(act));
								Box::pin(async move {
									client.void_ticket(ticket).await
								})
							},
							|act| {
								let id = format!("it_{}", ticket(act));
								let is_voided = MockBoxOffice::find(
									&mock.office().tickets,
									&id,
								)
								.unwrap()["status"] == "voided";
								Box::pin(async move { is_voided.xok() })
							},
						)
						.await?;
					mock.office().holds.len().xpect_eq(0);
					is_refused(
						client.void_ticket(attendee(999)).await,
						ApiFailureKind::NotFound,
					);
					OK
				}
			})
			.await
			.unwrap();
	}

	/// Whoever is asked sees what would be given to whom and at what cost, and
	/// whose ticket would be voided.
	#[beet::test]
	async fn shows_what_it_would_do() {
		transport(&MockTicketTailor::default())
			.run(&scene(r#"verbs=["ticketing"]"#), async |scene| {
				let tag = scene
					.world()
					.with_state::<Query<Entity, With<TicketTailorClient>>, _>(
						|query| query.iter().next(),
					)
					.await
					.unwrap();
				let tag = scene.world().entity(tag);
				let give = Request::post("issue-ticket").with_json_body(
					&json!({ "ticket": {
						"event": "ev_1",
						"ticket_type": "tt_1",
						"name": "Cy Sample",
						"email": "cy@example.com",
						"send_email": true,
					}}),
				)?;
				tag.call_detached(
					TicketTailorIssueTicket::describe.into_action(),
					give,
				)
				.await?
				.xpect_eq(
					"one credit, for the ticket `Adult` to Tulip festival 1 for \
					 Cy Sample, mailed to cy@example.com",
				);
				tag.call_detached(
					TicketTailorVoidTicket::describe.into_action(),
					Request::post("void-ticket?attendee=it_1"),
				)
				.await?
				.xpect_eq("the `Presale` ticket of Bo Sample to `ev_1`");
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn gives_a_ticket_once() {
		let mock = MockTicketTailor::default();
		transport(&mock)
			.run(&scene(r#"verbs=["ticket_tailor"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let client = scene.own::<TicketTailorClient>().await?;
					let issuer =
						client.clone().with_receipts(CallReceipts::new(
							TableStore::new(InMemoryTableStore::new()),
							TicketTailor::ID,
							"gardens",
						));
					let new = |act: usize| TicketTailorNewTicket {
						event: event(FAIR),
						ticket_type: kind(1),
						name: format!("Cy {act}").into(),
						email: Some("cy@example.com".into()),
						send_email: false,
						reference: Some(format!("guest-{act}").into()),
					};
					let checks = ContractChecks::new(&scene.mock);
					let ask = |act: usize, token| {
						issuer.issue_ticket(new(act), token)
					};
					let happened = |act: usize| -> Reply<usize> {
						let name = format!("Cy {act}");
						let count = mock
							.office()
							.tickets
							.iter()
							.filter(|held| held["full_name"] == name.as_str())
							.count();
						Box::pin(async move { count.xok() })
					};
					checks.act("issue ticket", false, ask, happened).await?;
					// 1. nobody was written to who was not to be
					mock.office().mailed.len().xpect_eq(0);
					// 2. the answer is the ticket, of no order
					let act = checks.next_act();
					let made = ask(act, CallToken::mint()).await?;
					let held = client.attendee(made).await?.unwrap();
					held.name.xpect_eq(Some(format!("Cy {act}").into()));
					held.order.xpect_none();
					held.ticket_type.xpect_eq(Some(kind(1)));
					// 3. mailed where asked, and refused with no address
					// before anything is sent
					let mail = TicketTailorNewTicket {
						send_email: true,
						..new(checks.next_act())
					};
					issuer
						.issue_ticket(mail.clone(), CallToken::mint())
						.await?;
					mock.office()
						.mailed
						.clone()
						.xpect_eq(vec![SmolStr::new("cy@example.com")]);
					let asked = scene.mock.calls().len();
					let nowhere = TicketTailorNewTicket {
						email: None,
						..mail
					};
					issuer
						.issue_ticket(nowhere, CallToken::mint())
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("needs an `email`");
					scene.mock.calls().len().xpect_eq(asked);
					// 4. a seat on a chart, and none left
					let seated = TicketTailorNewTicket {
						event: event(CLOSED),
						ticket_type: kind(SEATED),
						..new(checks.next_act())
					};
					is_refused(
						issuer.issue_ticket(seated, CallToken::mint()).await,
						ApiFailureKind::Invalid,
					);
					mock.office().events[0]["ticket_types"][0]["quantity"] =
						json!(0);
					let credits = mock.office().credits;
					is_refused(
						ask(checks.next_act(), CallToken::mint()).await,
						ApiFailureKind::Invalid,
					);
					mock.office().credits.xpect_eq(credits);
					OK
				}
			})
			.await
			.unwrap();
	}
}
