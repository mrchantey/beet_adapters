//! [`MockEventbrite`], one organization at Eventbrite and another beside it,
//! and the suites run over them.
//!
//! Written from Eventbrite's own
//! [blueprint](https://www.eventbrite.com/platform/new/docs/eventbrite-api-v3-public.apib),
//! the source of [its reference](https://www.eventbrite.com/platform/api). What
//! a write makes is answered at first only to a request that carries the
//! waypoint it gave, as
//! [eventual consistency](https://www.eventbrite.com/platform/api#/introduction/eventual-consistency)
//! allows.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const TOKEN: &str = "mock-token";

const ORGANIZATION: u64 = 7001;
/// Another the same person is of.
const NEIGHBOR: u64 = 7002;

/// Fewer than the fifty a page usually holds, each saying how it goes on, so
/// three pages take few records.
const A_PAGE: usize = 3;

/// The event tickets are sold to, and others in each state and at each place
/// the API tells apart.
const FAIR: u64 = 1001;
const DRAFT: u64 = 1002;
const UNPLACED: u64 = 1003;
const CANCELED: u64 = 1004;
/// Over and paid out, some years ago.
const OVER: u64 = 1005;
const EVENTS: core::ops::RangeInclusive<u64> = 1001..=1008;
/// The neighbor's, which is public.
const NEXT_DOOR: u64 = 1009;

/// The orders of the fair, one ticket each but the first, which has three.
const ORDERS: core::ops::RangeInclusive<u64> = 1..=8;
/// One its buyer never finished, one of another event, one of years ago, and
/// the neighbor's.
const BEGUN: u64 = 20;
const ELSEWHERE: u64 = 21;
const OLD: u64 = 22;
const NEIGHBORS: u64 = 23;

/// A clone is the same Eventbrite.
#[derive(Clone)]
struct MockEventbrite(Arc<Mutex<MockBoxOffice>>);

/// Each record as Eventbrite answers it, an event and a ticket class with the
/// `waypoint` it was written at beside.
struct MockBoxOffice {
	events: Vec<Json>,
	classes: Vec<Json>,
	venues: Vec<Json>,
	orders: Vec<Json>,
	attendees: Vec<Json>,
	webhooks: Vec<Json>,
	made: u64,
	waypoint: u64,
}

/// A refusal, by its status and its constant.
struct Refused(u16, &'static str);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	const MISSING: Self = Self(404, "NOT_FOUND");
	const BAD: Self = Self(400, "ARGUMENTS_ERROR");

	fn respond(&self) -> Response {
		Response::from_status_body(
			StatusCode::new(self.0),
			json!({
				"error": self.1,
				"error_description": format!("refused as {}", self.1),
				"status_code": self.0,
			})
			.to_string(),
			MediaType::Json,
		)
	}
}

fn money(value: u64) -> Json {
	json!({
		"currency": "AUD",
		"value": value,
		"major_value": format!("{}.{:02}", value / 100, value % 100),
		"display": format!("A${}.{:02}", value / 100, value % 100),
	})
}

impl MockBoxOffice {
	const DAY: Duration = Duration::from_secs(24 * 60 * 60);

	/// To the second, as every time here is.
	fn ago(days: u64) -> Json {
		json!(
			(Timestamp::now() - Self::DAY * u32::try_from(days).unwrap())
				.format_iso8601_secs()
		)
	}

	fn text(text: &str) -> Json { json!({ "text": text, "html": text }) }

	fn event(id: u64) -> Json {
		let year = if id == OVER { 2020 } else { 2040 };
		let time = |hour: u64| {
			json!({
				"timezone": "Australia/Sydney",
				"utc": format!("{year}-03-{:02}T0{hour}:00:00Z", id - 1000),
				"local": format!("{year}-03-{:02}T1{hour}:00:00", id - 1000),
			})
		};
		json!({
			"id": id.to_string(),
			"name": Self::text(&format!("Pottery fair {id}")),
			"description": Self::text("Pots."),
			"url": format!("https://www.eventbrite.com/e/{id}"),
			"start": time(1),
			"end": time(3),
			"organization_id": match id {
				NEXT_DOOR => NEIGHBOR.to_string(),
				_ => ORGANIZATION.to_string(),
			},
			"created": Self::ago(400),
			"changed": Self::ago(300),
			"status": match id {
				DRAFT => "draft",
				CANCELED => "canceled",
				OVER => "completed",
				1006 => "started",
				1007 => "ended",
				_ => "live",
			},
			"currency": "AUD",
			"online_event": id == DRAFT,
			"venue_id": match id {
				DRAFT | UNPLACED => json!(null),
				_ => json!("3001"),
			},
			"waypoint": 0,
		})
	}

	/// What the fair sells, one held back and one donated among them.
	fn classes() -> Vec<Json> {
		let class = |id: u64, name: &str, more: Json| {
			let mut class = json!({
				"id": id.to_string(),
				"event_id": FAIR.to_string(),
				"name": name,
				"category": "admission",
				"free": false,
				"donation": false,
				"cost": null,
				"capacity": 60,
				"hidden": false,
				"waypoint": 0,
			});
			for (field, value) in more.as_object().unwrap() {
				class[field] = value.clone();
			}
			class
		};
		vec![
			class(501, "Adult", json!({ "cost": money(3750) })),
			class(502, "Child", json!({ "free": true })),
			class(
				503,
				"Supporter",
				json!({ "donation": true, "category": "donation",
					"capacity": null }),
			),
			class(
				504,
				"Tea towel",
				json!({ "cost": money(1500), "category": "add_on" }),
			),
			class(505, "Front row", json!({ "free": true, "is_hold": true })),
		]
	}

