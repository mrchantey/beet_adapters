//! The shop, and how it answers.
use crate::prelude::*;
use base64::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const DAY: i64 = 24 * 60 * 60;
const KEY: &str = "ck_beetmania";
pub const SECRET: &str = "cs_beetmania";
/// How many products, orders and customers there are, over three pages each.
pub const MANY: u64 = 230;
pub const PRODUCTS: u64 = 1_000;
pub const VARIATIONS: u64 = 2_000;
pub const ORDERS: u64 = 3_000;
pub const CUSTOMERS: u64 = 7_000;
/// How many variations the varied product has, over two pages.
pub const VARIED: u64 = 130;

/// A product, each amount as it was typed and each time in seconds.
#[derive(Debug, Clone)]
pub struct MockProduct {
	pub id: u64,
	pub name: String,
	pub kind: &'static str,
	pub status: &'static str,
	pub price: String,
	pub modified: i64,
	/// `None` where nobody counts it.
	pub stock: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct MockOrder {
	pub id: u64,
	pub status: String,
	pub created: i64,
	pub modified: i64,
	pub paid: Option<i64>,
	/// In cents.
	pub total: i64,
	/// Zero for a guest.
	pub customer: u64,
	pub method: &'static str,
	/// A name, a product, a variation and how many.
	pub lines: Vec<(String, u64, u64, u64)>,
	/// An id, cents, and whether its gateway gave them back.
	pub refunds: Vec<(u64, i64, bool)>,
	/// The cents its gateway sent the buyer, whatever was removed since.
	pub paid_back: i64,
}

#[derive(Debug, Clone)]
pub struct MockCustomer {
	pub id: u64,
	pub email: String,
	pub first_name: String,
	pub last_name: String,
	pub company: String,
	pub phone: String,
	pub role: &'static str,
	pub created: i64,
	pub modified: Option<i64>,
	pub meta: Vec<(u64, String, Json)>,
}

#[derive(Clone)]
pub struct MockWooCommerce(Arc<Mutex<MockShop>>);

pub struct MockShop {
	pub products: Vec<MockProduct>,
	pub orders: Vec<MockOrder>,
	pub customers: Vec<MockCustomer>,
	pub webhooks: Vec<Json>,
	/// Whether the key's user is an administrator, who alone is shown meta
	/// data.
	pub is_admin: bool,
	/// Whether something in the shop drops the rows to leave out, which would
	/// be paged without end.
	pub ignores_exclude: bool,
	last_id: u64,
}

/// A status, headers and body.
type Answer = (StatusCode, Vec<(&'static str, String)>, Json);

/// By `wc_rest_prepare_date_response`, which writes no offset.
pub fn wire_time(secs: i64) -> String {
	Timestamp::from_secs(secs)
		.format_iso8601_secs()
		.trim_end_matches('Z')
		.into()
}

/// A filter's time in UTC, `dates_are_gmt` having been said, and one with an
/// offset being read as the site's own in some versions.
fn read_time(params: &RequestParams, name: &str) -> Option<i64> {
	let text = params.get(name)?;
	assert_eq!(params.get("dates_are_gmt"), Some("true"));
	assert!(!text.ends_with('Z'), "`{text}` says its offset");
	Timestamp::parse_iso8601(&format!("{text}Z"))
		.expect("rest_invalid_param")
		.secs()
		.xsome()
}

/// Cents by [`wc_format_decimal`](https://woocommerce.github.io/code-reference/files/woocommerce-includes-wc-formatting-functions.html),
/// to as many places as `dp` asks for, the shop's own two by default.
fn amount(cents: i64, params: &RequestParams) -> String {
	let places = params
		.get("dp")
		.map(|places| places.parse::<usize>().unwrap())
		.unwrap_or(2);
	format!(
		"{}.{:02}{}",
		cents / 100,
		cents % 100,
		"0".repeat(places - 2)
	)
}

fn error(status: u16, code: &str, message: &str) -> Answer {
	let body = json!({
		"code": code,
		"message": message,
		"data": { "status": status },
	});
	(StatusCode::new(status), Vec::new(), body)
}

/// One whose status is no part of an object, so is answered as a `500`.
fn bare_error(data: u16, code: &str, message: &str) -> Answer {
	let body = json!({ "code": code, "message": message, "data": data });
	(StatusCode::INTERNAL_SERVER_ERROR, Vec::new(), body)
}

fn invalid_id(kind: &str) -> Answer {
	error(
		404,
		&format!("woocommerce_rest_{kind}_invalid_id"),
		"Invalid ID.",
	)
}

fn ok(body: Json) -> Answer { (StatusCode::OK, Vec::new(), body) }

/// Only the fields named, by
/// [`_fields`](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/#_fields).
fn only(value: Json, fields: &[&str]) -> Json {
	match value {
		Json::Array(items) => {
			items.into_iter().map(|item| only(item, fields)).collect()
		}
		Json::Object(object) => object
			.into_iter()
			.filter(|(key, _)| fields.contains(&key.as_str()))
			.collect(),
		other => other,
	}
}

/// Rows, each with the id and time they are walked by.
struct Rows(Vec<(u64, i64, Json)>);

impl Rows {
	/// By `prepare_objects_query` and `get_items`: a page past the last is
	/// empty, and the count is of every page.
	fn page(mut self, params: &RequestParams) -> Answer {
		let number = |name: &str, default: usize| {
			params
				.get(name)
				.map(|text| text.parse().unwrap())
				.unwrap_or(default)
		};
		let per_page = number("per_page", 10);
		if !(1..=100).contains(&per_page) {
			return error(
				400,
				"rest_invalid_param",
				"Invalid parameter(s): per_page",
			);
		}
		match params.get("orderby").unwrap_or("date") {
			"id" => self.0.sort_by_key(|(id, ..)| *id),
			"date" | "modified" => {
				self.0.sort_by_key(|(id, time, _)| (*time, *id))
			}
			other => panic!("the mock sorts by no `{other}`"),
		}
		if params.get("order") != Some("asc") {
			self.0.reverse();
		}
		let exclude = params
			.get("exclude")
			.map(|ids| ids.split(',').collect::<Vec<_>>())
			.unwrap_or_default();
		self.0
			.retain(|(id, ..)| !exclude.contains(&id.to_string().as_str()));
		let total = self.0.len();
		let offset = (number("page", 1) - 1) * per_page;
		let headers = vec![
			("x-wp-total", total.to_string()),
			("x-wp-totalpages", total.div_ceil(per_page).to_string()),
		];
		let rows = self
			.0
			.into_iter()
			.skip(offset)
			.take(per_page)
			.map(|(.., row)| row)
			.collect();
		(StatusCode::OK, headers, rows)
	}
}

/// Whether a row passes the filters by time, each past it and not at it.
fn is_in_time(params: &RequestParams, created: i64, modified: i64) -> bool {
	let after = |name: &str, time: i64| {
		read_time(params, name).is_none_or(|after| time > after)
	};
	let before = |name: &str, time: i64| {
		read_time(params, name).is_none_or(|before| time < before)
	};
	after("after", created)
		&& before("before", created)
		&& after("modified_after", modified)
		&& before("modified_before", modified)
}

impl MockProduct {
	fn json(&self) -> Json {
		json!({
			"id": self.id,
			"name": self.name,
			"type": self.kind,
			"status": self.status,
			"date_created_gmt": wire_time(self.modified),
			"date_modified_gmt": wire_time(self.modified),
			"sku": format!("SKU-{}", self.id),
			"price": self.price,
			"parent_id": 0,
			"manage_stock": self.stock.is_some(),
			"stock_quantity": self.stock,
			"stock_status": "instock",
		})
	}
}

/// A variation of the second product, the first open to any size.
fn variation(index: u64) -> Json {
	json!({
		"id": VARIATIONS + index,
		"name": format!("Blue {index}, M"),
		"type": "variation",
		"status": "publish",
		"date_modified_gmt": wire_time(Timestamp::now().secs()),
		"parent_id": PRODUCTS + 1,
		"sku": "",
		"price": "19.95",
		"manage_stock": "parent",
		"stock_quantity": -2,
		"stock_status": "onbackorder",
		"attributes": [
			{ "id": 6, "name": "Color", "option": format!("Blue {index}") },
			{ "id": 7, "name": "Size", "option": if index == 0 { "" } else { "M" } },
		],
	})
}

impl MockOrder {
	fn json(&self, params: &RequestParams) -> Json {
		json!({
			"id": self.id,
			"parent_id": 0,
			"number": self.id.to_string(),
			"status": self.status,
			"currency": "AUD",
			"date_created_gmt": wire_time(self.created),
			"date_modified_gmt": wire_time(self.modified),
			"date_paid_gmt": self.paid.map(wire_time),
			"total": amount(self.total, params),
			"customer_id": self.customer,
			"billing": {
				"first_name": "Wren",
				"last_name": "O&#039;Hill",
				"company": "",
				"email": "wren@example.com",
				"phone": "",
			},
			"payment_method": self.method,
			"line_items": self
				.lines
				.iter()
				.map(|(name, product, variation, quantity)| json!({
					"name": name,
					"product_id": product,
					"variation_id": variation,
					"quantity": quantity,
				}))
				.collect::<Json>(),
			"refunds": self
				.refunds
				.iter()
				.map(|(id, cents, _)| json!({
					"id": id,
					"reason": "",
					"total": format!("-{}", amount(*cents, params)),
				}))
				.collect::<Json>(),
		})
	}

	fn remaining(&self) -> i64 {
		self.total - self.refunds.iter().map(|(_, cents, _)| cents).sum::<i64>()
	}
}

impl MockCustomer {
	fn json(&self, is_admin: bool) -> Json {
		let mut json = json!({
			"id": self.id,
			"email": self.email,
			"first_name": self.first_name,
			"last_name": self.last_name,
			"role": self.role,
			"username": format!("person{}", self.id),
			"billing": {
				"first_name": "",
				"last_name": "",
				"company": self.company,
				"email": "",
				"phone": self.phone,
			},
			"date_created_gmt": wire_time(self.created),
			"date_modified_gmt": self.modified.map(wire_time),
		});
		if is_admin {
			json["meta_data"] = self
				.meta
				.iter()
				.map(
					|(id, key, value)| json!({ "id": id, "key": key, "value": value }),
				)
				.collect();
		}
		json
	}

	/// By `update_customer_meta_fields`, each kept as text without tags.
	fn write(&mut self, body: &Json, is_admin: bool, last_id: &mut u64) {
		let billing = &body["billing"];
		for (field, value) in [
			(&mut self.email, &body["email"]),
			(&mut self.first_name, &body["first_name"]),
			(&mut self.last_name, &body["last_name"]),
			(&mut self.company, &billing["company"]),
			(&mut self.phone, &billing["phone"]),
		] {
			if let Some(text) = value.as_str() {
				*field = text.trim().into();
			}
		}
		for entry in body["meta_data"].as_array().into_iter().flatten() {
			let key = entry["key"].as_str().unwrap();
			// left out, and nothing said of it
			if !is_admin || key.starts_with('_') {
				continue;
			}
			let value = entry["value"].clone();
			let row = self.meta.iter().position(|(id, held, _)| {
				match entry["id"].as_u64() {
					Some(asked) => *id == asked,
					None => held == key,
				}
			});
			match (row, value.is_null()) {
				(Some(row), true) => {
					self.meta.remove(row);
				}
				(Some(row), false) => self.meta[row].2 = value,
				(None, true) => {}
				(None, false) => {
					*last_id += 1;
					self.meta.push((*last_id, key.into(), value));
				}
			}
		}
		self.modified = Timestamp::now().secs().xsome();
	}
}

impl Default for MockWooCommerce {
	/// The first of each are those the tests name, the rest alike, and the last
	/// order changed over a year ago.
	fn default() -> Self {
		let now = Timestamp::now().secs();
		let time = |index: u64| now - 3 * DAY - index as i64 * 600;
		let products = (0..MANY)
			.map(|index| MockProduct {
				id: PRODUCTS + index,
				name: match index {
					0 => "Pen &amp; Ink".into(),
					_ => format!("Product {index}"),
				},
				kind: match index {
					1 | 6 => "variable",
					4 => "grouped",
					_ => "simple",
				},
				status: match index {
					2 => "draft",
					3 => "private",
					_ => "publish",
				},
				price: match index {
					0 => "12.5",
					5 => "",
					_ => "10.00",
				}
				.into(),
				modified: time(index),
				stock: (index == 0).then_some(12),
			})
			.collect();
		let orders = (0..MANY)
			.map(|index| {
				let (status, is_paid) = match index {
					2 => ("cancelled", false),
					3 => ("on-hold", false),
					5 => ("pending", false),
					6 => ("failed", false),
					7 => ("checkout-draft", false),
					4 | 9 => ("completed", true),
					8 => ("completed", false),
					10 => ("refunded", true),
					11 => ("packed", true),
					_ => ("processing", true),
				};
				MockOrder {
					id: ORDERS + index,
					status: status.into(),
					created: time(index),
					modified: time(index) + 60,
					paid: is_paid.then(|| time(index) + 30),
					total: match index {
						8 => 0,
						_ => 5_000,
					},
					customer: match index {
						0 => CUSTOMERS + 1,
						_ => 0,
					},
					method: match index {
						12 => "bacs",
						13 => "closed_down",
						_ => "stripe",
					},
					lines: match index {
						0 => vec![
							(
								"Notebook - Blue 1, M".into(),
								PRODUCTS + 1,
								VARIATIONS + 1,
								2,
							),
							("Pen &amp; Ink".into(), PRODUCTS, 0, 2),
							("Something gone".into(), 0, 0, 1),
						],
						1 => (0..45)
							.map(|line| (format!("Pen {line}"), PRODUCTS, 0, 1))
							.collect(),
						_ => vec![("Pen".into(), PRODUCTS, 0, 1)],
					},
					refunds: match index {
						9 => vec![(9_009, 500, false)],
						10 => vec![(9_010, 5_000, true)],
						_ => Vec::new(),
					},
					paid_back: 0,
				}
			})
			.collect::<Vec<_>>()
			.xtap(|orders| {
				let mut old = orders[20].clone();
				old.id = ORDERS - 1;
				old.created = now - 400 * DAY;
				old.modified = old.created + 60;
				orders.push(old);
			});
		let customers = (0..MANY)
			.map(|index| MockCustomer {
				id: CUSTOMERS + index,
				email: format!("Person{index}@example.com"),
				first_name: "Person".into(),
				last_name: index.to_string(),
				company: String::new(),
				phone: String::new(),
				role: "customer",
				created: time(index),
				modified: (index % 2 == 0).then(|| time(index) + 60),
				meta: Vec::new(),
			})
			.collect::<Vec<_>>()
			.xtap(|customers| {
				// who works there, and is no customer
				let mut admin = customers[0].clone();
				admin.id = 1;
				admin.email = "admin@example.com".into();
				admin.role = "administrator";
				customers.push(admin);
			});
		Self(Arc::new(Mutex::new(MockShop {
			products,
			orders,
			customers,
			webhooks: Vec::new(),
			is_admin: true,
			ignores_exclude: false,
			last_id: 10_000,
		})))
	}
}

impl MockWooCommerce {
	pub fn shop(&self) -> MutexGuard<'_, MockShop> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By `WC_Webhook::deliver` and `generate_signature`.
	pub fn delivery(topic: &str, secret: &str, body: Json) -> Request {
		let (resource, event) = topic.split_once('.').unwrap();
		let body = body.to_string();
		let signature = BASE64_STANDARD
			.encode(HmacSha256::sign(secret.as_bytes(), body.as_bytes()));
		Request::post("https://us.example.com/changes/hook/woocommerce")
			.with_content_type(MediaType::Json)
			.with_header_raw("x-wc-webhook-source", "https://shop.example.com/")
			.with_header_raw("x-wc-webhook-topic", topic)
			.with_header_raw("x-wc-webhook-resource", resource)
			.with_header_raw("x-wc-webhook-event", event)
			.with_header_raw("x-wc-webhook-signature", &signature)
			.with_header_raw("x-wc-webhook-id", "142")
			.with_header_raw("x-wc-webhook-delivery-id", "1c1d9fef")
			.with_body(body)
	}

	/// By `WC_Webhook::deliver_ping`, a form nothing signs.
	pub fn ping() -> Request {
		Request::post("https://us.example.com/changes/hook/woocommerce")
			.with_header_raw(
				"content-type",
				"application/x-www-form-urlencoded",
			)
			.with_body("webhook_id=142")
	}

	/// An order as its webhook posts it.
	pub fn order(&self, id: u64) -> Json {
		let shop = self.shop();
		shop.orders
			.iter()
			.find(|order| order.id == id)
			.unwrap()
			.json(&default())
	}
}

impl MockShop {
	/// As a gateway does that hears a refund it took was turned away, and as a
	/// person may once it was paid.
	pub fn remove_refund(&mut self, id: &str) {
		let id = id.parse::<u64>().unwrap();
		for order in &mut self.orders {
			order.refunds.retain(|(refund, ..)| *refund != id);
		}
	}

	fn next_id(&mut self) -> u64 {
		self.last_id += 1;
		self.last_id
	}

	/// By `get_items`, a status of `any` leaving out the trash.
	fn list_products(&self, params: &RequestParams) -> Answer {
		assert_eq!(params.get("status"), Some("any"));
		self.products
			.iter()
			.filter(|product| product.status != "trash")
			.filter(|product| {
				is_in_time(params, product.modified, product.modified)
			})
			.map(|product| (product.id, product.modified, product.json()))
			.collect::<Vec<_>>()
			.xmap(Rows)
			.page(params)
	}

	/// A product, or a variation, which answers to its own id here.
	fn product(&self, id: &str) -> Answer {
		let id = id.parse::<u64>().unwrap();
		if (VARIATIONS..VARIATIONS + VARIED).contains(&id) {
			return ok(variation(id - VARIATIONS));
		}
		match self.products.iter().find(|product| product.id == id) {
			Some(product) => ok(product.json()),
			None => invalid_id("product"),
		}
	}

	fn list_orders(&self, params: &RequestParams) -> Answer {
		assert_eq!(params.get("status"), Some("any"));
		let by_modified = params.get("orderby") == Some("modified");
		self.orders
			.iter()
			.filter(|order| order.status != "trash")
			.filter(|order| is_in_time(params, order.created, order.modified))
			.map(|order| {
				let time = match by_modified {
					true => order.modified,
					false => order.created,
				};
				(order.id, time, order.json(params))
			})
			.collect::<Vec<_>>()
			.xmap(Rows)
			.page(params)
	}

	/// By `wc_create_refund`, a gateway asked before anything is kept.
	fn refund(
		&mut self,
		id: &str,
		body: &Json,
		params: &RequestParams,
	) -> Answer {
		let refund = self.next_id();
		let Some(order) = self
			.orders
			.iter_mut()
			.find(|order| order.id.to_string() == id)
		else {
			return bare_error(
				404,
				"woocommerce_rest_invalid_order_id",
				"Invalid order ID.",
			);
		};
		let cents = Decimal::parse(body["amount"].as_str().unwrap())
			.unwrap()
			.millionths() as i64
			/ 10_000;
		let failed = |message: &str| {
			bare_error(
				500,
				"woocommerce_rest_cannot_create_order_refund",
				message,
			)
		};
		if cents < 0 || cents > order.remaining() {
			return failed("Invalid refund amount.");
		}
		let is_paid_back = body["api_refund"] == true;
		if is_paid_back && order.method != "stripe" {
			return failed(
				"The payment gateway for this order does not support automatic \
				 refunds.",
			);
		}
		order.refunds.push((refund, cents, is_paid_back));
		if is_paid_back {
			order.paid_back += cents;
		}
		if order.remaining() == 0 {
			order.status = "refunded".into();
		}
		order.modified = Timestamp::now().secs();
		let answer = json!({
			"id": refund,
			"amount": amount(cents, params),
			"refunded_payment": is_paid_back,
		});
		(StatusCode::CREATED, Vec::new(), answer)
	}

	/// By `prepare_object_for_response`.
	fn read_refund(
		&self,
		id: &str,
		refund: &str,
		params: &RequestParams,
	) -> Answer {
		let order = self.orders.iter().find(|order| order.id.to_string() == id);
		let Some(order) = order else {
			return bare_error(
				404,
				"woocommerce_rest_invalid_order_id",
				"Invalid order ID.",
			);
		};
		match order
			.refunds
			.iter()
			.find(|(held, ..)| held.to_string() == refund)
		{
			Some((id, cents, is_paid_back)) => ok(json!({
				"id": id,
				"amount": amount(*cents, params),
				"refunded_payment": is_paid_back,
			})),
			None => bare_error(
				404,
				"woocommerce_rest_invalid_order_refund_id",
				"Invalid order refund ID.",
			),
		}
	}

	/// By `get_items`, an address searched for whole and in either case.
	fn list_customers(&self, params: &RequestParams) -> Answer {
		assert_eq!(params.get("orderby"), Some("id"));
		let role = params.get("role").unwrap_or("customer");
		let email = params.get("email").map(str::to_lowercase);
		if email.as_ref().is_some_and(|email| !email.contains('@')) {
			return error(
				400,
				"rest_invalid_param",
				"Invalid parameter(s): email",
			);
		}
		self.customers
			.iter()
			.filter(|customer| role == "all" || customer.role == role)
			.filter(|customer| {
				email
					.as_ref()
					.is_none_or(|email| customer.email.to_lowercase() == *email)
			})
			.map(|customer| {
				(customer.id, customer.created, customer.json(self.is_admin))
			})
			.collect::<Vec<_>>()
			.xmap(Rows)
			.page(params)
	}

	fn customer(&mut self, id: &str) -> Option<&mut MockCustomer> {
		self.customers
			.iter_mut()
			.find(|customer| customer.id.to_string() == id)
	}

	fn has_email(&self, email: &str) -> bool {
		self.customers.iter().any(|customer| {
			customer.email.to_lowercase() == email.to_lowercase()
		})
	}

	/// By `create_item` and
	/// [`wc_create_new_customer`](https://woocommerce.github.io/code-reference/files/woocommerce-includes-wc-user-functions.html).
	fn create_customer(&mut self, body: &Json) -> Answer {
		let Some(email) = body["email"].as_str() else {
			return error(
				400,
				"rest_missing_callback_param",
				"Missing parameter(s): email",
			);
		};
		if self.has_email(email) {
			return error(
				400,
				"registration-error-email-exists",
				"An account is already registered with your email address. \
				 <a href=\"#\" class=\"showlogin\">Please log in.</a>",
			);
		}
		let mut customer = MockCustomer {
			id: self.next_id(),
			email: String::new(),
			first_name: String::new(),
			last_name: String::new(),
			company: String::new(),
			phone: String::new(),
			role: "customer",
			created: Timestamp::now().secs(),
			modified: None,
			meta: Vec::new(),
		};
		customer.write(body, self.is_admin, &mut self.last_id);
		let answer = customer.json(self.is_admin);
		self.customers.push(customer);
		(StatusCode::CREATED, Vec::new(), answer)
	}

	/// By `update_item`, for which an address in another case is somebody's.
	fn update_customer(&mut self, id: &str, body: &Json) -> Answer {
		let is_admin = self.is_admin;
		let mut last_id = self.last_id;
		let email = body["email"].as_str().map(String::from);
		let is_held = email.as_ref().is_some_and(|email| self.has_email(email));
		let Some(customer) = self.customer(id) else {
			return error(
				400,
				"woocommerce_rest_invalid_id",
				"Invalid resource ID.",
			);
		};
		if is_held && email.is_some_and(|email| email != customer.email) {
			return error(
				400,
				"woocommerce_rest_customer_invalid_email",
				"Email address is invalid.",
			);
		}
		customer.write(body, is_admin, &mut last_id);
		let answer = customer.json(is_admin);
		self.last_id = last_id;
		ok(answer)
	}

	/// By `create_item`, `update_item` and `delete_item`, a secret never
	/// answered.
	fn webhook(
		&mut self,
		method: HttpMethod,
		id: Option<&str>,
		params: &RequestParams,
		body: impl FnOnce() -> Json,
	) -> Answer {
		let index = self
			.webhooks
			.iter()
			.position(|hook| Some(hook["id"].to_string().as_str()) == id);
		match (method, id, index) {
			(HttpMethod::Get, None, _) => self
				.webhooks
				.iter()
				.map(|hook| (hook["id"].as_u64().unwrap(), 0, hook.clone()))
				.collect::<Vec<_>>()
				.xmap(Rows)
				.page(params),
			(HttpMethod::Post, None, _) => {
				let mut hook = body();
				hook["id"] = self.next_id().into();
				hook["status"] = "active".into();
				self.webhooks.push(hook.clone());
				(StatusCode::CREATED, Vec::new(), hook)
			}
			(HttpMethod::Put, Some(_), Some(index)) => {
				for (key, value) in body().as_object().unwrap() {
					self.webhooks[index][key] = value.clone();
				}
				ok(self.webhooks[index].clone())
			}
			(HttpMethod::Put, Some(_), None) => error(
				400,
				"woocommerce_rest_shop_webhook_invalid_id",
				"ID is invalid.",
			),
			(HttpMethod::Delete, Some(_), _)
				if params.get("force") != Some("true") =>
			{
				error(
					501,
					"woocommerce_rest_trash_not_supported",
					"Webhooks do not support trashing.",
				)
			}
			(HttpMethod::Delete, Some(_), Some(index)) => {
				ok(self.webhooks.remove(index))
			}
			_ => invalid_id("shop_webhook"),
		}
	}

	fn answer(&mut self, parts: &RequestParts, body: &[u8]) -> Answer {
		// by `perform_basic_authentication`
		let pair = BASE64_STANDARD.encode(format!("{KEY}:{SECRET}"));
		let is_signed_in = parts.headers.first_raw("authorization")
			== Some(format!("Basic {pair}").as_str());
		if !is_signed_in {
			return error(
				401,
				"woocommerce_rest_cannot_view",
				"Sorry, you cannot list resources.",
			);
		}
		let path = parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let Some(path) = path.strip_prefix(["wp-json", "wc", "v3"].as_slice())
		else {
			return error(
				404,
				"rest_no_route",
				"No route was found matching the URL and request method.",
			);
		};
		let mut params = parts.url().params().clone();
		if self.ignores_exclude {
			params.remove("exclude");
		}
		let params = &params;
		let json = || serde_json::from_slice::<Json>(body).unwrap();
		match (*parts.method(), path) {
			(HttpMethod::Get, ["data", "currencies", "current"]) => ok(json!({
				"code": "AUD",
				"name": "Australian dollar",
				"symbol": "&#36;",
			})),
			(HttpMethod::Get, ["payment_gateways", method]) => match *method {
				"stripe" => ok(json!({
					"id": "stripe",
					"method_supports": ["products", "refunds"],
				})),
				"bacs" => ok(json!({
					"id": "bacs",
					"method_supports": ["products"],
				})),
				_ => error(
					404,
					"woocommerce_rest_payment_gateway_invalid",
					"Resource does not exist.",
				),
			},
			(HttpMethod::Get, ["products"]) => self.list_products(params),
			(HttpMethod::Get, ["products", id]) => self.product(id),
			(HttpMethod::Get, ["products", id, "variations"]) => {
				let count = match *id == (PRODUCTS + 1).to_string() {
					true => VARIED,
					false => 0,
				};
				(0..count)
					.map(|index| (VARIATIONS + index, 0, variation(index)))
					.collect::<Vec<_>>()
					.xmap(Rows)
					.page(params)
			}
			(HttpMethod::Get, ["orders"]) => self.list_orders(params),
			(HttpMethod::Get, ["orders", id]) => {
				match self
					.orders
					.iter()
					.find(|order| order.id.to_string() == *id)
				{
					Some(order) => ok(order.json(params)),
					None => invalid_id("shop_order"),
				}
			}
			(HttpMethod::Post, ["orders", id, "refunds"]) => {
				self.refund(id, &json(), params)
			}
			(HttpMethod::Get, ["orders", id, "refunds", refund]) => {
				self.read_refund(id, refund, params)
			}
			(HttpMethod::Get, ["customers"]) => self.list_customers(params),
			(HttpMethod::Post, ["customers"]) => self.create_customer(&json()),
			(HttpMethod::Get, ["customers", id]) => {
				let is_admin = self.is_admin;
				match self.customer(id) {
					Some(customer) => ok(customer.json(is_admin)),
					None => error(
						404,
						"woocommerce_rest_invalid_id",
						"Invalid resource ID.",
					),
				}
			}
			(HttpMethod::Put, ["customers", id]) => {
				self.update_customer(id, &json())
			}
			(method, ["webhooks"]) => self.webhook(method, None, params, json),
			(method, ["webhooks", id]) => {
				self.webhook(method, Some(id), params, json)
			}
			(method, path) => panic!("the mock has no {method} {path:?}"),
		}
	}

	fn response((status, headers, body): Answer) -> Response {
		headers.into_iter().fold(
			Response::from_status(status)
				.with_header("content-type", "application/json; charset=UTF-8")
				.with_body(body.to_string()),
			|response, (name, value)| response.with_header(name, &value),
		)
	}
}

impl VendorMock for MockWooCommerce {
	fn install(&self, app: &mut App) { app.add_plugins(WooCommercePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let (status, headers, body) = this.shop().answer(&parts, &body);
			let body = match parts.url().params().get("_fields") {
				Some(fields) if status.is_success() => {
					only(body, &fields.split(',').collect::<Vec<_>>())
				}
				_ => body,
			};
			MockShop::response((status, headers, body)).xok()
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		// by [`WC_REST_Authentication`](https://woocommerce.github.io/code-reference/classes/WC-REST-Authentication.html)
		let of_key = |message: &str| {
			error(401, "woocommerce_rest_authentication_error", message)
		};
		match refusal {
			MockRefusal::LapsedToken => of_key("Consumer secret is invalid."),
			MockRefusal::RefusedScope => {
				of_key("The API key provided does not have write permissions.")
			}
			MockRefusal::Forbidden => error(
				403,
				"woocommerce_rest_cannot_view",
				"Sorry, you cannot view this resource.",
			),
			MockRefusal::NotFound => {
				let path = request.path();
				match path.iter().any(|segment| segment == "customers") {
					true => error(
						404,
						"woocommerce_rest_invalid_id",
						"Invalid resource ID.",
					),
					false => invalid_id("shop_order"),
				}
			}
			// by [`_json_wp_die_handler`](https://developer.wordpress.org/reference/functions/_json_wp_die_handler/)
			MockRefusal::Unavailable => error(
				500,
				"internal_server_error",
				"<p>There has been a critical error on this website.</p>",
			),
			// it documents no limit, and a page is a time or a number, neither
			// of which lapses
			MockRefusal::Throttled { .. }
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xmap(MockShop::response)
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut shop = self.shop();
		let now = Timestamp::now().secs();
		let id = shop.next_id();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"catalog" => {
					let mut product = shop.products[20].clone();
					(product.id, product.modified) = (id, now);
					shop.products.push(product);
				}
				"contacts" => {
					let mut customer = shop.customers[20].clone();
					customer.id = id;
					customer.email = format!("person{id}@example.com");
					(customer.created, customer.modified) = (now, None);
					shop.customers.push(customer);
				}
				_ => {
					let mut order = shop.orders[20].clone();
					(order.id, order.created) = (id, now);
					(order.modified, order.paid) = (now, Some(now));
					shop.orders.push(order);
				}
			},
			MockEvent::Changes { resource } => match resource.as_str() {
				"catalog" => shop.products[0].modified = now,
				"contacts" => shop.customers[0].modified = Some(now),
				_ => shop.orders[0].modified = now,
			},
			MockEvent::Vanishes { .. } => {
				panic!("no feed here tells what is gone")
			}
		}
	}
}
