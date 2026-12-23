//! [`MockPayPal`], an account at PayPal, and the suites run over it.
//!
//! Written from the schemas and examples PayPal publishes, ie its
//! [payments](https://developer.paypal.com/api/payments/v2/schema.json),
//! [orders](https://developer.paypal.com/api/orders/v2/schema.json) and
//! [webhooks](https://developer.paypal.com/api/webhooks/v1/schema.json).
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

const DAY: i64 = 24 * 60 * 60;
/// What the mock signs a delivery with, where PayPal has a certificate.
const SIGNS_WITH: &str = "mock-paypal-certificate";
/// What the app's token may do, as the token endpoint lists it.
const SCOPE: &str = "openid \
	https://uri.paypal.com/services/payments/payment/authcapture \
	https://uri.paypal.com/services/payments/refund \
	https://uri.paypal.com/services/applications/webhooks \
	https://uri.paypal.com/services/checkout/payment-resources \
	https://uri.paypal.com/services/reporting/search/read";

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockPayPal(Arc<Mutex<MockBooks>>);

/// What the account holds, the oldest first.
struct MockBooks {
	/// Each as `GET /v2/checkout/orders/{id}` answers it.
	orders: Vec<Json>,
	/// A capture made without an order, by an older integration.
	lone: Json,
	events: Vec<Json>,
	webhooks: Vec<Json>,
	/// The body each link was made from.
	links: Vec<Json>,
	/// Each `PayPal-Request-Id`, the path it came to and its answer.
	keys: HashMap<String, (String, Json)>,
	/// How many ids have been made.
	made: usize,
}