	/// An order of a ticket to `event`, or three, changed `days` ago. The
	/// second's ticket is canceled, the third's holder has arrived, the fourth
	/// names nobody, and the sixth and seventh are refunded, one of the sixth's
	/// two only.
	fn sell(&mut self, id: u64, event: u64, days: u64) {
		let changed = Self::ago(days);
		let tickets = match id {
			1 => vec![501, 501, 502],
			6 => vec![501, 501],
			_ => vec![501],
		};
		self.orders.push(json!({
			"id": id.to_string(),
			"created": Self::ago(days + 1),
			"changed": changed,
			"name": "Ada Sample",
			"first_name": "Ada",
			"last_name": "Sample",
			"email": "ada@example.com",
			"event_id": event.to_string(),
			"status": match id {
				BEGUN => "started",
				5 => "pending",
				_ => "placed",
			},
			"costs": {
				"base_price": money(3750),
				"gross": money(3999),
				"eventbrite_fee": money(249),
				"payment_fee": money(0),
				"tax": money(0),
			},
		}));
		if id == BEGUN {
			return;
		}
		for (index, class) in tickets.into_iter().enumerate() {
			let is_refunded = id == 7 || (id == 6 && index == 0);
			self.attendees.push(json!({
				"id": (id * 10 + index as u64).to_string(),
				"created": Self::ago(days + 1),
				"changed": changed,
				"ticket_class_id": class.to_string(),
				"ticket_class_name": match class {
					501 => "Adult",
					_ => "Child",
				},
				"event_id": event.to_string(),
				"order_id": id.to_string(),
				"profile": match id {
					4 => json!({}),
					_ => json!({
						"name": "Bo Sample",
						"email": "bo@example.com",
						"age": 40,
						"company": "Nobody's business",
					}),
				},
				"checked_in": id == 3,
				"cancelled": id == 2 || is_refunded,
				"refunded": is_refunded,
				"status": "Attending",
			}));
		}
	}

	fn sell_now(&mut self) {
		self.made += 1;
		self.sell(self.made, FAIR, 0);
	}

