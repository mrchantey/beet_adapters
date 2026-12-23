//! [`MockSquare`], one seller of two locations, and the suites run over it.
//!
//! Written from the objects, requests and examples of
//! [Square's reference](https://developer.squareup.com/reference/square).
mod people;
mod shop;
mod suites;

use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
const SELLER: &str = "DM7VKY8Q63GNP";
/// The location the tag names, and the seller's other.
const HERE: &str = "L88917AVBK2S5";
const ELSEWHERE: &str = "PAA1RJZZKXBFG";
const ZONE: &str = "America/New_York";
const HOOK_URL: &str = "https://example.com/changes/hook/square";
/// The key of the subscription made by hand.
const HOOK_KEY: &str = "mock-square-signature-key";
/// How many a page holds, fewer than are asked for as Square says may be.
const MOST: usize = 3;

/// A clone is the same seller.
#[derive(Clone, Default)]
struct MockSquare(Arc<Mutex<MockSeller>>);

/// What the seller has, each as Square answers it.
struct MockSeller {
	/// Items, their variations within them.
	items: Vec<Json>,
	/// What is in stock of each variation, here.
	counts: HashMap<String, String>,
	orders: Vec<Json>,
	payments: Vec<Json>,
	refunds: Vec<Json>,
	/// The order each link was made from.
	links: Vec<Json>,
	customers: Vec<Json>,
	/// Of each customer, by its key.
	attributes: HashMap<String, serde_json::Map<String, Json>>,
	bookings: Vec<Json>,
	members: Vec<Json>,
	shifts: Vec<Json>,
	timecards: Vec<Json>,
	/// The shifts of each publishing.
	published: Vec<Vec<String>>,
	/// Whether events are kept.
	is_keeping: bool,
	events: Vec<Json>,
	subscriptions: Vec<Json>,
	/// Each idempotency key, what it came with and its answer.
	keys: HashMap<String, (String, Json)>,
	/// How many ids have been made.
	made: usize,
}

/// What a refused request answers.
struct Refused(u16, Json);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	/// By [Handling errors](https://developer.squareup.com/docs/build-basics/general-considerations/handling-errors).
	fn new(status: u16, category: &str, code: &str, detail: &str) -> Self {
		Self(
			status,
			json!({ "errors": [{
				"category": category,
				"code": code,
				"detail": detail,
			}]}),
		)
	}

	fn request(code: &str, detail: &str) -> Self {
		Self::new(400, "INVALID_REQUEST_ERROR", code, detail)
	}

	fn missing(id: &str) -> Self {
		Self::new(
			404,
			"INVALID_REQUEST_ERROR",
			"NOT_FOUND",
			&format!("Resource with id `{id}` not found."),
		)
	}

	fn response(self) -> Response {
		Response::from_status_body(
			StatusCode::new(self.0),
			self.1.to_string(),
			MediaType::Json,
		)
	}
}

/// What is asked, a parameter being as a field of a body.
struct Ask {
	path: String,
	body: Json,
}

impl Ask {
	/// The body without what differs between the pages of one query.
	fn query(&self) -> String {
		let mut body = self.body.clone();
		if let Some(body) = body.as_object_mut() {
			body.remove("cursor");
		}
		format!("{} {body}", self.path)
	}

	fn number(&self, field: &str) -> Option<i64> {
		let value = &self.body[field];
		value.as_i64().or_else(|| value.as_str()?.parse().ok())
	}