/// What a refused request answers.
struct Refused(u16, Json);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	/// By [Responses](https://developer.paypal.com/api/rest/responses/).
	fn new(status: u16, name: &str, message: &str) -> Self {
		Self(
			status,
			json!({
				"name": name,
				"debug_id": "b1d1f06c7246c",
				"message": message,
			}),
		)
	}

	fn issue(status: u16, name: &str, issue: &str, description: &str) -> Self {
		let mut refused = Self::new(
			status,
			name,
			"The requested action could not be performed, semantically \
			 incorrect, or failed business validation.",
		);
		refused.1["details"] =
			json!([{ "issue": issue, "description": description }]);
		refused
	}

	fn missing() -> Self {
		Self::new(
			404,
			"RESOURCE_NOT_FOUND",
			"The specified resource does not exist.",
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

fn now() -> i64 { Timestamp::now().secs() }

fn time(secs: i64) -> String {
	Timestamp::from_secs(secs).format_iso8601_secs()
}

/// Dollars, by cents.
fn usd(cents: i64) -> Money {
	Money::from_minor_units(cents, Currency::parse("USD").unwrap())
}

fn amount(cents: i64) -> Json {
	json!({ "currency_code": "USD", "value": usd(cents).to_decimal() })
}

fn cents(amount: &Json) -> i64 {
	Money::parse(&format!(
		"{} {}",
		amount["value"].as_str().unwrap(),
		amount["currency_code"].as_str().unwrap()
	))
	.unwrap()
	.minor_units()
}

fn link(rel: &str, method: &str, path: &str) -> Json {
	json!({
		"href": format!("https://api-m.sandbox.paypal.com/{path}"),
		"rel": rel,
		"method": method,
	})
}

/// The orders the account begins with, by what became of their money.
const TWO_BOUGHT: usize = 0;
const PAID: usize = 1;
const HELD: usize = 2;
const TAKEN_IN_PARTS: usize = 3;
const REVERSED: usize = 4;
const DECLINED: usize = 5;
const PENDING: usize = 6;
const VOIDED: usize = 7;

impl Default for MockBooks {
	fn default() -> Self {
		let mut this = Self {
			orders: default(),
			lone: Self::capture("MOCKCAPTURE0LONE0", 5_000, "", now() - DAY),
			events: default(),
			webhooks: default(),
			links: default(),
			keys: default(),
			made: 0,
		};
		this.lone["links"].as_array_mut().unwrap().pop();
		for index in 0..=VOIDED {
			let made = now() - (20 - index as i64) * DAY;
			let order = Self::order_id(index);
			let up = format!("v2/checkout/orders/{order}");
			let held =
				format!("v2/payments/authorizations/{}", Self::held_id(index));
			let taken = |part, cents, up: &str| {
				Self::capture(&Self::capture_id(index, part), cents, up, made)
			};
			let mut units = vec![match index {
				HELD | VOIDED => json!({
					"authorizations": [Self::authorization(index, made)],
				}),
				// what was held is taken in two parts
				TAKEN_IN_PARTS => json!({
					"authorizations": [Self::authorization(index, made)],
					"captures": [
						taken(0, 2_000, &held),
						taken(1, 3_000, &held),
					],
				}),
				_ => json!({ "captures": [taken(0, 5_000, &up)] }),
			}];
			let capture = |status: &str| {
				let mut capture = taken(0, 5_000, &up);
				capture["status"] = json!(status);
				json!({ "captures": [capture] })
			};
			match index {
				TWO_BOUGHT => {
					let second = Self::capture(
						&Self::capture_id(index, 1),
						700,
						&up,
						made + 60,
					);
					units.push(json!({ "captures": [second] }));
				}
				TAKEN_IN_PARTS => {
					units[0]["authorizations"][0]["status"] = json!("CAPTURED")
				}
				VOIDED => {
					units[0]["authorizations"][0]["status"] = json!("VOIDED")
				}
				// taken back by a bank, which is no refund
				REVERSED => units[0] = capture("REFUNDED"),
				DECLINED => units[0] = capture("DECLINED"),
				PENDING => units[0] = capture("PENDING"),
				_ => {}
			}
			this.orders.push(Self::order(&order, made, units));
		}
		this
	}
}

impl MockBooks {
	fn order_id(index: usize) -> String { format!("MOCKORDER{index:08}") }
	fn held_id(index: usize) -> String { format!("MOCKHELD{index:09}") }
	fn capture_id(index: usize, part: usize) -> String {
		format!("MOCKCAPTURE{index:04}{part:02}")
	}

	fn id(&mut self, prefix: &str) -> String {
		self.made += 1;
		format!("{prefix}{:08}", self.made)
	}

	// ---- each as its page has it ----

	fn order(id: &str, made: i64, payments: Vec<Json>) -> Json {
		json!({
			"id": id,
			"status": "COMPLETED",
			"intent": "CAPTURE",
			"payment_source": { "paypal": {
				"name": { "given_name": "Wren", "surname": "Hill" },
				"email_address": "wren@example.com",
				"account_id": "MOCKPAYER0001",
			}},
			"purchase_units": payments
				.into_iter()
				.enumerate()
				.map(|(index, payments)| json!({
					"reference_id": format!("unit-{index}"),
					"payments": payments,
				}))
				.collect::<Vec<_>>(),
			"payer": {
				"name": { "given_name": "Wren", "surname": "Hill" },
				"email_address": "wren@example.com",
				"payer_id": "MOCKPAYER0001",
			},
			"create_time": time(made),
			"links": [link("self", "GET", &format!("v2/checkout/orders/{id}"))],
		})
	}

	fn capture(id: &str, cents: i64, up: &str, made: i64) -> Json {
		let path = format!("v2/payments/captures/{id}");
		json!({
			"id": id,
			"status": "COMPLETED",
			"amount": amount(cents),
			"final_capture": true,
			"seller_protection": { "status": "NOT_ELIGIBLE" },
			"create_time": time(made),
			"update_time": time(made),
			"links": [
				link("self", "GET", &path),
				link("refund", "POST", &format!("{path}/refund")),
				link("up", "GET", up),
			],
		})
	}

	fn authorization(index: usize, made: i64) -> Json {
		let path =
			format!("v2/payments/authorizations/{}", Self::held_id(index));
		let order = format!("v2/checkout/orders/{}", Self::order_id(index));
		json!({
			"id": Self::held_id(index),
			"status": "CREATED",
			"amount": amount(5_000),
			"expiration_time": time(made + 29 * DAY),
			"create_time": time(made),
			"update_time": time(made),
			"links": [
				link("self", "GET", &path),
				link("capture", "POST", &format!("{path}/capture")),
				link("up", "GET", &order),
			],
		})
	}

	/// `resource` came to be of `kind`, ie `PAYMENT.CAPTURE.COMPLETED`.
	fn tell(&mut self, kind: &str, resource: Json) -> Json {
		let event = json!({
			"id": self.id("WH-MOCK"),
			"event_version": "1.0",
			"create_time": time(now()),
			"resource_type": "capture",
			"resource_version": "2.0",
			"event_type": kind,
			"summary": "Something happened",
			"resource": resource,
			"links": [],
		});
		self.events.push(event.clone());
		event
	}

	/// An order paid at once, and the event that says so.
	fn pay(&mut self) -> Json {
		let (order, id) = (self.id("MOCKMADE0"), self.id("MOCKTAKEN"));
		let up = format!("v2/checkout/orders/{order}");
		let capture = Self::capture(&id, 5_000, &up, now());
		self.orders.push(Self::order(&order, now(), vec![
			json!({ "captures": [capture.clone()] }),
		]));
		self.tell("PAYMENT.CAPTURE.COMPLETED", capture)
	}

	// ---- what is found by its id ----

	/// Every part of this kind, each with the order it is in.
	fn parts(&self, kind: &str) -> Vec<(String, Json)> {
		let mut parts = Vec::new();
		for order in &self.orders {
			for unit in order["purchase_units"].as_array().unwrap() {
				for part in
					unit["payments"][kind].as_array().into_iter().flatten()
				{
					parts.push((
						order["id"].as_str().unwrap().into(),
						part.clone(),
					));
				}
			}
		}
		parts
	}

	/// A part as its own page answers it, which says what it is of.
	fn part(&self, kind: &str, id: &str) -> Answer {
		if kind == "captures" && self.lone["id"] == id {
			return Ok(self.lone.clone());
		}
		let (order, mut part) = self
			.parts(kind)
			.into_iter()
			.find(|(_, part)| part["id"] == id)
			.ok_or_else(Refused::missing)?;
		if kind != "refunds" {
			let mut related = json!({ "order_id": order });
			let up = part["links"].as_array().unwrap().last().unwrap()["href"]
				.as_str()
				.unwrap()
				.to_string();
			if let Some((_, held)) = up.split_once("/authorizations/") {
				related["authorization_id"] = json!(held);
			}
			part["supplementary_data"] = json!({ "related_ids": related });
		}
		Ok(part)
	}

	/// The payments of the unit that holds this part.
	fn unit_of(&mut self, kind: &str, id: &str) -> Option<&mut Json> {
		self.orders
			.iter_mut()
			.flat_map(|order| {
				order["purchase_units"].as_array_mut().unwrap().iter_mut()
			})
			.map(|unit| &mut unit["payments"])
			.find(|payments| {
				payments[kind].as_array().is_some_and(|parts| {
					parts.iter().any(|part| part["id"] == id)
				})
			})
	}

	/// What was given back of a capture, and its status by that.
	fn settle(payments: &mut Json, capture: &str) -> i64 {
		let up = format!("/captures/{capture}");
		let back = payments["refunds"]
			.as_array()
			.into_iter()
			.flatten()
			.filter(|refund| refund["status"] != "FAILED")
			.filter(|refund| {
				refund["links"][1]["href"].as_str().unwrap().ends_with(&up)
			})
			.map(|refund| cents(&refund["amount"]))
			.sum::<i64>();
		let held = payments["captures"]
			.as_array_mut()
			.unwrap()
			.iter_mut()
			.find(|part| part["id"] == capture)
			.unwrap();
		held["status"] = json!(match back {
			0 => "COMPLETED",
			back if back == cents(&held["amount"]) => "REFUNDED",
			_ => "PARTIALLY_REFUNDED",
		});
		back
	}

	/// By [Refund captured payment](https://developer.paypal.com/api/payments/v2/captures-refund/).
	fn refund(&mut self, capture: &str, body: &Json) -> Answer {
		let id = self.id("MOCKBACK0");
		let Some(payments) = self.unit_of("captures", capture) else {
			return Err(Refused::missing());
		};
		let whole = payments["captures"]
			.as_array()
			.unwrap()
			.iter()
			.find(|part| part["id"] == capture)
			.map(|part| cents(&part["amount"]))
			.unwrap();
		let asked = cents(&body["amount"]);
		let back = Self::settle(payments, capture);
		if asked > whole - back {
			return Err(Refused::issue(
				422,
				"UNPROCESSABLE_ENTITY",
				"REFUND_AMOUNT_EXCEEDED",
				"The refund amount must be less than or equal to the capture \
				 amount that has not yet been refunded.",
			));
		}
		let refund = json!({
			"id": id,
			"amount": body["amount"],
			"status": "COMPLETED",
			"create_time": time(now()),
			"update_time": time(now()),
			"links": [
				link("self", "GET", &format!("v2/payments/refunds/{id}")),
				link("up", "GET", &format!("v2/payments/captures/{capture}")),
			],
		});
		if payments["refunds"].is_null() {
			payments["refunds"] = json!([]);
		}
		payments["refunds"]
			.as_array_mut()
			.unwrap()
			.push(refund.clone());
		Self::settle(payments, capture);
		self.tell("PAYMENT.CAPTURE.REFUNDED", refund.clone());
		Ok(refund)
	}

	/// The buyer's bank turns a refund away.
	fn fail_refund(&mut self, id: &str) {
		let payments = self.unit_of("refunds", id).unwrap();
		let refund = payments["refunds"]
			.as_array_mut()
			.unwrap()
			.iter_mut()
			.find(|refund| refund["id"] == id)
			.unwrap();
		refund["status"] = json!("FAILED");
		let up = refund["links"][1]["href"].as_str().unwrap().to_string();
		let capture = up.rsplit('/').next().unwrap();
		Self::settle(payments, capture);
	}

	// ---- each request ----

	/// A parameter that is not documented is a mistake here.
	fn only(params: &RequestParams, known: &[&str]) {
		for entry in params.iter() {
			assert!(known.contains(&entry.key.as_str()), "no `{}`", entry.key);
		}
	}

	/// The newest first, `next` leading on as PayPal's
	/// [links](https://developer.paypal.com/api/rest/responses/) do.
	fn events(&self, params: &RequestParams) -> Json {
		Self::only(params, &[
			"page_size",
			"start_time",
			"end_time",
			"next_page_token",
		]);
		let bound = |key: &str| {
			Timestamp::parse_iso8601(params.get(key).unwrap()).unwrap()
		};
		let (since, until) = (bound("start_time"), bound("end_time"));
		let size = params
			.get("page_size")
			.unwrap()
			.parse::<usize>()
			.unwrap()
			.min(100);
		let start = params
			.get("next_page_token")
			.map(|token| token.parse::<usize>().unwrap())
			.unwrap_or(0);
		let found = self
			.events
			.iter()
			.rev()
			.filter(|event| {
				let made = Timestamp::parse_iso8601(
					event["create_time"].as_str().unwrap(),
				)
				.unwrap();
				made >= since && made <= until
			})
			.cloned()
			.collect::<Vec<_>>();
		let page = found
			.iter()
			.skip(start)
			.take(size)
			.cloned()
			.collect::<Vec<_>>();
		let mut links =
			vec![link("self", "GET", "v1/notifications/webhooks-events")];
		if start + size < found.len() {
			links.push(link(
				"next",
				"GET",
				&format!(
					"v1/notifications/webhooks-events?start_time={}&end_time={}\
					 &page_size={size}&next_page_token={}",
					params.get("start_time").unwrap(),
					params.get("end_time").unwrap(),
					start + size
				),
			));
		}
		json!({ "events": page, "count": page.len(), "links": links })
	}

	/// By [List transactions](https://developer.paypal.com/api/transaction-search/v1/),
	/// each capture a row.
	fn history(&self, params: &RequestParams) -> Json {
		Self::only(params, &[
			"start_date",
			"end_date",
			"fields",
			"page_size",
			"page",
		]);
		assert_eq!(params.get("fields"), Some("transaction_info,payer_info"));
		let bound = |key: &str| {
			Timestamp::parse_iso8601(params.get(key).unwrap()).unwrap()
		};
		let (since, until) = (bound("start_date"), bound("end_date"));
		let rows = self
			.parts("captures")
			.into_iter()
			.filter(|(_, capture)| {
				let made = Timestamp::parse_iso8601(
					capture["create_time"].as_str().unwrap(),
				)
				.unwrap();
				made >= since && made <= until
			})
			.map(|(order, capture)| {
				let made = capture["create_time"].as_str().unwrap();
				json!({
					"transaction_info": {
						"transaction_id": capture["id"],
						"paypal_reference_id": order,
						"paypal_reference_id_type": "ODR",
						"transaction_event_code": "T0006",
						"transaction_initiation_date": made.replace('Z', "+0000"),
						"transaction_amount": capture["amount"],
						"fee_amount": { "currency_code": "USD", "value": "-0.49" },
						"transaction_status": "S",
					},
					"payer_info": {
						"account_id": "MOCKPAYER0001",
						"email_address": "wren@example.com",
						"payer_name": {
							"given_name": "Wren",
							"surname": "Hill",
							"alternate_full_name": "Wren Hill",
						},
					},
				})
			})
			.collect::<Vec<_>>();
		// two to a page, so there is more than one
		let page = params.get("page").unwrap().parse::<usize>().unwrap();
		json!({
			"transaction_details": rows
				.iter()
				.skip((page - 1) * 2)
				.take(2)
				.collect::<Vec<_>>(),
			"last_refreshed_datetime": time(now() - 3 * 3_600)
				.replace('Z', "+0000"),
			"page": page,
			"total_items": rows.len(),
			"total_pages": rows.len().div_ceil(2),
		})
	}

	/// Whether the delivery it was asked about is one it made.
	fn verify(&self, body: &str) -> Answer {
		let asked = serde_json::from_str::<Json>(body).unwrap();
		let text = |key: &str| asked[key].as_str().unwrap().to_string();
		// "posted back exactly as it was received"
		let (_, event) = body.split_once("\"webhook_event\":").unwrap();
		let event = event.strip_suffix('}').unwrap();
		let webhook = text("webhook_id");
		let is_known = webhook == "MOCKBYHAND"
			|| self.webhooks.iter().any(|held| held["id"] == webhook);
		let is_signed = text("transmission_sig")
			== MockPayPal::sign(
				&text("transmission_id"),
				&text("transmission_time"),
				&webhook,
				event,
			);
		Ok(json!({
			"verification_status": match is_known && is_signed {
				true => "SUCCESS",
				false => "FAILURE",
			},
		}))
	}

	/// By [Webhooks](https://developer.paypal.com/api/webhooks/v1/).
	fn webhook(
		&mut self,
		method: &str,
		id: Option<&str>,
		body: &Json,
	) -> Answer {
		let place = self
			.webhooks
			.iter()
			.position(|webhook| Some(webhook["id"].as_str().unwrap()) == id);
		match (method, id, place) {
			("GET", None, _) => Ok(json!({ "webhooks": self.webhooks })),
			("POST", None, _) => {
				if self.webhooks.iter().any(|held| held["url"] == body["url"]) {
					return Err(Refused::new(
						400,
						"WEBHOOK_URL_ALREADY_EXISTS",
						"Webhook URL already exists.",
					));
				}
				let mut made = body.clone();
				made["id"] = json!(self.id("MOCKHOOK"));
				self.webhooks.push(made.clone());
				Ok(made)
			}
			("PATCH", _, Some(place)) => {
				assert_eq!(body[0]["op"], "replace");
				assert_eq!(body[0]["path"], "/event_types");
				let held = &mut self.webhooks[place];
				if held["event_types"] == body[0]["value"] {
					return Err(Refused::new(
						400,
						"WEBHOOK_PATCH_REQUEST_NO_CHANGE",
						"No change in webhook.",
					));
				}
				held["event_types"] = body[0]["value"].clone();
				Ok(held.clone())
			}
			("DELETE", _, Some(place)) => {
				self.webhooks.remove(place);
				Ok(json!(null))
			}
			_ => Err(Refused::missing()),
		}
	}

	/// A write under its `PayPal-Request-Id`, which answers one asked again as
	/// [it now stands](https://developer.paypal.com/reference/guidelines/idempotency/)
	/// and makes nothing.
	fn once(
		&mut self,
		parts: &RequestParts,
		path: &str,
		write: impl FnOnce(&mut Self) -> Answer,
	) -> Answer {
		let key = parts
			.headers
			.first_raw("paypal-request-id")
			.expect("a write under no key")
			.to_string();
		assert!(key.len() <= 38, "a key of {}", key.len());
		if let Some((held, answer)) = self.keys.get(&key) {
			assert_eq!(held, path, "one key for two requests");
			// a refund may have failed since, a link is as it was made
			let now = answer["id"]
				.as_str()
				.and_then(|id| self.part("refunds", id).ok());
			return Ok(now.unwrap_or_else(|| answer.clone()));
		}
		let answer = write(self)?;
		self.keys.insert(key, (path.into(), answer.clone()));
		Ok(answer)
	}

	fn answer(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		// "Authentication failed due to missing Authorization header"
		if !parts
			.headers
			.first_raw("authorization")
			.is_some_and(|header| header.starts_with("Bearer "))
		{
			return Err(MockPayPal::unauthorized());
		}
		let url = parts.url();
		assert_eq!(url.host(), Some("api-m.sandbox.paypal.com"));
		let path = url.path().iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let method = parts.method().as_str();
		let text = core::str::from_utf8(body).unwrap();
		let json = serde_json::from_str::<Json>(text).unwrap_or_default();
		match (method, path.as_slice()) {
			("GET", ["v2", "checkout", "orders", id]) => self
				.orders
				.iter()
				.find(|order| order["id"] == *id)
				.cloned()
				.ok_or_else(Refused::missing),
			(
				"GET",
				["v2", "payments", kind @ ("captures" | "authorizations"), id],
			) => self.part(kind, id),
			("GET", ["v2", "payments", "refunds", id]) => {
				self.part("refunds", id)
			}
			("POST", ["v2", "payments", "captures", id, "refund"]) => {
				self.once(parts, &path.join("/"), |this| this.refund(id, &json))
			}
			("POST", ["v1", "checkout", "payment-resources"]) => {
				self.once(parts, &path.join("/"), |this| {
					let id = this.id("PLB-MOCK");
					this.links.push(json.clone());
					let mut made = json.clone();
					made["id"] = json!(id);
					made["status"] = json!("ACTIVE");
					// as the create examples of
					// https://developer.paypal.com/api/payment-links-buttons/
					// have it, the url among the links alone
					made["links"] = json!([
						link(
							"self",
							"GET",
							&format!("v1/checkout/payment-resources/{id}")
						),
						{
							"href": format!(
								"https://www.sandbox.paypal.com/ncp/payment/{id}"
							),
							"rel": "payment_link",
							"method": "GET",
						},
					]);
					Ok(made)
				})
			}
			("GET", ["v1", "reporting", "transactions"]) => {
				Ok(self.history(url.params()))
			}
			("GET", ["v1", "notifications", "webhooks-events"]) => {
				Ok(self.events(url.params()))
			}
			("POST", ["v1", "notifications", "verify-webhook-signature"]) => {
				self.verify(text)
			}
			(method, ["v1", "notifications", "webhooks", id @ ..]) => {
				self.webhook(method, id.first().copied(), &json)
			}
			_ => Err(Refused::missing()),
		}
	}
}

impl MockPayPal {
	fn books(&self) -> MutexGuard<'_, MockBooks> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn unauthorized() -> Refused {
		Refused::new(
			401,
			"AUTHENTICATION_FAILURE",
			"Authentication failed due to missing Authorization header, or \
			 invalid authentication credentials.",
		)
	}

	/// What stands in for PayPal's signature, over
	/// [what it covers](https://developer.paypal.com/api/rest/webhooks/rest/).
	fn sign(id: &str, time: &str, webhook: &str, body: &str) -> String {
		digest_ext::to_hex(&HmacSha256::sign(
			SIGNS_WITH.as_bytes(),
			format!("{id}|{time}|{webhook}|{body}").as_bytes(),
		))
	}

	/// `event` as PayPal posts it, `ago` seconds ago.
	fn delivery(event: &Json, webhook: &str, ago: i64) -> Request {
		// spaced as no writer here would, so one written anew is found out
		let body = serde_json::to_string_pretty(event).unwrap();
		let sent = time(now() - ago);
		let id = "db49fb10-1343-11ef-ac58-e32457403f67";
		Request::post("https://us.example.com/changes/hook/paypal")
			.with_header_raw("paypal-transmission-id", id)
			.with_header_raw("paypal-transmission-time", &sent)
			.with_header_raw(
				"paypal-transmission-sig",
				&Self::sign(id, &sent, webhook, &body),
			)
			.with_header_raw("paypal-auth-algo", "SHA256withRSA")
			.with_header_raw(
				"paypal-cert-url",
				"https://api.sandbox.paypal.com/v1/notifications/certs/CERT-mock",
			)
			.with_content_type(MediaType::Json)
			.with_body(body)
	}
}

impl VendorMock for MockPayPal {
	fn install(&self, app: &mut App) { app.add_plugins(PayPalPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.books().answer(&parts, &body) {
				Ok(answer) => Response::with_json(&answer),
				Err(refused) => refused.response().xok(),
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self::unauthorized(),
			MockRefusal::RefusedScope => Refused::new(
				403,
				"NOT_AUTHORIZED",
				"Authorization failed due to insufficient permissions.",
			),
			MockRefusal::Forbidden => Refused::issue(
				403,
				"NOT_AUTHORIZED",
				"PERMISSION_DENIED",
				"You do not have permission to access or perform operations on \
				 this resource.",
			),
			// which says no time
			MockRefusal::Throttled { .. } => Refused::new(
				429,
				"RATE_LIMIT_REACHED",
				"Too many requests. Blocked due to rate limiting.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
			MockRefusal::NotFound => Refused::missing(),
			MockRefusal::Unavailable => {
				Refused::new(503, "SERVICE_UNAVAILABLE", "Service Unavailable.")
			}
		}
		.response()
		.xsome()
	}

	fn happen(&self, _: MockEvent) { self.books().pay(); }
}

mod test {
	use super::*;

	/// An app of the mock, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<PayPalAccount bx:ref="shop" name="shop" client_id="mock-client"
				secret="paypal" is_sandbox=true webhook_id="MOCKBYHAND"/>
			<PayPal account=$entity:shop {product}/>"#
		)
	}

	fn transport(mock: &MockPayPal) -> MockTransport {
		MockTransport::new(mock.clone()).with_scope(SCOPE)
	}

	fn taken(index: usize, part: usize) -> PaymentId {
		PaymentId::parse(&MockBooks::capture_id(index, part)).unwrap()
	}

	fn held(index: usize) -> PaymentId {
		PaymentId::parse(&MockBooks::held_id(index)).unwrap()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_payments() {
		let mock = MockPayPal::default();
		let (links, bank) = (mock.clone(), mock.clone());
		let ids = PaymentMockIds {
			payments: vec![
				taken(TWO_BOUGHT, 0),
				taken(TWO_BOUGHT, 1),
				taken(PAID, 0),
				held(HELD),
				held(TAKEN_IN_PARTS),
				taken(REVERSED, 0),
				taken(DECLINED, 0),
				taken(PENDING, 0),
				held(VOIDED),
			],
			paid: taken(PAID, 0),
			held: Some(held(HELD)),
			order: Some((
				OrderId::parse(&MockBooks::order_id(TWO_BOUGHT)).unwrap(),
				vec![taken(TWO_BOUGHT, 0), taken(TWO_BOUGHT, 1)],
			)),
			fail_refund: Some(FailMockRefund::new(move |id| {
				bank.books().fail_refund(id)
			})),
			links: Some(PaymentMockLinks {
				made: Arc::new(move |asked| {
					let as_asked = json!({
						"integration_mode": "LINK",
						"type": "BUY_NOW",
						"reusable": "MULTIPLE",
						"line_items": [{
							"name": asked.name,
							"product_id": asked.reference,
							"unit_amount": {
								"currency_code": asked.price.currency().as_str(),
								"value": asked.price.to_decimal(),
							},
						}],
					});
					let books = links.books();
					books.links.iter().filter(|link| **link == as_asked).count()
				}),
				is_keyed: true,
			}),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				Payments::run(payments, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		transport(&MockPayPal::default())
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let feed = scene.feed("payments").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	/// Each state of a payment is told apart, and what was captured is what
	/// was paid.
	#[beet::test]
	async fn reads_each_state() {
		transport(&MockPayPal::default())
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				for (id, status, amount, refunded) in [
					(taken(PAID, 0), PaymentStatus::Paid, 5_000, 0),
					(held(HELD), PaymentStatus::Authorized, 5_000, 0),
					(held(TAKEN_IN_PARTS), PaymentStatus::Paid, 5_000, 0),
					(taken(REVERSED, 0), PaymentStatus::Paid, 5_000, 5_000),
					(taken(DECLINED, 0), PaymentStatus::Failed, 5_000, 0),
					(taken(PENDING, 0), PaymentStatus::Pending, 5_000, 0),
					(held(VOIDED), PaymentStatus::Canceled, 5_000, 0),
				] {
					let read = payments.get(id.clone()).await?.unwrap();
					(read.id, read.status, read.amount, read.refunded)
						.xpect_eq((id, status, usd(amount), usd(refunded)));
					read.is_test.xpect_true();
					read.buyer.xpect_eq(Buyer {
						contact: None,
						name: Some("Wren Hill".into()),
						email: Some("wren@example.com".into()),
					});
				}
				// a part of a payment is the payment
				payments
					.get(taken(TAKEN_IN_PARTS, 1))
					.await?
					.unwrap()
					.id
					.xpect_eq(held(TAKEN_IN_PARTS));
				// and one of no order says what it can
				let lone = payments
					.get(PaymentId::parse("MOCKCAPTURE0LONE0")?)
					.await?
					.unwrap();
				(lone.status, lone.order).xpect_eq((PaymentStatus::Paid, None));
				OK
			})
			.await
			.unwrap();
	}

	/// One taken in parts is given back by a part with enough left, and more
	/// than any has is refused with nothing sent.
	#[beet::test]
	async fn refunds_what_was_taken_in_parts() {
		let mock = MockPayPal::default();
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				let ask = |cents, before| {
					payments.refund(RefundRequest {
						payment: held(TAKEN_IN_PARTS),
						amount: usd(cents),
						refunded_before: usd(before),
					})
				};
				ask(4_000, 0)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("paid in 2 parts");
				ask(2_500, 0).await?;
				ask(1_500, 2_500).await?;
				let read = payments.get(held(TAKEN_IN_PARTS)).await?.unwrap();
				read.refunded.xpect_eq(usd(4_000));
				scene
					.mock
					.calls()
					.iter()
					.filter(|call| call.method == "POST")
					.filter(|call| call.path.ends_with("/refund"))
					.map(|call| call.path.to_string())
					.collect::<Vec<_>>()
					.xpect_eq(vec![
						format!(
							"/v2/payments/captures/{}/refund",
							taken(TAKEN_IN_PARTS, 1)
						),
						format!(
							"/v2/payments/captures/{}/refund",
							taken(TAKEN_IN_PARTS, 0)
						),
					]);
				OK
			})
			.await
			.unwrap();
	}

	/// A refund made elsewhere between the read and the act is found by the
	/// refusal.
	#[beet::test]
	async fn says_what_another_refunded() {
		let mock = MockPayPal::default();
		let books = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let paypal = scene
					.world()
					.with_state::<Query<&PayPalClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let capture = taken(PAID, 0).to_string();
				let _ = books
					.books()
					.refund(&capture, &json!({ "amount": amount(4_500) }));
				paypal
					.send_refund(
						RefundRequest {
							payment: taken(PAID, 0),
							amount: usd(1_000),
							refunded_before: usd(0),
						},
						CallToken::mint(),
					)
					.await
					.unwrap_err()
					.downcast_ref::<CommerceError>()
					.cloned()
					.xpect_eq(Some(CommerceError::RefundedChanged {
						expected: usd(0),
						found: usd(4_500),
					}));
				OK
			})
			.await
			.unwrap();
	}

	/// A feed left for days reads on, over every page, and a refund is told as
	/// the payment it is of.
	#[beet::test]
	async fn reads_every_page_of_events() {
		let mock = MockPayPal::default();
		let books = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let feed = scene.feed("payments").await?;
				feed.pass().await?.landed.xpect_eq(0);
				for _ in 0..250 {
					books.books().pay();
				}
				feed.pass().await?.landed.xpect_eq(250);
				let paypal = scene
					.world()
					.with_state::<Query<&PayPalClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let refund = books.books().refund(
					&MockBooks::capture_id(TAKEN_IN_PARTS, 0),
					&json!({ "amount": amount(100) }),
				);
				let Ok(refund) = refund else {
					panic!("it was refused")
				};
				let event = crate::feed::PayPalEvent::read(&json!({
					"id": "WH-MOCK",
					"event_type": "PAYMENT.CAPTURE.REFUNDED",
					"resource": refund,
				}))
				.unwrap();
				paypal.change(event).await?.event.xpect_eq(
					ChangeEvent::Changed {
						item: held(TAKEN_IN_PARTS).to_string().into(),
					},
				);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockPayPal::default();
		let event = mock.books().pay();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let hook = scene.hook().await?;
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockPayPal::delivery(&event, "MOCKBYHAND", 0),
						old: Some(MockPayPal::delivery(
							&event,
							"MOCKBYHAND",
							3_600,
						)),
					})
					.await
			})
			.await
			.unwrap();
	}

	/// Neither a certificate kept elsewhere nor a body that would write its own
	/// question is even asked about.
	#[beet::test]
	async fn asks_nothing_of_what_no_paypal_sent() {
		let mock = MockPayPal::default();
		let event = mock.books().pay();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let (mut parts, body) =
					MockPayPal::delivery(&event, "MOCKBYHAND", 0).into_parts();
				let body = body.into_bytes().await?;
				let asked = scene.mock.calls().len();
				let written = Bytes::from(format!(
					"{},\"webhook_id\":\"ANOTHER\"",
					String::from_utf8_lossy(&body)
				));
				hook.deliver(&parts, &written, Timestamp::now())
					.await?
					.xpect_none();
				for cert in [
					"https://paypal.com.evil.example/cert",
					"https://evilpaypal.com/cert",
					"http://api.paypal.com/cert",
				] {
					parts.headers.remove_raw("paypal-cert-url");
					parts.headers.set_raw("paypal-cert-url", cert);
					hook.deliver(&parts, &body, Timestamp::now())
						.await?
						.xpect_none();
				}
				scene.mock.calls().len().xpect_eq(asked);
				OK
			})
			.await
			.unwrap();
	}

	/// What is both delivered and polled is told once.
	#[beet::test]
	async fn tells_a_delivery_and_its_event_once() {
		let mock = MockPayPal::default();
		let books = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let feed = scene.feed("payments").await?;
				feed.pass().await?;
				let event = books.books().pay();
				let hook = scene.hook().await?;
				let (parts, body) =
					MockPayPal::delivery(&event, "MOCKBYHAND", 0).into_parts();
				let body = body.into_bytes().await?;
				hook.deliver(&parts, &body, Timestamp::now())
					.await?
					.xpect_some();
				feed.pass().await?.landed.xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}

	/// A webhook made here is the only one at its address however often it is
	/// registered, and its deliveries are proven by its id.
	#[beet::test]
	async fn registers_a_webhook() {
		let mock = MockPayPal::default();
		let books = mock.clone();
		let markup = r#"<PayPalAccount bx:ref="shop" name="shop"
				client_id="mock-client" secret="paypal" is_sandbox=true/>
			<PayPal account=$entity:shop watch=["payments"]/>"#;
		transport(&mock)
			.run(markup, async move |scene| {
				let hook = scene.hook().await?;
				let url =
					Url::parse("https://us.example.com/changes/hook/paypal")?;
				let other = Url::parse("https://eu.example.com/hook")?;
				for url in [&other, &url, &url] {
					hook.hook
						.register(url.clone(), hook.minted.clone())
						.await?
						.xpect_none();
				}
				let webhooks = books.books().webhooks.clone();
				webhooks.len().xpect_eq(2);
				let event = books.books().pay();
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockPayPal::delivery(
							&event,
							webhooks[1]["id"].as_str().unwrap(),
							0,
						),
						old: None,
					})
					.await?;
				// this address is ended, and no other
				hook.hook.unregister(url).await?;
				let left = books.books().webhooks.clone();
				left.len().xpect_eq(1);
				left[0]["url"].xpect_eq(json!("https://eu.example.com/hook"));
				OK
			})
			.await
			.unwrap();
	}

	/// The history says how far it reaches, and goes on by its pages.
	#[beet::test]
	async fn shows_its_history() {
		let markup = format!(
			"<Router>{}</Router>",
			scene(r#"verbs=["paypal/transactions"]"#)
		);
		transport(&MockPayPal::default())
			.run(&markup, async move |scene| {
				let router = scene
					.world()
					.with_state::<Query<Entity, With<Router>>, _>(|routers| {
						routers.iter().next()
					})
					.await
					.unwrap();
				let world = scene.world().clone();
				let ask = async |days: i64, page: &str| {
					let since = time(now() - days * DAY);
					world
						.entity(router)
						.exchange(
							Request::get("paypal/transactions")
								.with_param("since", &since)
								.with_param("page", page),
						)
						.await
						.into_result()
						.await
				};
				let first = ask(30, "1").await?.json::<PayPalHistory>().await?;
				first.next.xpect_eq(Some(PageCursor::new("2")));
				first
					.complete_until
					.unwrap()
					.secs()
					.xpect_less_than(now() - 3 * 3_600 + 1);
				let row = &first.items[0];
				(row.code.as_str(), row.amount, row.fee).xpect_eq((
					"T0006",
					usd(5_000),
					Some(usd(-49)),
				));
				row.email.xpect_eq(Some("wren@example.com".into()));
				ask(30, "4")
					.await?
					.json::<PayPalHistory>()
					.await?
					.next
					.xpect_none();
				ask(40, "1").await.is_err().xpect_true();
				OK
			})
			.await
			.unwrap();
	}

	/// A token that may not read webhooks is a good token all the same, and one
	/// refused is not.
	#[beet::test]
	async fn checks_an_app() {
		transport(&MockPayPal::default())
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::RefusedScope));
				account
					.check()
					.await?
					.id
					.xpect_eq(Some("mock-client".into()));
				OK
			})
			.await
			.unwrap();
	}
}