	fn find<'a>(
		records: &'a mut [Json],
		id: &str,
	) -> std::result::Result<&'a mut Json, Refused> {
		records
			.iter_mut()
			.find(|held| held["id"] == id)
			.ok_or(Refused::MISSING)
	}

	/// A page of `records` changed since what `parts` asks, and seen by the
	/// waypoint it carries.
	fn page(
		name: &str,
		records: impl Iterator<Item = Json>,
		parts: &RequestParts,
	) -> Answer {
		// 1. those asked for
		let since = parts
			.get_param("changed_since")
			.map(|since| Timestamp::parse_rfc3339(since).ok_or(Refused::BAD))
			.transpose()?;
		let records = records
			.filter(|held| {
				since.is_none_or(|since| {
					let changed = held["changed"].as_str().unwrap();
					Timestamp::parse_rfc3339(changed).unwrap() >= since
				})
			})
			.filter(|held| Self::is_seen(held, parts))
			.collect::<Vec<_>>();
		// 2. from where the last page ended
		let first = match parts.get_param("continuation") {
			None => 0,
			Some(token) => token
				.strip_prefix("from-")
				.and_then(|first| first.parse::<usize>().ok())
				.ok_or(Refused(400, "BAD_CONTINUATION_TOKEN"))?,
		};
		let last = first + A_PAGE;
		let mut pagination = json!({
			"object_count": records.len(),
			"page_number": first / A_PAGE + 1,
			"page_size": A_PAGE,
			"page_count": records.len().div_ceil(A_PAGE),
			"has_more_items": records.len() > last,
		});
		if records.len() > last {
			pagination["continuation"] = json!(format!("from-{last}"));
		}
		Ok(json!({
			"pagination": pagination,
			name: records.into_iter().skip(first).take(A_PAGE)
				.collect::<Json>(),
		}))
	}

	fn is_seen(held: &Json, parts: &RequestParts) -> bool {
		let carried = parts
			.headers
			.first_raw(EventbriteClient::WAYPOINT)
			.map_or(0, |token| token.parse::<u64>().unwrap());
		held["waypoint"].as_u64().unwrap_or_default() <= carried
	}

	/// The event, with whatever `parts` asks beside it.
	fn whole_event(&self, event: &Json, parts: &RequestParts) -> Json {
		let mut event = event.clone();
		if parts.get_param("expand") == Some("venue") {
			event["venue"] = self
				.venues
				.iter()
				.find(|venue| venue["id"] == event["venue_id"])
				.cloned()
				.unwrap_or_default();
		}
		event
	}

	fn whole_order(&self, order: &Json, parts: &RequestParts) -> Json {
		let mut order = order.clone();
		if parts.get_param("expand") == Some("attendees") {
			order["attendees"] = self
				.attendees
				.iter()
				.filter(|held| held["order_id"] == order["id"])
				.cloned()
				.collect();
		}
		order
	}

	/// Whether the organization `id` has the event, by its id.
	fn has(&self, id: &str, event: &Json) -> bool {
		self.events
			.iter()
			.any(|held| held["id"] == *event && held["organization_id"] == id)
	}

	/// The orders a listing holds, those standing unless more is asked for.
	fn orders_of(
		&self,
		parts: &RequestParts,
		is_of: impl Fn(&Json) -> bool,
	) -> Answer {
		let is_every = match parts.get_param("status") {
			None | Some("active") => false,
			Some("both") => true,
			Some(_) => return Err(Refused::BAD),
		};
		let is_standing = |order: &Json| {
			order["status"] == "placed"
				&& self.attendees.iter().any(|held| {
					held["order_id"] == order["id"]
						&& held["cancelled"] == false
				})
		};
		let orders = self
			.orders
			.iter()
			.filter(|order| is_of(order))
			.filter(|order| is_every || is_standing(order))
			.map(|order| self.whole_order(order, parts))
			.collect::<Vec<_>>();
		Self::page("orders", orders.into_iter(), parts)
	}

	fn read(&mut self, path: &[&str], parts: &RequestParts) -> Answer {
		match path {
			["users", "me"] => Ok(json!({
				"id": "9001",
				"name": "Ada Sample",
				"emails": [{ "email": "ada@example.com", "verified": true }],
			})),
			["users", "me", "organizations"] => {
				let held = [(ORGANIZATION, "Pottery"), (NEIGHBOR, "Next door")]
					.map(|(id, name)| {
						json!({
							"id": id.to_string(),
							"name": name,
							"vertical": "default",
							"image_id": null,
						})
					});
				Self::page("organizations", held.into_iter(), parts)
			}
			["organizations", id, "events"] => {
				// an event of no said status is a live one
				if parts.get_param("status") != Some("all") {
					return Err(Refused::BAD);
				}
				let is_ahead =
					parts.get_param("time_filter") == Some("current_future");
				let now = Timestamp::now();
				let events = self
					.events
					.iter()
					.filter(|event| event["organization_id"] == *id)
					.filter(|event| {
						let end = event["end"]["utc"].as_str().unwrap();
						!is_ahead
							|| Timestamp::parse_rfc3339(end).unwrap() > now
					})
					.map(|event| self.whole_event(event, parts))
					.collect::<Vec<_>>();
				Self::page("events", events.into_iter(), parts)
			}
			["organizations", id, "orders"] => {
				self.orders_of(parts, |order| self.has(id, &order["event_id"]))
			}
			["organizations", id, "attendees"] => {
				let held = self
					.attendees
					.iter()
					.filter(|held| self.has(id, &held["event_id"]))
					.cloned();
				Self::page("attendees", held, parts)
			}
			["organizations", _, "venues"] => {
				Self::page("venues", self.venues.iter().cloned(), parts)
			}
			["organizations", _, "webhooks"] => {
				Self::page("webhooks", self.webhooks.iter().cloned(), parts)
			}
			// the public reads any that is public
			["events", id] => {
				let event = Self::find(&mut self.events, id)?.clone();
				match Self::is_seen(&event, parts) {
					true => Ok(self.whole_event(&event, parts)),
					false => Err(Refused::MISSING),
				}
			}
			["events", id, "ticket_classes"] => {
				Self::find(&mut self.events, id)?;
				let is_all = parts.get_param("category") == Some("all");
				let is_held = parts.get_param("include_holds") == Some("true");
				let classes = self
					.classes
					.iter()
					.filter(|class| class["event_id"] == *id)
					.filter(|class| is_all || class["category"] == "admission")
					.filter(|class| is_held || class["is_hold"] != true)
					.cloned();
				Self::page("ticket_classes", classes, parts)
			}
			["events", id, "orders"] => {
				Self::find(&mut self.events, id)?;
				self.orders_of(parts, |order| order["event_id"] == *id)
			}
			["events", id, "attendees"] => {
				Self::find(&mut self.events, id)?;
				let held = self
					.attendees
					.iter()
					.filter(|held| held["event_id"] == *id)
					.cloned();
				Self::page("attendees", held, parts)
			}
			["events", event, "attendees", id] => {
				let held = Self::find(&mut self.attendees, id)?.clone();
				match held["event_id"] == *event {
					true => Ok(held),
					false => Err(Refused::MISSING),
				}
			}
			["orders", id] => {
				let order = Self::find(&mut self.orders, id)?.clone();
				Ok(self.whole_order(&order, parts))
			}
			_ => Err(Refused::MISSING),
		}
	}

	fn act(&mut self, path: &[&str], body: Json) -> Answer {
		self.made += 1;
		self.waypoint += 1;
		let made = self.made.to_string();
		match path {
			["organizations", id, "events"] => {
				let mut event = json!({
					"id": made,
					"url": format!("https://www.eventbrite.com/e/{made}"),
					"organization_id": id,
					"status": "draft",
					"online_event": false,
					"venue_id": null,
					"changed": Self::ago(0),
				});
				self.write_event(&mut event, &body["event"])?;
				for required in ["name", "start", "end", "currency"] {
					if event[required].is_null() {
						return Err(Refused::BAD);
					}
				}
				self.events.push(event.clone());
				Ok(event)
			}
			["organizations", _, "venues"] => {
				let mut venue = body["venue"].clone();
				if venue["name"].as_str().is_none_or(str::is_empty) {
					return Err(Refused::BAD);
				}
				let street = venue["address"]["address_1"].clone();
				venue["address"]["localized_address_display"] = street;
				venue["id"] = json!(made);
				self.venues.push(venue.clone());
				Ok(venue)
			}
			["organizations", id, "webhooks"] => {
				let (Some(url), Some(actions)) =
					(body["endpoint_url"].as_str(), body["actions"].as_str())
				else {
					return Err(Refused::BAD);
				};
				let webhook = json!({
					"id": made,
					"endpoint_url": url,
					"actions": actions.split(',').collect::<Json>(),
					"user_id": id,
					"event_id": null,
				});
				self.webhooks.push(webhook.clone());
				Ok(webhook)
			}
			["events", id] => {
				let mut event = Self::find(&mut self.events, id)?.clone();
				self.write_event(&mut event, &body["event"])?;
				*Self::find(&mut self.events, id)? = event.clone();
				Ok(event)
			}
			["events", id, "ticket_classes"] => {
				let event = Self::find(&mut self.events, id)?.clone();
				let class = &body["ticket_class"];
				let is = |field: &str| class[field] == true;
				let cost = class["cost"]
					.as_str()
					.map(|cost| {
						let (currency, value) =
							cost.split_once(',').ok_or(Refused::BAD)?;
						if event["currency"] != currency {
							return Err(Refused(400, "CURRENCY_MISMATCH"));
						}
						value
							.parse::<u64>()
							.map(money)
							.map_err(|_| Refused::BAD)
					})
					.transpose()?;
				match (&cost, is("free"), is("donation")) {
					(None, false, false) => {
						return Err(Refused(400, "NO_COST"));
					}
					(Some(_), true, _) => {
						return Err(Refused(400, "FREE_AND_COST"));
					}
					_ => {}
				}
				if class["capacity"].is_null() && !is("donation") {
					return Err(Refused(400, "NO_QUANTITY_TOTAL"));
				}
				let class = json!({
					"id": made,
					"event_id": id,
					"name": class["name"],
					"category": if is("donation") { "donation" }
						else { "admission" },
					"free": is("free"),
					"donation": is("donation"),
					"cost": cost,
					"capacity": class["capacity"],
					"waypoint": self.waypoint,
				});
				self.classes.push(class.clone());
				Ok(class)
			}
			["events", id, act] => self.turn(id, act),
			_ => Err(Refused::MISSING),
		}
	}

	/// By [Create an Event](https://www.eventbrite.com/platform/api#/reference/event/create/create-an-event)
	/// and the update beside it.
	fn write_event(
		&self,
		event: &mut Json,
		fields: &Json,
	) -> std::result::Result<(), Refused> {
		let time = |value: &Json| {
			let (Some(utc), Some(timezone)) =
				(value["utc"].as_str(), value["timezone"].as_str())
			else {
				return Err(Refused::BAD);
			};
			let zone = TimeZoneId::parse(timezone)
				.map_err(|_| Refused(400, "UNSUPPORTED_TIMEZONE"))?;
			let time = ZonedTime::new(
				Timestamp::parse_rfc3339(utc).ok_or(Refused::BAD)?,
				zone,
			);
			Ok(json!({
				"timezone": timezone,
				"utc": utc,
				"local": time.format_local().unwrap(),
			}))
		};
		let html = |value: &Json| match value["html"].as_str() {
			Some(html) if !html.trim().is_empty() => {
				let text = html
					.replace("<p>", "")
					.replace("</p>", "\n")
					.replace("&lt;", "<")
					.replace("&gt;", ">")
					.replace("&amp;", "&");
				Ok(json!({ "text": text.trim(), "html": html }))
			}
			_ => Err(Refused::BAD),
		};
		for (field, value) in fields.as_object().ok_or(Refused::BAD)? {
			event[field] = match field.as_str() {
				"start" | "end" => time(value)?,
				"name" | "description" => html(value)?,
				"currency" | "online_event" | "venue_id" => value.clone(),
				_ => return Err(Refused::BAD),
			};
		}
		if event["online_event"] == true && !event["venue_id"].is_null() {
			return Err(Refused(400, "VENUE_AND_ONLINE"));
		}
		if event["end"]["utc"].as_str() < event["start"]["utc"].as_str() {
			return Err(Refused(400, "DATE_CONFLICT"));
		}
		event["waypoint"] = json!(self.waypoint);
		Ok(())
	}

	/// Publish, unpublish or cancel, none of which may be done twice.
	fn turn(&mut self, id: &str, act: &str) -> Answer {
		let is_sold = self.orders.iter().any(|order| order["event_id"] == *id);
		let has_class =
			self.classes.iter().any(|class| class["event_id"] == *id);
		let event = Self::find(&mut self.events, id)?;
		let status = event["status"].as_str().unwrap().to_string();
		let (status, done) = match (act, status.as_str()) {
			("publish", "draft")
				if !has_class || event["description"].is_null() =>
			{
				return Err(Refused::BAD);
			}
			("publish", "draft") => ("live", "published"),
			("publish", _) => {
				return Err(Refused(400, "ALREADY_PUBLISHED_OR_DELETED"));
			}
			("unpublish", "draft" | "canceled") => {
				return Err(Refused(400, "NOT_PUBLISHED"));
			}
			// by [Unpublish an Event](https://www.eventbrite.com/platform/api#/reference/event/unpublish/unpublish-an-event),
			// a paid one over and paid out may be, orders and all
			("unpublish", "completed") => ("draft", "unpublished"),
			("unpublish", _) if is_sold => {
				return Err(Refused(400, "CANNOT_UNPUBLISH"));
			}
			("unpublish", _) => ("draft", "unpublished"),
			("cancel", "canceled") => {
				return Err(Refused(400, "ALREADY_CANCELED"));
			}
			("cancel", _) if is_sold => {
				return Err(Refused(400, "CANNOT_CANCEL"));
			}
			("cancel", _) => ("canceled", "canceled"),
			_ => return Err(Refused::MISSING),
		};
		event["status"] = json!(status);
		Ok(json!({ done: true }))
	}
}