	/// A page of `items` under `name`, a cursor being good for the query it was
	/// given for alone.
	fn page(&self, name: &str, items: Vec<Json>, most: i64) -> Answer {
		let limit = self.number("limit").unwrap_or(most);
		if !(1..=most).contains(&limit) {
			return Err(Refused::request(
				"VALUE_TOO_HIGH",
				&format!("limit must be at most {most}"),
			));
		}
		let query = digest_ext::stable_u64(self.query().as_bytes());
		let first = match self.body["cursor"].as_str() {
			None => 0,
			Some(cursor) => cursor
				.strip_prefix(&format!("{query:x}."))
				.and_then(|first| first.parse::<usize>().ok())
				.ok_or_else(|| {
					Refused::request("INVALID_CURSOR", "Invalid cursor.")
				})?,
		};
		let size = MOST.min(limit as usize);
		let next = first + size;
		let more = next < items.len();
		let items = items.into_iter().skip(first).take(size);
		let mut answer = serde_json::Map::new();
		let items = items.collect::<Vec<_>>();
		// one of nothing says nothing
		if !items.is_empty() {
			answer.insert(name.into(), items.into());
		}
		if more {
			answer.insert("cursor".into(), format!("{query:x}.{next}").into());
		}
		Json::Object(answer).xok()
	}
}

fn text<'a>(item: &'a Json, field: &str) -> &'a str {
	item[field].as_str().unwrap_or_default()
}

fn time(item: &Json) -> i64 {
	item.as_str()
		.and_then(Timestamp::parse_rfc3339)
		.map(|time| time.millis())
		.unwrap_or_default()
}

/// So many seconds from now.
fn after(secs: i64) -> String {
	Timestamp::from_secs(Timestamp::now().secs() + secs).format_iso8601()
}

fn money(amount: i64) -> Json { json!({ "amount": amount, "currency": "USD" }) }

fn usd(amount: i64) -> Money {
	Money::from_minor_units(amount, Currency::parse("USD").unwrap())
}

fn zone() -> TimeZoneId { TimeZoneId::parse(ZONE).unwrap() }

/// Whether `value` is within a filter of `start_at` and `end_at`, both told
/// inclusively.
fn is_within(range: &Json, value: &Json) -> bool {
	let value = time(value);
	(range["start_at"].is_null() || value >= time(&range["start_at"]))
		&& (range["end_at"].is_null() || value <= time(&range["end_at"]))
}

/// Whether `value` is among a filter's, or there is no filter.
fn is_among(filter: &Json, value: &Json) -> bool {
	match filter.as_array() {
		Some(values) if !values.is_empty() => values.contains(value),
		_ => true,
	}
}

impl Default for MockSeller {
	fn default() -> Self {
		let mut seller = Self {
			items: Vec::new(),
			counts: default(),
			orders: Vec::new(),
			payments: Vec::new(),
			refunds: Vec::new(),
			links: Vec::new(),
			customers: Vec::new(),
			attributes: default(),
			bookings: Vec::new(),
			members: Vec::new(),
			shifts: Vec::new(),
			timecards: Vec::new(),
			published: Vec::new(),
			is_keeping: false,
			events: Vec::new(),
			subscriptions: vec![json!({
				"id": "wbhk_byhand",
				"name": "By hand",
				"enabled": true,
				"notification_url": HOOK_URL,
				"signature_key": HOOK_KEY,
			})],
			keys: default(),
			made: 0,
		};
		seller.stock();
		seller.sell();
		seller.employ();
		seller.meet();
		seller
	}
}

impl MockSeller {
	fn id(&mut self, kind: &str) -> String {
		self.made += 1;
		format!("MOCK{kind}{}", self.made)
	}

	/// Keep an event, as one that is searched for later.
	fn tell(&mut self, kind: &str, id: &str, object: Json) -> Json {
		let event_id = self.id("EVENT").to_lowercase();
		let now = Timestamp::now().format_iso8601();
		let is_deleted = kind.ends_with(".deleted");
		let mut data = json!({ "type": kind.split('.').next(), "id": id });
		if is_deleted {
			data["deleted"] = true.into();
		}
		if !object.is_null() {
			data["object"] = object;
		}
		let event = json!({
			"merchant_id": SELLER,
			"type": kind,
			"event_id": event_id,
			// as the reference's example of a search has it
			"created_at": format!(
				"{} {} +0000 UTC",
				&now[..10],
				&now[11..now.len() - 1]
			),
			"data": data,
		});
		if self.is_keeping {
			self.events.push(event.clone());
		}
		event
	}

