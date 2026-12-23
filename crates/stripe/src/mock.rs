//! [`MockStripe`], an account at Stripe, and the suites run over it.
//!
//! Written from the examples of Stripe's
//! [API reference](https://docs.stripe.com/api) and its published
//! [schema](https://github.com/stripe/openapi), which says what each request
//! may hold. It refuses any other parameter, as Stripe does.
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

/// A restricted key, and what an endpoint made by hand signs with.
const KEY: &str = "rk_test_mock_key";
const HOOK_KEY: &str = "whsec_mock_by_hand";
/// How many of each make three pages of a hundred.
const MANY: usize = 205;
/// How many products make three pages of nine.
const PRODUCTS: usize = 21;
const DAY: i64 = 24 * 60 * 60;

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockStripe(Arc<Mutex<MockBooks>>);

/// What the account holds, each kind the oldest first and as it is answered.
struct MockBooks {
	payments: Vec<Json>,
	products: Vec<Json>,
	prices: Vec<Json>,
	customers: Vec<Json>,
	refunds: Vec<Json>,
	events: Vec<Json>,
	endpoints: Vec<Json>,
	/// The form each link was made from.
	links: Vec<RequestParams>,
	/// Each idempotency key, the request it came with and the status and body
	/// of its answer.
	keys: HashMap<String, (String, u16, Json)>,
	/// Whether an [approval rule](https://docs.stripe.com/account/approvals)
	/// holds every refund for a reviewer.
	needs_approval: bool,
	/// How many ids have been made.
	made: usize,
}