impl MockEventbrite {
	fn office(&self) -> MutexGuard<'_, MockBoxOffice> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By [a staff member's sample](https://groups.google.com/g/eventbrite-api/c/uZH3MbHuvIk),
	/// the blueprint having none.
	fn delivery() -> Request {
		Request::post("https://example.com/changes/hook/eventbrite")
			.with_header_raw("content-type", "application/json")
			.with_body(
				json!({
					"api_url": "https://www.eventbriteapi.com/v3/orders/1/",
					"config": {
						"action": "order.placed",
						"endpoint_url":
							"https://example.com/changes/hook/eventbrite",
						"user_id": ORGANIZATION.to_string(),
						"webhook_id": "1",
					},
				})
				.to_string(),
			)
	}
}

impl Default for MockEventbrite {
	fn default() -> Self {
		let mut office = MockBoxOffice {
			events: EVENTS
				.chain([NEXT_DOOR])
				.map(MockBoxOffice::event)
				.collect(),
			classes: MockBoxOffice::classes(),
			venues: vec![json!({
				"id": "3001",
				"name": "Sample Hall",
				"address": {
					"address_1": "1 Example Street",
					"city": "Sampleton",
					"country": "AU",
					"localized_address_display":
						"1 Example Street, Sampleton",
				},
			})],
			orders: Vec::new(),
			attendees: Vec::new(),
			webhooks: Vec::new(),
			made: 5000,
			waypoint: 0,
		};
		for id in ORDERS {
			office.sell(id, FAIR, id * 2);
		}
		office.sell(BEGUN, FAIR, 29);
		office.sell(ELSEWHERE, 1006, 31);
		office.sell(OLD, OVER, 500);
		office.sell(NEIGHBORS, NEXT_DOOR, 33);
		Self(Arc::new(Mutex::new(office)))
	}
}