	/// Do `act` once for each idempotency key.
	fn once(
		&mut self,
		ask: &Ask,
		most: usize,
		act: impl FnOnce(&mut Self, &Json) -> Answer,
	) -> Answer {
		let key = text(&ask.body, "idempotency_key").to_string();
		if key.is_empty() || key.len() > most {
			return Err(Refused::request(
				"INVALID_VALUE",
				"idempotency_key must be of 1 to so many characters",
			));
		}
		let asked = ask.query();
		match self.keys.get(&key) {
			Some((held, answer)) if *held == asked => {
				return answer.clone().xok();
			}
			Some(_) => {
				return Err(Refused::request(
					"IDEMPOTENCY_KEY_REUSED",
					"The idempotency key can only be retried with the same \
					 request data.",
				));
			}
			None => {}
		}
		let answer = act(self, &ask.body)?;
		self.keys.insert(key, (asked, answer.clone()));
		answer.xok()
	}

	fn found<'a>(
		items: &'a [Json],
		id: &str,
	) -> std::result::Result<&'a Json, Refused> {
		items
			.iter()
			.find(|item| text(item, "id") == id)
			.ok_or_else(|| Refused::missing(id))
	}

	fn found_mut<'a>(
		items: &'a mut [Json],
		id: &str,
	) -> std::result::Result<&'a mut Json, Refused> {
		items
			.iter_mut()
			.find(|item| text(item, "id") == id)
			.ok_or_else(|| Refused::missing(id))
	}

	/// Refuse a change of an item that moved on since `version`.
	fn check_version(
		held: &Json,
		version: &Json,
	) -> std::result::Result<(), Refused> {
		match version.is_null() || held["version"] == *version {
			true => Ok(()),
			false => Err(Refused::new(
				409,
				"INVALID_REQUEST_ERROR",
				"VERSION_MISMATCH",
				"Object version does not match latest database version.",
			)),
		}
	}

	fn answer(&mut self, method: &str, ask: &Ask) -> Answer {
		let path = ask
			.path
			.split('/')
			.filter(|part| !part.is_empty())
			.collect::<Vec<_>>();
		let ["v2", path @ ..] = path.as_slice() else {
			return Err(Refused::missing(&ask.path));
		};
		match path {
			["merchants", "me"] => json!({ "merchant": {
				"id": SELLER,
				"business_name": "Fern & Thistle",
				"country": "US",
				"main_location_id": HERE,
				"status": "ACTIVE",
			}})
			.xok(),
			["locations", HERE] => json!({ "location": {
				"id": HERE,
				"name": "Harbor Street",
				"timezone": ZONE,
				"currency": "USD",
				"status": "ACTIVE",
			}})
			.xok(),
			["events", ..] | ["webhooks", ..] => {
				self.answer_events(method, path, ask)
			}
			["catalog", ..]
			| ["inventory", ..]
			| ["orders", ..]
			| ["payments", ..]
			| ["refunds", ..]
			| ["online-checkout", ..] => self.answer_shop(method, path, ask),
			_ => self.answer_people(method, path, ask),
		}
	}

	fn answer_events(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		match (method, path) {
			("PUT", ["events", "enable"]) => {
				self.is_keeping = true;
				json!({}).xok()
			}
			("POST", ["events"]) => {
				let filter = &ask.body["query"]["filter"];
				let events = self
					.events
					.iter()
					.filter(|event| {
						let created = crate::types::WireTime::parse(text(
							event,
							"created_at",
						))
						.unwrap()
						.format_iso8601();
						is_among(&filter["event_types"], &event["type"])
							&& is_among(
								&filter["merchant_ids"],
								&event["merchant_id"],
							) && is_within(&filter["created_at"], &json!(created))
					})
					.cloned()
					.collect();
				ask.page("events", events, 100)
			}
			("GET", ["webhooks", "subscriptions"]) => {
				let held = self.subscriptions.clone();
				ask.page("subscriptions", held, 100)
			}
			("POST", ["webhooks", "subscriptions"]) => {
				self.once(ask, 45, |seller, body| {
					let mut made = body["subscription"].clone();
					made["id"] = json!(seller.id("wbhk_"));
					made["signature_key"] = json!(seller.id("KEY"));
					seller.subscriptions.push(made.clone());
					json!({ "subscription": made }).xok()
				})
			}
			("DELETE", ["webhooks", "subscriptions", id]) => {
				Self::found(&self.subscriptions, id)?;
				self.subscriptions.retain(|held| text(held, "id") != *id);
				json!({}).xok()
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}
}

impl MockSquare {
	fn seller(&self) -> MutexGuard<'_, MockSeller> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// `event` as Square posts it, signed by
	/// [its rule](https://developer.squareup.com/docs/webhooks/step3validate).
	fn delivery(event: &Json, key: &str) -> Request {
		let body = event.to_string();
		let signed = format!("{HOOK_URL}{body}");
		let mac = HmacSha256::sign(key.as_bytes(), signed.as_bytes());
		Request::post(HOOK_URL)
			.with_header_raw(
				"x-square-hmacsha256-signature",
				&BASE64_STANDARD.encode(mac),
			)
			.with_body(body)
	}
}

impl VendorMock for MockSquare {
	fn install(&self, app: &mut App) { app.add_plugins(SquarePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. as this version of the API is asked
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			parts
				.headers
				.first_raw("square-version")
				.xpect_eq(Some("2026-12-16"));
			let mut asked = match body.is_empty() {
				true => json!({}),
				false => serde_json::from_slice::<Json>(&body)?,
			};
			let params = parts.url().params();
			for entry in params.iter() {
				asked[entry.key.as_str()] = json!(params.get(&entry.key));
			}
			// 2. and answered
			let ask = Ask {
				path: parts
					.url()
					.path()
					.iter()
					.map(|part| part.as_str())
					.collect::<Vec<_>>()
					.join("/"),
				body: asked,
			};
			let method = parts.method().as_str().to_string();
			match this.seller().answer(&method, &ask) {
				Ok(answer) => Response::with_json(&answer),
				Err(refused) => refused.response().xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		const SIGN_IN: &str = "AUTHENTICATION_ERROR";
		match refusal {
			MockRefusal::LapsedToken => Refused::new(
				401,
				SIGN_IN,
				"UNAUTHORIZED",
				"This request could not be authorized.",
			),
			MockRefusal::RefusedScope => Refused::new(
				403,
				SIGN_IN,
				"INSUFFICIENT_SCOPES",
				"The merchant has not given your application sufficient \
				 permissions to do that.",
			),
			MockRefusal::Forbidden => Refused::new(
				403,
				SIGN_IN,
				"FORBIDDEN",
				"The merchant subscription does not support this operation.",
			),
			// which says no time
			MockRefusal::Throttled { .. } => Refused::new(
				429,
				"RATE_LIMIT_ERROR",
				"RATE_LIMITED",
				"Your application has reached the rate limit.",
			),
			MockRefusal::QuotaSpent => return None,
			MockRefusal::NotFound => Refused::missing("ITEM"),
			MockRefusal::CursorExpired => return None,
			MockRefusal::Unavailable => Refused::new(
				503,
				"API_ERROR",
				"SERVICE_UNAVAILABLE",
				"The service is unavailable.",
			),
		}
		.response()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut seller = self.seller();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"catalog" => seller.offer(),
				"orders" => {
					seller.order();
				}
				"payments" => {
					seller.pay();
				}
				"contacts" => seller.meet_another(),
				"bookings" => seller.meet_again(),
				"shifts" => seller.plan(),
				"timesheets" => seller.work(),
				_ => {}
			},
			MockEvent::Changes { .. } => seller.change_order(),
			MockEvent::Vanishes { .. } => {}
		}
	}
}