/// What a refused request answers.
struct Refused(u16, Json);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	/// By [Errors](https://docs.stripe.com/api/errors) and the
	/// [error codes](https://docs.stripe.com/error-codes).
	fn new(status: u16, code: &str, message: &str) -> Self {
		Self(
			status,
			json!({ "error": {
				"code": code,
				"doc_url": format!("https://docs.stripe.com/error-codes#{code}"),
				"message": message,
				"type": "invalid_request_error",
			}}),
		)
	}

	fn missing(kind: &str, id: &str) -> Self {
		Self::new(404, "resource_missing", &format!("No such {kind}: '{id}'"))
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

impl Default for MockBooks {
	fn default() -> Self {
		let mut this = Self {
			payments: default(),
			products: default(),
			prices: default(),
			customers: default(),
			refunds: default(),
			events: default(),
			endpoints: default(),
			links: default(),
			keys: default(),
			needs_approval: false,
			made: 0,
		};
		// 1. payments an hour apart, a few of them not paid
		for index in 0..MANY {
			let id = format!("pi_mock{index:04}");
			let created = now() - (MANY - index) as i64 * 3_600;
			let mut payment = Self::payment(&id, created);
			match index {
				3 => {
					payment["status"] = json!("requires_capture");
					payment["amount_received"] = json!(0);
				}
				4 => {
					payment["status"] = json!("requires_payment_method");
					payment["amount_received"] = json!(0);
					payment["last_payment_error"] = json!({
						"code": "card_declined",
						"decline_code": "insufficient_funds",
						"type": "card_error",
					});
				}
				5 => {
					payment["status"] = json!("canceled");
					payment["amount_received"] = json!(0);
					payment["latest_charge"] = json!(null);
				}
				// captured in part
				6 => payment["amount_received"] = json!(4_000),
				_ => {}
			}
			this.payments.push(payment);
		}
		// 2. products, the first of one price, the second of three
		for index in 0..PRODUCTS {
			let id = format!("prod_mock{index:02}");
			let mut product = Self::product(&id, now() - 9 * DAY);
			let prices = match index {
				1 => 4,
				2 => 0,
				_ => 1,
			};
			for place in 0..prices {
				let price = format!("price_mock{index:02}{place}");
				let mut held = Self::price(&price, &id, 1_000 + place);
				// no longer sold at
				held["active"] = json!(place != 3);
				product["default_price"] = json!(price);
				this.prices.push(held);
			}
			product["active"] = json!(index + 1 != PRODUCTS);
			this.products.push(product);
		}
		// 3. customers, one of them deleted since
		for index in 0..MANY {
			let mut customer =
				Self::customer(&format!("cus_mock{index:04}"), now() - DAY);
			customer["name"] = json!(format!("Person {index}"));
			customer["email"] = json!(format!("Person{index}@Example.com"));
			this.customers.push(customer);
		}
		this
	}
}

impl MockBooks {
	fn id(&mut self, prefix: &str) -> String {
		self.made += 1;
		format!("{prefix}_made{:04}", self.made)
	}

	// ---- each as its page has it ----

	/// One of 50 dollars, paid, its charge whole.
	fn payment(id: &str, created: i64) -> Json {
		json!({
			"id": id,
			"object": "payment_intent",
			"amount": 5_000,
			"amount_capturable": 0,
			"amount_received": 5_000,
			"canceled_at": null,
			"capture_method": "automatic",
			"client_secret": format!("{id}_secret_mock"),
			"created": created,
			"currency": "usd",
			"customer": "cus_mock0001",
			"last_payment_error": null,
			"latest_charge": {
				"id": id.replace("pi_", "ch_"),
				"object": "charge",
				"amount": 5_000,
				"amount_captured": 5_000,
				"amount_refunded": 0,
				"billing_details": {
					"address": null,
					"email": null,
					"name": "Wren Hill",
					"phone": null,
				},
				"payment_intent": id,
				"refunded": false,
				"status": "succeeded",
			},
			"livemode": false,
			"metadata": {},
			"receipt_email": "wren@example.com",
			"status": "succeeded",
		})
	}

	fn product(id: &str, created: i64) -> Json {
		json!({
			"id": id,
			"object": "product",
			"active": true,
			"created": created,
			"default_price": null,
			"description": null,
			"images": [],
			"livemode": false,
			"marketing_features": [],
			"metadata": {},
			"name": format!("Gold Plan {id}"),
			"updated": created,
			"url": null,
		})
	}

	fn price(id: &str, product: &str, unit_amount: i64) -> Json {
		json!({
			"id": id,
			"object": "price",
			"active": true,
			"billing_scheme": "per_unit",
			"created": now() - 9 * DAY,
			"currency": "usd",
			"custom_unit_amount": null,
			"livemode": false,
			"lookup_key": null,
			"metadata": {},
			"nickname": null,
			"product": product,
			"recurring": null,
			"tax_behavior": "unspecified",
			"tiers_mode": null,
			"transform_quantity": null,
			"type": "one_time",
			"unit_amount": unit_amount,
			"unit_amount_decimal": unit_amount.to_string(),
		})
	}

	fn customer(id: &str, created: i64) -> Json {
		json!({
			"id": id,
			"object": "customer",
			"address": null,
			"balance": 0,
			"created": created,
			"currency": null,
			"delinquent": false,
			"description": null,
			"email": null,
			"livemode": false,
			"metadata": {},
			"name": null,
			"phone": null,
			"preferred_locales": [],
			"tax_exempt": "none",
		})
	}

	/// `object` came to be of `kind`, ie `customer.created`.
	fn tell(&mut self, kind: &str, object: Json) -> Json {
		let event = json!({
			"id": self.id("evt"),
			"object": "event",
			"api_version": StripeAccount::VERSION,
			"created": now(),
			"data": { "object": object },
			"livemode": false,
			"pending_webhooks": 0,
			"request": { "id": null, "idempotency_key": null },
			"type": kind,
		});
		self.events.push(event.clone());
		event
	}

	// ---- what every request has in common ----

	/// A parameter Stripe does not document is refused, `known` naming each by
	/// what comes before its brackets.
	fn only(
		params: &RequestParams,
		known: &[&str],
	) -> std::result::Result<(), Refused> {
		for entry in params.iter() {
			let name = entry.key.split('[').next().unwrap_or_default();
			if !known.contains(&name) {
				return Err(Refused::new(
					400,
					"parameter_unknown",
					&format!("Received unknown parameter: {}", entry.key),
				));
			}
		}
		Ok(())
	}

	/// A page of `items`, the newest first, by
	/// [Pagination](https://docs.stripe.com/api/pagination).
	fn page(path: &str, items: Vec<Json>, params: &RequestParams) -> Answer {
		let limit = params
			.get("limit")
			.and_then(|limit| limit.parse::<usize>().ok())
			.unwrap_or(10);
		assert!((1..=100).contains(&limit), "a page of {limit}");
		let mut items = items;
		items.reverse();
		let place = |key: &str| match params.get(key) {
			Some(id) => match items.iter().position(|item| item["id"] == id) {
				Some(place) => Ok(Some(place)),
				None => Err(Refused(400, Refused::missing("object", id).1)),
			},
			None => Ok(None),
		};
		let (start, end) =
			match (place("starting_after")?, place("ending_before")?) {
				// those just newer than it, and no others
				(_, Some(end)) => (end.saturating_sub(limit), end),
				(Some(after), None) => {
					(after + 1, (after + 1 + limit).min(items.len()))
				}
				(None, None) => (0, limit.min(items.len())),
			};
		let has_more = match params.get("ending_before") {
			Some(_) => start > 0,
			None => end < items.len(),
		};
		Ok(json!({
			"object": "list",
			"url": format!("/v1/{path}"),
			"has_more": has_more,
			"data": items[start..end],
		}))
	}

	/// Those made in the range asked for.
	fn made_in(items: &[Json], params: &RequestParams) -> Vec<Json> {
		let bound = |key: &str| {
			params.get(key).and_then(|bound| bound.parse::<i64>().ok())
		};
		items
			.iter()
			.filter(|item| {
				let created = item["created"].as_i64().unwrap();
				bound("created[gte]").is_none_or(|since| created >= since)
					&& bound("created[lt]").is_none_or(|until| created < until)
			})
			.cloned()
			.collect()
	}

	/// `payment` with its charge whole only where
	/// [`expand`](https://docs.stripe.com/api/expanding_objects) names it.
	fn expanded(mut payment: Json, params: &RequestParams, name: &str) -> Json {
		if !params.get_all("expand[]").contains(&name)
			&& let Some(id) = payment["latest_charge"].get("id").cloned()
		{
			payment["latest_charge"] = id;
		}
		payment
	}

	fn found(items: &[Json], kind: &str, id: &str) -> Answer {
		items
			.iter()
			.find(|item| item["id"] == id)
			.cloned()
			.ok_or_else(|| Refused::missing(kind, id))
	}

	/// Write the fields a customer is made or changed by, an empty one unset.
	fn write_customer(customer: &mut Json, form: &RequestParams) {
		for entry in form.iter() {
			let text = form.get(&entry.key).unwrap_or_default();
			let value = match text {
				"" => json!(null),
				text => json!(text),
			};
			let field = entry
				.key
				.strip_prefix("metadata[")
				.and_then(|key| key.strip_suffix(']'));
			match field {
				None => customer[entry.key.as_str()] = value,
				Some(key) => {
					let metadata =
						customer["metadata"].as_object_mut().unwrap();
					match value.is_null() {
						true => metadata.remove(key),
						false => metadata.insert(key.into(), value),
					};
				}
			}
		}
	}

	// ---- each request ----

	fn read(&self, path: &[&str], params: &RequestParams) -> Answer {
		const PAGED: [&str; 3] = ["limit", "starting_after", "ending_before"];
		let only =
			|known: &[&str]| Self::only(params, &[&PAGED[..], known].concat());
		match path {
			["account"] => Ok(json!({
				"id": "acct_mock",
				"object": "account",
				"business_profile": { "name": "Maple Florists" },
				"country": "US",
			})),
			["payment_intents"] => {
				only(&["created", "expand"])?;
				let payments = Self::made_in(&self.payments, params)
					.into_iter()
					.map(|payment| {
						Self::expanded(payment, params, "data.latest_charge")
					})
					.collect();
				Self::page("payment_intents", payments, params)
			}
			["payment_intents", id] => {
				Self::only(params, &["expand"])?;
				Self::found(&self.payments, "payment_intent", id).map(
					|payment| Self::expanded(payment, params, "latest_charge"),
				)
			}
			["refunds", id] => Self::found(&self.refunds, "refund", id),
			["products"] => {
				only(&["active"])?;
				Self::page("products", self.products.clone(), params)
			}
			["products", id] => Self::found(&self.products, "product", id),
			["prices"] => {
				only(&["active", "product"])?;
				let prices =
					self.prices
						.iter()
						.filter(|price| {
							params.get("product").is_none_or(|product| {
								price["product"] == product
							}) && params.get("active").is_none_or(|active| {
								price["active"].to_string() == active
							})
						})
						.cloned()
						.collect();
				Self::page("prices", prices, params)
			}
			["customers"] => {
				only(&["email"])?;
				let customers = self
					.customers
					.iter()
					.filter(|customer| customer.get("deleted").is_none())
					// "a case-sensitive filter"
					.filter(|customer| {
						params
							.get("email")
							.is_none_or(|email| customer["email"] == email)
					})
					.cloned()
					.collect();
				Self::page("customers", customers, params)
			}
			["customers", "search"] => {
				Self::only(params, &["limit", "page", "query"])?;
				Ok(self.search(params))
			}
			["customers", id] => Self::found(&self.customers, "customer", id),
			["events"] => {
				only(&["created", "types"])?;
				let types = params.get_all("types[]");
				assert!(types.len() <= 20, "at most 20 types are allowed");
				let events = Self::made_in(&self.events, params)
					.into_iter()
					.filter(|event| {
						types.contains(&event["type"].as_str().unwrap())
					})
					.collect();
				Self::page("events", events, params)
			}
			["webhook_endpoints"] => {
				only(&[])?;
				// "Only returned at creation"
				let endpoints = self
					.endpoints
					.iter()
					.cloned()
					.map(|mut endpoint| {
						endpoint.as_object_mut().unwrap().remove("secret");
						endpoint
					})
					.collect();
				Self::page("webhook_endpoints", endpoints, params)
			}
			_ => Err(Refused::missing("route", &path.join("/"))),
		}
	}

	/// By [Search](https://docs.stripe.com/search): the email, a `string`
	/// field matched by any address holding it in either case, and nobody made
	/// within the minute. Paged by
	/// [`page`](https://docs.stripe.com/api/customers/search), the `next_page`
	/// of the answer before.
	fn search(&self, params: &RequestParams) -> Json {
		let number = |key: &str| {
			params.get(key).and_then(|text| text.parse::<usize>().ok())
		};
		let sought = params
			.get("query")
			.unwrap_or_default()
			.strip_prefix("email:\"")
			.and_then(|query| query.strip_suffix('"'))
			.expect("a query for an email");
		let found = self
			.customers
			.iter()
			.filter(|customer| {
				customer["created"].as_i64().unwrap() < now() - 60
					&& customer["email"].as_str().is_some_and(|email| {
						email.to_lowercase().contains(&sought.to_lowercase())
					})
			})
			.rev()
			.collect::<Vec<_>>();
		let start = number("page").unwrap_or(0).min(found.len());
		let end = (start + number("limit").unwrap_or(10)).min(found.len());
		let has_more = end < found.len();
		json!({
			"object": "search_result",
			"url": "/v1/customers/search",
			"has_more": has_more,
			"next_page": has_more.then(|| end.to_string()),
			"data": found[start..end],
		})
	}

	fn write(&mut self, path: &[&str], form: &RequestParams) -> Answer {
		const CUSTOMER: [&str; 5] =
			["name", "email", "phone", "business_name", "metadata"];
		match path {
			["refunds"] => {
				Self::only(form, &["payment_intent", "amount"])?;
				self.refund(form)
			}
			["payment_links"] => {
				Self::only(form, &[
					"line_items",
					"metadata",
					"payment_intent_data",
				])?;
				let id = self.id("plink");
				self.links.push(form.clone());
				Ok(json!({
					"id": id,
					"object": "payment_link",
					"active": true,
					"currency": form.get("line_items[0][price_data][currency]"),
					"livemode": false,
					"metadata": { "reference": form.get("metadata[reference]") },
					"url": format!("https://buy.stripe.com/{id}"),
				}))
			}
			["customers"] => {
				Self::only(form, &CUSTOMER)?;
				let id = self.id("cus");
				let mut customer = Self::customer(&id, now());
				Self::write_customer(&mut customer, form);
				self.customers.push(customer.clone());
				self.tell("customer.created", customer.clone());
				Ok(customer)
			}
			["customers", id] => {
				Self::only(form, &CUSTOMER)?;
				let mut customer =
					Self::found(&self.customers, "customer", id)?;
				Self::write_customer(&mut customer, form);
				for held in &mut self.customers {
					if held["id"] == *id {
						*held = customer.clone();
					}
				}
				self.tell("customer.updated", customer.clone());
				Ok(customer)
			}
			["webhook_endpoints"] => {
				Self::only(form, &["enabled_events", "api_version", "url"])?;
				let id = self.id("we");
				let endpoint = json!({
					"id": id,
					"object": "webhook_endpoint",
					"api_version": form.get("api_version"),
					"created": now(),
					"enabled_events": form.get_all("enabled_events[]"),
					"livemode": false,
					"metadata": {},
					"secret": format!("whsec_mock_{id}"),
					"status": "enabled",
					"url": form.get("url"),
				});
				self.endpoints.push(endpoint.clone());
				Ok(endpoint)
			}
			_ => Err(Refused::missing("route", &path.join("/"))),
		}
	}

	/// By [Create a refund](https://docs.stripe.com/api/refunds/create), "This
	/// raises an error when called on an already-refunded charge, or when
	/// trying to refund more money than is left on a charge."
	fn refund(&mut self, form: &RequestParams) -> Answer {
		let id = form.get("payment_intent").unwrap_or_default();
		let amount = form
			.get("amount")
			.and_then(|amount| amount.parse::<i64>().ok())
			.expect("an amount");
		// "Stripe returns an `approval_required` error", at a status it does
		// not publish
		if self.needs_approval {
			return Err(Refused::new(
				400,
				"approval_required",
				"This refund requires approval.",
			));
		}
		let refund = self.id("re");
		let Some(payment) =
			self.payments.iter_mut().find(|held| held["id"] == id)
		else {
			return Err(Refused::missing("payment_intent", id));
		};
		let received = payment["amount_received"].as_i64().unwrap();
		let charge = &mut payment["latest_charge"];
		let before = charge["amount_refunded"].as_i64().unwrap_or_default();
		if before == received {
			return Err(Refused::new(
				400,
				"charge_already_refunded",
				"The charge has already been refunded.",
			));
		}
		if amount > received - before {
			return Err(Refused(
				400,
				json!({ "error": {
					"message": "Refund amount is greater than what is left",
					"param": "amount",
					"type": "invalid_request_error",
				}}),
			));
		}
		charge["amount_refunded"] = json!(before + amount);
		charge["refunded"] = json!(before + amount == received);
		let refund = json!({
			"id": refund,
			"object": "refund",
			"amount": amount,
			"charge": charge["id"],
			"created": now(),
			"currency": "usd",
			"metadata": {},
			"payment_intent": id,
			"reason": null,
			"status": "succeeded",
		});
		self.refunds.push(refund.clone());
		self.tell("refund.created", refund.clone());
		Ok(refund)
	}

	/// By [Handle failed refunds](https://docs.stripe.com/refunds#failed-refunds),
	/// "the bank returns the refunded amount", taken to leave the charge as it
	/// was before.
	fn fail_refund(&mut self, id: &str) {
		let refund = self
			.refunds
			.iter_mut()
			.find(|held| held["id"] == id)
			.unwrap();
		refund["status"] = json!("failed");
		refund["failure_reason"] = json!("expired_or_canceled_card");
		let refund = refund.clone();
		let payment = self
			.payments
			.iter_mut()
			.find(|held| held["id"] == refund["payment_intent"])
			.unwrap();
		let charge = &mut payment["latest_charge"];
		let left = charge["amount_refunded"].as_i64().unwrap()
			- refund["amount"].as_i64().unwrap();
		charge["amount_refunded"] = json!(left);
		charge["refunded"] = json!(false);
		self.tell("refund.failed", refund);
	}

	fn remove(&mut self, path: &[&str]) -> Answer {
		let ["webhook_endpoints", id] = path else {
			return Err(Refused::missing("route", &path.join("/")));
		};
		Self::found(&self.endpoints, "webhook endpoint", id)?;
		self.endpoints.retain(|endpoint| endpoint["id"] != *id);
		Ok(json!({ "id": id, "object": "webhook_endpoint", "deleted": true }))
	}

	fn answer(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		// 1. the key, and the version every request names
		let header = |name: &str| parts.headers.first_raw(name);
		if header("authorization") != Some(&format!("Bearer {KEY}")) {
			return Err(MockStripe::unauthorized());
		}
		assert_eq!(header("stripe-version"), Some(StripeAccount::VERSION));
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let ["v1", path @ ..] = path.as_slice() else {
			return Err(Refused::missing("route", &path.join("/")));
		};
		match parts.method().as_str() {
			"GET" => return self.read(path, parts.url().params()),
			"DELETE" => return self.remove(path),
			_ => {}
		}
		// 2. a form, answered again for a key seen, a refusal too, and refused
		// with another
		// (https://docs.stripe.com/api/idempotent_requests)
		assert_eq!(
			header("content-type").and_then(|kind| kind.split(';').next()),
			Some("application/x-www-form-urlencoded")
		);
		let body = core::str::from_utf8(body).unwrap();
		let key = header("idempotency-key").unwrap_or_default().to_string();
		let asked = format!("{} {body}", path.join("/"));
		match self.keys.get(&key) {
			Some((same, 200, answer)) if *same == asked => Ok(answer.clone()),
			Some((same, status, refusal)) if *same == asked => {
				Err(Refused(*status, refusal.clone()))
			}
			Some(_) => Err(Refused(
				400,
				json!({ "error": {
					"message": "Keys for idempotent requests can only be used \
						with the same parameters they were first used with.",
					"type": "idempotency_error",
				}}),
			)),
			None => {
				let answer =
					self.write(path, &RequestParams::parse_query(body));
				let saved = match &answer {
					Ok(body) => Some((200, body.clone())),
					// "If incoming parameters fail validation [..] we don't
					// save the idempotent result"
					Err(Refused(_, body))
						if body["error"]["code"] == "parameter_unknown" =>
					{
						None
					}
					Err(Refused(status, body)) => Some((*status, body.clone())),
				};
				if let Some((status, body)) = saved {
					self.keys.insert(key, (asked, status, body));
				}
				answer
			}
		}
	}
}

impl MockStripe {
	fn books(&self) -> MutexGuard<'_, MockBooks> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By the example of a refused key in
	/// [Authentication](https://docs.stripe.com/api/authentication), the ends of
	/// it quoted.
	fn unauthorized() -> Refused {
		Refused(
			401,
			json!({ "error": {
				"message": "Invalid API Key provided: rk_test_****_key",
				"type": "invalid_request_error",
			}}),
		)
	}

	/// `event` as [Stripe signs it](https://docs.stripe.com/webhooks/signature),
	/// `ago` seconds ago.
	fn delivery(event: &Json, secret: &str, ago: i64) -> Request {
		let (body, time) = (event.to_string(), now() - ago);
		let sign = |secret: &str| {
			digest_ext::to_hex(&HmacSha256::sign(
				secret.as_bytes(),
				format!("{time}.{body}").as_bytes(),
			))
		};
		let signature = format!(
			"t={time},v1={},v0={}",
			sign(secret),
			// "ignore all schemes that aren't v1"
			sign("another"),
		);
		Request::post("https://us.example.com/changes/hook/stripe")
			.with_header_raw("stripe-signature", &signature)
			.with_content_type(MediaType::Json)
			.with_body(body)
	}
}

impl VendorMock for MockStripe {
	fn install(&self, app: &mut App) { app.add_plugins(StripePlugin); }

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
			// "The API key doesn't have permissions to perform the request."
			MockRefusal::RefusedScope => Refused(
				403,
				json!({ "error": {
					"message": "The provided key 'rk_test_****_key' does not \
						have the required permissions for this endpoint.",
					"type": "invalid_request_error",
				}}),
			),
			MockRefusal::Forbidden => {
				Refused::new(403, "action_blocked", "This action is blocked.")
			}
			// by <https://docs.stripe.com/rate-limits>, which says no time
			MockRefusal::Throttled { .. } => {
				return Refused::new(429, "rate_limit", "Too many requests.")
					.response()
					.with_header("stripe-rate-limited-reason", "endpoint-rate")
					.xsome();
			}
			MockRefusal::QuotaSpent => return None,
			MockRefusal::NotFound => Refused::missing("object", "mock"),
			MockRefusal::CursorExpired => {
				Refused(400, Refused::missing("event", "evt_mock").1)
			}
			MockRefusal::Unavailable => {
				Refused(503, json!({ "error": { "type": "api_error" } }))
			}
		}
		.response()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut books = self.books();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"payments" => {
					let id = books.id("pi");
					let payment = MockBooks::payment(&id, now());
					books.payments.push(payment.clone());
					books.tell("payment_intent.created", payment);
				}
				"catalog" => {
					let id = books.id("prod");
					let product = MockBooks::product(&id, now());
					books.products.push(product.clone());
					books.tell("product.created", product);
				}
				_ => {
					let id = books.id("cus");
					let customer = MockBooks::customer(&id, now());
					books.customers.push(customer.clone());
					books.tell("customer.created", customer);
				}
			},
			MockEvent::Changes { .. } => {
				let customer = books.customers[0].clone();
				books.tell("customer.updated", customer);
			}
			// by <https://docs.stripe.com/api/customers/delete>
			MockEvent::Vanishes { .. } => {
				let customer = books.customers[0].clone();
				books.customers[0] = json!({
					"id": customer["id"],
					"object": "customer",
					"deleted": true,
				});
				books.tell("customer.deleted", customer);
			}
		}
	}
}