impl VendorMock for MockEventbrite {
	fn install(&self, app: &mut App) { app.add_plugins(EventbritePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			if parts.headers.first_raw("authorization")
				!= Some(&format!("Bearer {TOKEN}"))
			{
				return Refused(400, "INVALID_AUTH").respond().xok();
			}
			// every address here ends with one, and another is sent on to it
			if !parts.url().has_trailing_slash() {
				return Refused(301, "PERMANENTLY_MOVED").respond().xok();
			}
			let path =
				parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
			let ["v3", path @ ..] = path.as_slice() else {
				return Refused::MISSING.respond().xok();
			};
			let mut office = this.office();
			let answer = match (parts.method().as_str(), path) {
				("GET", path) => {
					return match office.read(path, &parts) {
						Ok(answer) => Response::with_json(&answer),
						Err(refused) => refused.respond().xok(),
					};
				}
				("DELETE", ["webhooks", id]) => {
					office.webhooks.retain(|held| held["id"] != *id);
					Ok(json!({ "success": true }))
				}
				_ => serde_json::from_slice::<Json>(&body)
					.map_err(|_| Refused(400, "INVALID_BODY"))
					.and_then(|body| office.act(path, body)),
			};
			let waypoint = office.waypoint.to_string();
			match answer {
				Ok(answer) => Response::with_json(&answer)?
					.with_header(EventbriteClient::WAYPOINT, &waypoint)
					.xok(),
				Err(refused) => refused.respond().xok(),
			}
		})
	}

	/// By [its errors](https://www.eventbrite.com/platform/api#/introduction/errors/common-errors).
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Refused(400, "INVALID_AUTH"),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				Refused(403, "NOT_AUTHORIZED")
			}
			MockRefusal::NotFound => Refused::MISSING,
			MockRefusal::Unavailable => Refused(500, "INTERNAL_ERROR"),
			MockRefusal::QuotaSpent => Refused(429, "HIT_RATE_LIMIT"),
			MockRefusal::CursorExpired
				if request.get_param("continuation").is_some() =>
			{
				Refused(400, "BAD_CONTINUATION_TOKEN")
			}
			// the one limit is of an hour, and says no time to wait
			MockRefusal::CursorExpired | MockRefusal::Throttled { .. } => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut office = self.office();
		let now = MockBoxOffice::ago(0);
		match event {
			MockEvent::Arrives { .. } => office.sell_now(),
			MockEvent::Changes { resource } => {
				let records = match resource.as_str() {
					"orders" => &mut office.orders,
					_ => &mut office.attendees,
				};
				records[0]["changed"] = now;
			}
			MockEvent::Vanishes { .. } => {
				let held = &mut office.attendees[0];
				held["cancelled"] = json!(true);
				held["changed"] = now;
			}
		}
	}
}

mod test {
	use super::*;

	/// The organization's account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<EventbriteAccount bx:ref="host" name="host" secret="eventbrite"/>
			<Eventbrite account=$entity:host tenant="Pottery" {product}/>"#
		)
	}

	fn transport(mock: &MockEventbrite) -> MockTransport {
		MockTransport::new(mock.clone()).with_secret("eventbrite", TOKEN)
	}

	fn event(id: u64) -> TicketedEventId {
		TicketedEventId::parse(&id.to_string()).unwrap()
	}
	fn session(id: u64) -> EventSessionId {
		EventSessionId::parse(&id.to_string()).unwrap()
	}
	fn order(id: u64) -> OrderId { OrderId::parse(&id.to_string()).unwrap() }
	fn attendee(id: u64) -> AttendeeId {
		AttendeeId::parse(&format!("{FAIR}:{id}")).unwrap()
	}
	fn kind(id: u64) -> TicketTypeId {
		TicketTypeId::parse(&id.to_string()).unwrap()
	}

	fn aud(amount: &str) -> Money {
		Money::parse(&format!("{amount} AUD")).unwrap()
	}

	fn buyer() -> Buyer {
		Buyer {
			contact: None,
			name: Some("Ada Sample".into()),
			email: Some("ada@example.com".into()),
		}
	}

	fn time(record: &Json, field: &str) -> Timestamp {
		Timestamp::parse_rfc3339(record[field].as_str().unwrap()).unwrap()
	}

	/// An event as [`MockBoxOffice::event`] has it.
	fn known(
		id: u64,
		state: TicketedEventState,
		place: EventPlace,
	) -> TicketedEvent {
		let year = if id == OVER { 2020 } else { 2040 };
		let time = |hour: u64| {
			ZonedTime::from_local(
				&format!("{year}-03-{:02}T1{hour}:00:00", id - 1000),
				TimeZoneId::parse("Australia/Sydney").unwrap(),
			)
			.unwrap()
		};
		TicketedEvent {
			id: event(id),
			name: format!("Pottery fair {id}").into(),
			url: Url::parse(format!("https://www.eventbrite.com/e/{id}"))
				.unwrap()
				.xsome(),
			state,
			place,
			sessions: vec![EventSession {
				id: session(id),
				span: TimeSpan::new(time(2), time(4)).unwrap(),
			}],
		}
	}

	/// Every ticket of the fair, by its order's.
	fn tickets() -> Vec<AttendeeId> {
		[10, 11, 12, 20, 30, 40, 50, 60, 61, 70, 80]
			.map(attendee)
			.to_vec()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tickets() {
		let mock = MockEventbrite::default();
		let hall = EventPlace::Venue {
			name: "Sample Hall".into(),
			address: Some("1 Example Street, Sampleton".into()),
		};
		let sold = |id, name: &str, price, quantity| TicketType {
			id: kind(id),
			name: name.into(),
			price,
			quantity,
		};
		let held = |id: u64| TicketAttendee {
			id: attendee(id),
			order: Some(order(id / 10)),
			event: event(FAIR),
			session: session(FAIR),
			ticket_type: Some(kind(501)),
			ticket_type_name: "Adult".into(),
			name: (id != 40).then(|| "Bo Sample".into()),
			state: match id {
				20 => TicketState::Canceled,
				_ => TicketState::Valid,
			},
			checked_in: id == 30,
		};
		let placed = time(&mock.office().orders[0], "created");
		let ids = TicketingMockIds {
			events: EVENTS.map(event).collect(),
			known: vec![
				known(FAIR, TicketedEventState::Published, hall.clone()),
				known(DRAFT, TicketedEventState::Draft, EventPlace::Online),
				known(
					UNPLACED,
					TicketedEventState::Published,
					EventPlace::Unstated,
				),
				known(CANCELED, TicketedEventState::Canceled, hall.clone()),
				known(OVER, TicketedEventState::Published, hall),
			],
			event: event(FAIR),
			ticket_types: vec![
				sold(501, "Adult", TicketPrice::Fixed(aud("37.50")), Some(60)),
				sold(502, "Child", TicketPrice::Free, Some(60)),
				sold(503, "Supporter", TicketPrice::Chosen, None),
				sold(
					504,
					"Tea towel",
					TicketPrice::Fixed(aud("15.00")),
					Some(60),
				),
				sold(505, "Front row", TicketPrice::Free, Some(60)),
			],
			// the fifth is pending
			orders: ORDERS.filter(|id| *id != 5).map(order).collect(),
			order: TicketOrder {
				id: order(1),
				event: event(FAIR),
				buyer: buyer(),
				total: aud("39.99"),
				placed,
			},
			unfinished: Some(order(BEGUN)),
			attendees: tickets(),
			holders: [30, 20, 40].map(held).to_vec(),
			attendance: (session(FAIR), Attendance {
				expected: 8,
				arrived: 1,
			}),
		};
		// one whose purchase is not finished has no ticket yet
		mock.office()
			.attendees
			.retain(|held| held["order_id"] != "5");
		let ids = TicketingMockIds {
			attendees: ids
				.attendees
				.into_iter()
				.filter(|held| *held != attendee(50))
				.collect(),
			attendance: (session(FAIR), Attendance {
				expected: 7,
				arrived: 1,
			}),
			..ids
		};
		transport(&mock)
			.run(&scene(r#"verbs=["ticketing"]"#), async move |scene| {
				let tickets = scene.handle::<TicketingClient>().await?;
				TicketingClient::run(tickets, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_orders() {
		let mock = MockEventbrite::default();
		let first = mock.office().orders[0].clone();
		let line = |name: &str, quantity: &str| OrderLine {
			name: name.into(),
			variant: None,
			quantity: Decimal::parse(quantity).unwrap(),
		};
		let state =
			|id, status, payment: OrderPayment| (order(id), status, payment);
		let ids = OrderMockIds {
			orders: ORDERS.chain([BEGUN, ELSEWHERE]).map(order).collect(),
			order: Order {
				id: order(1),
				number: "1".into(),
				created: time(&first, "created"),
				changed: time(&first, "changed"),
				status: OrderStatus::Completed,
				payment: OrderPayment::Paid,
				total: aud("39.99"),
				buyer: buyer(),
				is_test: false,
				lines: vec![line("Adult", "2"), line("Child", "1")],
			},
			states: vec![
				state(2, OrderStatus::Canceled, OrderPayment::Paid),
				state(5, OrderStatus::Open, OrderPayment::Pending),
				state(6, OrderStatus::Completed, OrderPayment::PartlyRefunded),
				state(7, OrderStatus::Canceled, OrderPayment::Refunded),
				state(BEGUN, OrderStatus::Unplaced, OrderPayment::Unpaid),
			],
			long: None,
			old: Some(order(OLD)),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["orders"]"#), async move |scene| {
				let orders = scene.handle::<Orders>().await?;
				Orders::run(orders, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for resource in ["attendees", "orders"] {
			transport(&MockEventbrite::default())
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

	/// One webhook is held however often it is asked for, a delivery wakes and
	/// is believed about nothing, and another's webhook is let be.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockEventbrite::default();
		mock.office().webhooks.push(json!({
			"id": "1",
			"endpoint_url": "https://other.example.com/hook",
			"actions": ["order.placed"],
		}));
		transport(&mock)
			.run(&scene(r#"watch=["orders"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				hook.register(base.clone()).await?;
				hook.hook
					.register(hook.url(base.clone()), hook.minted.clone())
					.await?;
				let held = mock.office().webhooks.clone();
				held.len().xpect_eq(2);
				held[1]["actions"].as_array().unwrap().len().xpect_eq(6);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockEventbrite::delivery(),
						old: None,
					})
					.await?;
				hook.hook.unregister(hook.url(base)).await?;
				let held = mock.office().webhooks.clone();
				held.len().xpect_eq(1);
				held[0]["id"].xpect_eq(json!("1"));
				OK
			})
			.await
			.unwrap();
	}

	/// What the same person may read of another organization is no part of
	/// this one's.
	#[beet::test]
	async fn keeps_to_its_organization() {
		transport(&MockEventbrite::default())
			.run(
				&scene(r#"verbs=["ticketing", "orders"]"#),
				async move |scene| {
					let tickets = scene.handle::<TicketingClient>().await?;
					tickets.event(event(NEXT_DOOR)).await?.xpect_none();
					tickets.order(order(NEIGHBORS)).await?.xpect_none();
					let theirs = format!("{NEXT_DOOR}:{}", NEIGHBORS * 10);
					tickets
						.attendee(AttendeeId::parse(&theirs)?)
						.await?
						.xpect_none();
					tickets
						.ticket_types(event(NEXT_DOOR))
						.await
						.unwrap_err()
						.xmap(|err| EventbriteClient::refusal(&err))
						.xpect_eq(Some(ApiFailureKind::NotFound));
					scene
						.handle::<Orders>()
						.await?
						.get(order(NEIGHBORS))
						.await?
						.xpect_none();
					OK
				},
			)
			.await
			.unwrap();
	}

	fn receipts() -> CallReceipts {
		CallReceipts::new(
			TableStore::new(InMemoryTableStore::new()),
			Eventbrite::ID,
			"host",
		)
	}

	fn workshop(name: &str) -> EventbriteNewEvent {
		EventbriteNewEvent {
			name: name.into(),
			times: EventbriteTimes {
				start: "2041-07-01T18:30:00".into(),
				end: "2041-07-01T21:00:00".into(),
				zone: TimeZoneId::parse("Australia/Sydney").unwrap(),
			},
			currency: Currency::parse("AUD").unwrap(),
			place: Some(EventbritePlace::Venue(EventbriteVenue {
				name: "The Kiln".into(),
				street: Some("2 Example Street".into()),
				..default()
			})),
			description: Some("Bring an apron.".into()),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn makes_an_event_once() {
		let mock = MockEventbrite::default();
		transport(&mock)
			.run(&scene(r#"verbs=["eventbrite"]"#), async move |scene| {
				let maker = scene
					.own::<EventbriteClient>()
					.await?
					.with_receipts(receipts());
				let checks = ContractChecks::new(&scene.mock);
				let count = |records: &[Json], is: &dyn Fn(&Json) -> bool| {
					let count = records.iter().filter(|held| is(held)).count();
					Box::pin(async move { count.xok() }) as Reply<usize>
				};
				checks
					.act(
						"create event",
						false,
						|act, token| {
							maker.create_event(
								workshop(&format!("Workshop {act}")),
								token,
							)
						},
						|act| {
							let name = format!("Workshop {act}");
							count(&mock.office().events, &|held| {
								held["name"]["text"] == name.as_str()
							})
						},
					)
					.await?;
				checks
					.act(
						"create ticket type",
						false,
						|act, token| {
							maker.create_ticket_type(
								event(DRAFT),
								EventbriteNewTicketType {
									name: format!("Seat {act}").into(),
									price: TicketPrice::Fixed(aud("45.00")),
									quantity: Some(12),
								},
								token,
							)
						},
						|act| {
							let name = format!("Seat {act}");
							count(&mock.office().classes, &|held| {
								held["name"] == name.as_str()
							})
						},
					)
					.await?;
				// the venue they are all at is one
				mock.office().venues.len().xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// An event from its first draft to its cancellation, each step seen by the
	/// next though nobody else would see it yet.
	#[beet::test(timeout_ms = 30_000)]
	async fn takes_an_event_to_the_public() {
		let mock = MockEventbrite::default();
		transport(&mock)
			.run(&scene(r#"verbs=["eventbrite"]"#), async move |scene| {
				let client = scene.own::<EventbriteClient>().await?;
				let maker = client.clone().with_receipts(receipts());
				let kind = |err: BevyError| EventbriteClient::refusal(&err);
				// 1. a draft
				let made = maker
					.create_event(workshop("Mugs & <bowls>"), CallToken::mint())
					.await?;
				made.name.xpect_eq("Mugs & <bowls>");
				made.state.xpect_eq(TicketedEventState::Draft);
				made.sessions[0]
					.span
					.start
					.format_rfc3339()?
					.xpect_eq("2041-07-01T18:30:00+10:00");
				made.place.xpect_eq(EventPlace::Venue {
					name: "The Kiln".into(),
					address: Some("2 Example Street".into()),
				});
				let id = made.id;
				// 2. with nothing to sell it is refused
				client
					.publish(id.clone())
					.await
					.unwrap_err()
					.xmap(kind)
					.xpect_eq(Some(ApiFailureKind::Invalid));
				let new = EventbriteNewTicketType {
					name: "Pay what you like".into(),
					price: TicketPrice::Chosen,
					quantity: None,
				};
				maker
					.create_ticket_type(id.clone(), new, CallToken::mint())
					.await?
					.price
					.xpect_eq(TicketPrice::Chosen);
				// 3. to the public and back, each asked for twice
				for _ in 0..2 {
					let shown = client.publish(id.clone()).await?;
					shown.state.xpect_eq(TicketedEventState::Published);
				}
				for _ in 0..2 {
					let hidden = client.unpublish(id.clone()).await?;
					hidden.state.xpect_eq(TicketedEventState::Draft);
				}
				// 4. moved online, the rest as it was
				let changed = client
					.update_event(id.clone(), EventbriteEventChange {
						place: Some(EventbritePlace::Online),
						..default()
					})
					.await?;
				changed.place.xpect_eq(EventPlace::Online);
				changed.name.xpect_eq("Mugs & <bowls>");
				let renamed = client
					.update_event(event(FAIR), EventbriteEventChange {
						name: Some("Pottery market".into()),
						..default()
					})
					.await?;
				renamed.name.xpect_eq("Pottery market");
				matches!(renamed.place, EventPlace::Venue { .. }).xpect_true();
				// 5. called off, which one with orders is not
				for _ in 0..2 {
					let ended = client.cancel(id.clone()).await?;
					ended.state.xpect_eq(TicketedEventState::Canceled);
				}
				client
					.cancel(event(FAIR))
					.await
					.unwrap_err()
					.xmap(kind)
					.xpect_eq(Some(ApiFailureKind::Conflict));
				// one paid and paid out is taken back with its orders
				client
					.unpublish(event(OVER))
					.await?
					.state
					.xpect_eq(TicketedEventState::Draft);
				// 6. and none of it to the neighbor's
				client
					.cancel(event(NEXT_DOOR))
					.await
					.unwrap_err()
					.xmap(kind)
					.xpect_eq(Some(ApiFailureKind::NotFound));
				OK
			})
			.await
			.unwrap();
	}
}