mod test {
	use super::*;

	/// An account of the mock, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<StripeAccount bx:ref="shop" name="shop" secret="stripe"
				hook_secret="stripe-hook"/>
			<Stripe account=$entity:shop {product}/>"#
		)
	}

	fn transport(mock: &MockStripe) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("stripe", KEY)
			.with_secret("stripe-hook", HOOK_KEY)
	}

	fn payment(index: usize) -> PaymentId {
		PaymentId::parse(&format!("pi_mock{index:04}")).unwrap()
	}

	fn usd(minor_units: i64) -> Money {
		Money::from_minor_units(minor_units, Currency::parse("USD").unwrap())
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_payments() {
		let mock = MockStripe::default();
		let (links, bank) = (mock.clone(), mock.clone());
		let ids = PaymentMockIds {
			payments: (0..MANY).map(payment).collect(),
			paid: payment(1),
			held: Some(payment(3)),
			order: None,
			fail_refund: Some(FailMockRefund::new(move |id| {
				bank.books().fail_refund(id)
			})),
			links: Some(PaymentMockLinks {
				made: Arc::new(move |asked| {
					let price = asked.price.minor_units().to_string();
					let is_as_asked = |form: &&RequestParams| {
						[
							("metadata[reference]", asked.reference.as_str()),
							(
								"payment_intent_data[metadata][reference]",
								asked.reference.as_str(),
							),
							(
								"line_items[0][price_data][product_data][name]",
								asked.name.as_str(),
							),
							("line_items[0][price_data][unit_amount]", &price),
							("line_items[0][price_data][currency]", "usd"),
							("line_items[0][quantity]", "1"),
						]
						.iter()
						.all(|(key, value)| form.get(key) == Some(value))
					};
					links.books().links.iter().filter(is_as_asked).count()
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
	async fn keeps_a_catalog() {
		let product = |index: usize| {
			CatalogProductId::parse(&format!("prod_mock{index:02}")).unwrap()
		};
		let ids = CatalogMockIds {
			products: (0..PRODUCTS).map(product).collect(),
			product: product(0),
			price: usd(1_000),
			varied: (product(1), 3),
			withdrawn: Some(product(PRODUCTS - 1)),
		};
		transport(&MockStripe::default())
			.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
				let catalog = scene.handle::<Catalog>().await?;
				Catalog::run(catalog, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let contact = |index: usize| {
			ContactId::parse(&format!("cus_mock{index:04}")).unwrap()
		};
		let ids = ContactMockIds {
			contacts: (0..MANY).map(contact).collect(),
			archived: None,
			contact: contact(1),
			email: "Person1@Example.com".into(),
			details: ContactDetails {
				display_name: Some("Wren Hill".into()),
				email: Some("wren@example.com".into()),
				phone: Some("+1 555 0100".into()),
				company_name: Some("Maple Florists".into()),
				custom_fields: [("desk".into(), Value::Str("4".into()))].into(),
				..default()
			},
		};
		transport(&MockStripe::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		transport(&MockStripe::default())
			.run(
				&scene(r#"watch=["payments", "catalog", "contacts"]"#),
				async move |scene| {
					let checks = ChangeChecks::new(&scene.mock);
					for resource in ["payments", "catalog", "contacts"] {
						let feed = scene.feed(resource).await?;
						checks.feed(&feed).await?;
					}
					OK
				},
			)
			.await
			.unwrap();
	}

	/// Each state of a payment is told apart, and what was captured is what
	/// was paid.
	#[beet::test]
	async fn reads_each_state() {
		transport(&MockStripe::default())
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				for (index, status, amount) in [
					(1, PaymentStatus::Paid, 5_000),
					(3, PaymentStatus::Authorized, 5_000),
					(4, PaymentStatus::Failed, 5_000),
					(5, PaymentStatus::Canceled, 5_000),
					(6, PaymentStatus::Paid, 4_000),
				] {
					let read = payments.get(payment(index)).await?.unwrap();
					(read.status, read.amount).xpect_eq((status, usd(amount)));
					read.is_test.xpect_true();
				}
				let buyer = payments.get(payment(1)).await?.unwrap().buyer;
				buyer.xpect_eq(Buyer {
					contact: Some(ContactId::parse("cus_mock0001")?),
					name: Some("Wren Hill".into()),
					email: Some("wren@example.com".into()),
				});
				OK
			})
			.await
			.unwrap();
	}

	/// A refund made elsewhere between the read and the act is found by the
	/// refusal.
	#[beet::test]
	async fn says_what_another_refunded() {
		let mock = MockStripe::default();
		let client = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let stripe = scene
					.world()
					.with_state::<Query<&StripeClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				client.books().payments[1]["latest_charge"]["amount_refunded"] =
					json!(5_000);
				stripe
					.send_refund(
						RefundRequest {
							payment: payment(1),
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
						found: usd(5_000),
					}));
				OK
			})
			.await
			.unwrap();
	}

	/// A refund held for a reviewer may still be made, so it is not said to
	/// have failed.
	#[beet::test]
	async fn says_a_refund_waits_for_approval() {
		let mock = MockStripe::default();
		mock.books().needs_approval = true;
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let stripe = scene
					.world()
					.with_state::<Query<&StripeClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let err = stripe
					.send_refund(
						RefundRequest {
							payment: payment(1),
							amount: usd(1_000),
							refunded_before: usd(0),
						},
						CallToken::mint(),
					)
					.await
					.unwrap_err();
				let failure = &err.downcast_ref::<ApiError>().unwrap().failure;
				failure.kind.xpect_eq(ApiFailureKind::OutcomeUnknown);
				failure.message.as_str().xpect_contains("approves it");
				OK
			})
			.await
			.unwrap();
	}

	/// More than a page of customers at one address, found by the list in the
	/// case given and by the search in any other.
	#[beet::test]
	async fn finds_every_page_of_an_address() {
		let mock = MockStripe::default();
		for index in 0..150 {
			let mut customer = MockBooks::customer(
				&format!("cus_many{index:04}"),
				now() - DAY,
			);
			customer["email"] = json!("Many@Example.com");
			mock.books().customers.push(customer);
		}
		transport(&mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let stripe = scene
					.world()
					.with_state::<Query<&StripeClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				for email in ["Many@Example.com", "MANY@example.com"] {
					stripe
						.find_by_email(email.into())
						.await?
						.len()
						.xpect_eq(150);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A key that may do anything never leaves, and is named in no error.
	#[beet::test]
	async fn refuses_an_unrestricted_key() {
		MockTransport::new(MockStripe::default())
			.with_secret("stripe", "sk_test_mock_whole")
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				payments
					.get(payment(1))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no restricted key")
					.xnot()
					.xpect_contains("sk_test");
				scene.mock.calls().len().xpect_eq(0);
				OK
			})
			.await
			.unwrap();
	}

	/// One deleted is nobody, and a field that is no text is refused.
	#[beet::test]
	async fn forgets_a_customer_deleted() {
		transport(&MockStripe::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let first = ContactId::parse("cus_mock0000")?;
				contacts.get(first.clone()).await?.xpect_some();
				scene.mock.happen(MockEvent::Vanishes {
					resource: "contacts".into(),
				});
				contacts.get(first).await?.xpect_none();
				let sent = scene.mock.calls().len();
				contacts
					.create(
						ContactDetails {
							custom_fields: [("vip".into(), Value::Bool(true))]
								.into(),
							..default()
						},
						CallToken::mint(),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("`vip` is no text");
				scene.mock.calls().len().xpect_eq(sent);
				OK
			})
			.await
			.unwrap();
	}

	/// A payment whole, less what its buyer pays by.
	#[beet::test]
	async fn shows_a_payment_without_its_secret() {
		let markup = format!(
			"<Router>{}</Router>",
			scene(r#"verbs=["stripe/payment"]"#)
		);
		transport(&MockStripe::default())
			.run(&markup, async move |scene| {
				let router = scene
					.world()
					.with_state::<Query<Entity, With<Router>>, _>(|routers| {
						routers.iter().next()
					})
					.await
					.unwrap();
				let shown = scene
					.world()
					.entity(router)
					.exchange(Request::get("stripe/payment/pi_mock0004"))
					.await
					.into_result()
					.await?
					.text()
					.await?;
				shown
					.xpect_contains("insufficient_funds")
					.xnot()
					.xpect_contains("secret");
				OK
			})
			.await
			.unwrap();
	}

	/// The last event is let go of after 30 days, and what came since is told
	/// all the same.
	#[beet::test]
	async fn reads_on_from_an_event_let_go() {
		let mock = MockStripe::default();
		let books = mock.clone();
		let arrives = MockEvent::Arrives {
			resource: "contacts".into(),
		};
		mock.happen(arrives.clone());
		transport(&mock)
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let feed = scene.feed("contacts").await?;
				feed.pass().await?.landed.xpect_eq(0);
				books.books().events.clear();
				// more than a page of them
				for _ in 0..150 {
					scene.mock.happen(arrives.clone());
				}
				feed.pass().await?.landed.xpect_eq(150);
				// and more than a page after an event it has
				for _ in 0..250 {
					scene.mock.happen(arrives.clone());
				}
				feed.pass().await?.landed.xpect_eq(400);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockStripe::default();
		let event = mock
			.books()
			.tell("customer.updated", json!({ "id": "cus_mock0001" }));
		transport(&mock)
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let hook = scene.hook().await?;
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockStripe::delivery(&event, HOOK_KEY, 0),
						old: Some(MockStripe::delivery(
							&event, HOOK_KEY, 3_600,
						)),
					})
					.await
			})
			.await
			.unwrap();
	}

	/// What is both delivered and polled is told once.
	#[beet::test]
	async fn tells_a_delivery_and_its_event_once() {
		let mock = MockStripe::default();
		let books = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["contacts"]"#), async move |scene| {
				let feed = scene.feed("contacts").await?;
				feed.pass().await?;
				let event = books
					.books()
					.tell("customer.updated", json!({ "id": "cus_mock0001" }));
				let hook = scene.hook().await?;
				let (parts, body) =
					MockStripe::delivery(&event, HOOK_KEY, 0).into_parts();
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

	/// An endpoint made here is the only one at its address, and its deliveries
	/// are proven by the secret Stripe said once.
	#[beet::test]
	async fn registers_an_endpoint() {
		let mock = MockStripe::default();
		let books = mock.clone();
		let markup = r#"<StripeAccount bx:ref="shop" name="shop" secret="stripe"/>
			<Stripe account=$entity:shop watch=["contacts"]/>"#;
		transport(&mock)
			.run(markup, async move |scene| {
				let hook = scene.hook().await?;
				let url =
					Url::parse("https://us.example.com/changes/hook/stripe")?;
				let other = Url::parse("https://eu.example.com/hook")?;
				for url in [&other, &url, &url] {
					hook.hook
						.register(url.clone(), hook.minted.clone())
						.await?
						.xpect_none();
				}
				let endpoints = books.books().endpoints.clone();
				endpoints.len().xpect_eq(2);
				let secret = endpoints[1]["secret"].as_str().unwrap();
				let event = books
					.books()
					.tell("customer.updated", json!({ "id": "cus_mock0001" }));
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockStripe::delivery(&event, secret, 0),
						old: None,
					})
					.await?;
				// this address is ended, and no other
				hook.hook.unregister(url).await?;
				let left = books.books().endpoints.clone();
				left.len().xpect_eq(1);
				left[0]["url"].xpect_eq(json!("https://eu.example.com/hook"));
				OK
			})
			.await
			.unwrap();
	}

	/// A key with no permission for its account is good and names nobody.
	#[beet::test]
	async fn checks_a_key_that_names_nobody() {
		transport(&MockStripe::default())
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let account = scene
					.world()
					.with_state::<Query<&VendorAccount>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				let named = account.check().await?;
				(named.id, named.name).xpect_eq((
					Some("acct_mock".into()),
					Some("Maple Florists".into()),
				));
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::RefusedScope));
				let unnamed = account.check().await?;
				(unnamed.id, unnamed.name).xpect_eq((None, None));
				OK
			})
			.await
			.unwrap();
	}
}
