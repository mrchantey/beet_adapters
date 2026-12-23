//! [`MockSquarespace`], one site.
//!
//! Written from the schemas and examples of the
//! [Commerce APIs](https://developers.squarespace.com/commerce-apis/overview),
//! each cited where it is answered.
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

pub const SITE: &str = "5f8d0d55b54764421b7156aa";
/// How many there are of each thing.
pub const MANY: usize = 120;
/// How many contacts, more fitting on a page.
pub const PEOPLE: usize = 510;
pub const DAY: i64 = 24 * 60 * 60 * 1_000;

/// A clone is the same site.
#[derive(Clone)]
pub struct MockSquarespace(Arc<Mutex<MockSite>>);

pub struct MockSite {
	/// Each as its own listing answers it.
	pub products: Vec<Json>,
	pub orders: Vec<Json>,
	pub documents: Vec<Json>,
	pub contacts: Vec<Json>,
	/// Whether its cursors lead nowhere new.
	pub is_circling: bool,
	/// Every cursor told: what was asked, and the last row told.
	cursors: Vec<(String, Vec<(String, String)>, (i64, String))>,
}

type Refused = (u16, &'static str, Option<&'static str>, &'static str);
type Answer = std::result::Result<(u16, Json), Refused>;

const MISSING: Refused = (404, "INVALID_REQUEST_ERROR", None, "Not found.");
const INVALID: Refused = (
	400,
	"INVALID_REQUEST_ERROR",
	Some("INVALID_ARGUMENT"),
	"The request is not valid.",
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

/// Dollars by cents, written as its examples have it.
fn usd(cents: i64) -> Json {
	json!({ "currency": "USD", "value": cents as f64 / 100. })
}

/// The id of the row of this number, of the shape its own have.
pub fn id(kind: &str, index: usize) -> String {
	format!("{kind:0<4}0000000000000000{index:04}")
}

pub const PRODUCT: &str = "aaaa";
pub const VARIANT: &str = "bbbb";
pub const ORDER: &str = "cccc";
pub const DOCUMENT: &str = "dddd";
pub const PAYMENT: &str = "eeee";
pub const CONTACT: &str = "ffff";
const ENABLED: &str = "111100000000000000000001";
const DISABLED: &str = "111100000000000000000002";

impl MockSite {
	fn new() -> Self {
		let mut this = Self {
			products: Vec::new(),
			orders: Vec::new(),
			documents: Vec::new(),
			contacts: Vec::new(),
			is_circling: false,
			cursors: Vec::new(),
		};
		// one a day, the last of them yesterday
		let made = |index: usize| now() - (MANY - index) as i64 * DAY;
		for index in 0..MANY {
			this.sell(made(index));
			this.order(made(index));
		}
		for index in 0..PEOPLE {
			this.meet(index);
		}
		// one bought long ago, whose payment is not kept
		this.order(now() - 500 * DAY);
		this.documents.pop();
		this
	}

	/// By [List products](https://developers.squarespace.com/commerce-apis/products).
	pub fn sell(&mut self, changed: i64) {
		let index = self.products.len();
		let pricing = |cents: i64| {
			json!({
				"basePrice": usd(cents),
				"onSale": false,
				// said even where there is no sale
				"salePrice": usd(0),
			})
		};
		let variant = |variant: usize, attributes: Json| {
			json!({
				"id": id(VARIANT, index * 10 + variant),
				"sku": match variant { 0 => json!("SQ-1"), _ => Json::Null },
				"attributes": attributes,
				"pricing": pricing(1_250),
				"stock": { "quantity": 5, "unlimited": false },
				"image": null,
			})
		};
		let mut product = json!({
			"id": id(PRODUCT, index),
			"type": "PHYSICAL",
			"name": format!("Paper {index}"),
			"description": "<p>Paper.</p>",
			"url": "https://shop.example.com/store/p/paper",
			"urlSlug": "paper",
			"isVisible": true,
			"storePageId": ENABLED,
			"tags": [],
			"images": null,
			"createdOn": time(changed),
			"modifiedOn": time(changed),
			"variantAttributes": [],
			"variants": [variant(0, json!({}))],
		});
		let change = match index {
			1 => json!({
				"variantAttributes": ["Size", "Color"],
				"variants": (0..4)
					.map(|count| variant(count, json!({
						"Color": (["Red", "Blue"][count % 2]),
						"Size": (["S", "M"][count / 2]),
					})))
					.collect::<Vec<_>>(),
			}),
			2 => json!({ "isVisible": false }),
			3 => json!({ "storePageId": DISABLED }),
			// by the product of its kind alone, there being no variant
			4 => json!({
				"type": "DIGITAL",
				"digitalGood": { "id": "good", "filename": "paper.pdf" },
				"pricing": {
					"basePrice": usd(2_000),
					"onSale": true,
					"salePrice": usd(1_500),
				},
				"variants": null,
				"variantAttributes": null,
			}),
			5 => json!({
				"type": "GIFT_CARD",
				"variants": [
					{ "id": id(VARIANT, 50),
						"pricing": { "basePrice": usd(2_500) } },
					{ "id": id(VARIANT, 51),
						"pricing": { "basePrice": usd(5_000) } },
				],
			}),
			_ => json!({}),
		};
		Self::merge(&mut product, change);
		self.products.push(product);
	}

	/// An order and its document, by
	/// [Retrieve an order](https://developers.squarespace.com/commerce-apis/orders)
	/// and [Retrieve transactions](https://developers.squarespace.com/commerce-apis/transactions).
	pub fn order(&mut self, changed: i64) {
		let index = self.orders.len();
		let line = |variant: Json, name: &str, options: Json, quantity: i64| {
			json!({
				"id": "565c8f3da7c8a3cf71d5fd0a",
				"lineItemType": "PHYSICAL_PRODUCT",
				"variantId": variant,
				"productId": id(PRODUCT, 0),
				"productName": name,
				"variantOptions": options,
				"quantity": quantity,
				"sku": null,
				"unitPricePaid": usd(1_250),
				"customizations": null,
				"imageUrl": null,
			})
		};
		let blue = json!([
			{ "optionName": "Size", "value": "S" },
			{ "optionName": "Color", "value": "Blue" },
		]);
		let mut order = json!({
			"id": id(ORDER, index),
			"orderNumber": (index + 1).to_string(),
			"createdOn": time(changed - DAY),
			"modifiedOn": time(changed),
			"channel": "web",
			"testmode": false,
			"customerId": id(CONTACT, 1),
			"customerEmail": "wren@example.com",
			"billingAddress": {
				"firstName": "Wren", "lastName": "Hill",
				"address1": "1 Smith St", "address2": null,
				"city": "Wollongong", "state": "NSW",
				"countryCode": "AU", "postalCode": "2500",
				"phone": "0255501234",
			},
			"shippingAddress": null,
			"fulfillmentStatus": "FULFILLED",
			"paymentState": "PAID",
			"lineItems": [
				line(json!(id(VARIANT, 11)), "Paper 1", blue, 2),
				line(json!(id(VARIANT, 0)), "Paper 0", json!([]), 1),
			],
			"grandTotal": usd(5_000),
			"refundedTotal": usd(0),
		});
		let change = match index {
			1 => json!({ "lineItems": (0..45)
				.map(|count| {
					let name = format!("Card {count}");
					line(json!(null), &name, Json::Null, 1)
				})
				.collect::<Vec<_>>()
			}),
			2 => json!({
				"fulfillmentStatus": "CANCELED", "paymentState": "REFUNDED",
				"refundedTotal": usd(5_000),
			}),
			3 => json!({
				"fulfillmentStatus": "PENDING", "paymentState": "AUTHORIZED",
			}),
			4 => json!({
				"fulfillmentStatus": "PENDING",
				"paymentState": "PARTIALLY_PAID",
			}),
			5 => json!({ "testmode": true }),
			6 => json!({
				"fulfillmentStatus": "PENDING", "paymentState": "FAILED",
			}),
			7 => json!({
				"fulfillmentStatus": "PENDING", "paymentState": "NOT_CHARGED",
			}),
			8 => json!({
				"paymentState": "NOT_CHARGED", "grandTotal": usd(0),
			}),
			// the state is of any refund at all
			9 => json!({
				"paymentState": "REFUNDED", "refundedTotal": usd(500),
			}),
			10 => json!({ "paymentState": "PENDING" }),
			11 => json!({
				"fulfillmentStatus": "ON_HOLD", "paymentState": "DISPUTED",
			}),
			12 => json!({ "lineItems": [{
				"lineItemType": "DIGITAL_PRODUCT",
				"variantId": null,
				"productId": id(PRODUCT, 4),
				"productName": "Paper 4",
				"variantOptions": null,
				"quantity": 1,
			}]}),
			_ => json!({}),
		};
		Self::merge(&mut order, change);
		self.orders.push(order);
		let payment = |count: usize, cents: i64, refunded: i64, paid: i64| {
			json!({
				"id": id(PAYMENT, index * 10 + count),
				"amount": usd(cents),
				"refundedAmount": usd(refunded),
				"netAmount": usd(cents - refunded),
				"creditCardType": "VISA",
				"provider": "STRIPE",
				"refunds": [],
				"processingFees": [],
				"giftCardId": null,
				"paidOn": time(paid),
				"externalTransactionId": "ch_mock",
				"externalTransactionProperties": [],
				"externalCustomerId": null,
			})
		};
		let payments = match index {
			2 => vec![payment(0, 5_000, 5_000, changed)],
			// only what was taken is here
			3 | 6 | 7 | 8 | 10 => Vec::new(),
			// a deposit, and the first of its installments
			4 => vec![
				payment(0, 1_000, 0, changed - 30 * DAY),
				payment(1, 2_000, 0, changed),
			],
			9 => vec![payment(0, 5_000, 500, changed - 3 * DAY)],
			_ => vec![payment(0, 5_000, 0, changed)],
		};
		let is_donation = index == 13;
		self.documents.push(json!({
			"id": id(DOCUMENT, index),
			"createdOn": time(changed - 30 * DAY),
			"modifiedOn": time(changed),
			"customerEmail": "wren@example.com",
			"salesOrderId": match is_donation {
				true => Json::Null,
				false => json!(id(ORDER, index)),
			},
			"voided": index == 2,
			"totalSales": usd(5_000),
			"total": usd(5_000),
			"payments": payments,
			"salesLineItems": [],
			"discounts": [],
			"shippingLineItems": [],
			"paymentGatewayError": null,
		}));
	}

	/// By [Retrieve a contact](https://developers.squarespace.com/commerce-apis/contacts).
	fn meet(&mut self, index: usize) {
		let made = now() - PEOPLE.saturating_sub(index) as i64 * DAY / 2;
		let contact = json!({
			"id": id(CONTACT, index),
			"firstName": format!("Given {index}"),
			"lastName": format!("Family {index}"),
			"locale": "en-AU",
			"createdOn": time(made),
			"primaryEmail": {
				"email": format!("Person{index}@Example.com"),
				"createdOn": time(made),
				"acceptsMarketing": match index % 3 {
					0 => Self::marketing(false, None, None),
					1 => Self::marketing(true, Some(made), None),
					_ => Self::marketing(false, Some(made), Some(made + DAY / 4)),
				},
			},
			"defaultShippingAddress": match index {
				1 => json!({
					"id": "5f8d0d55b54764421b7156ab",
					"defaultShipping": true,
					"address": {
						"firstName": "Wren", "lastName": "Hill",
						"line1": "1 Smith St", "line2": null,
						"city": "Wollongong", "region": "NSW",
						"postalCode": "2500", "countryCode": "AU",
						"phoneNumber": "0255501234",
					},
				}),
				_ => Json::Null,
			},
		});
		self.contacts.push(contact);
	}

	fn marketing(
		accepts: bool,
		joined: Option<i64>,
		left: Option<i64>,
	) -> Json {
		json!({
			"acceptsMarketing": accepts,
			"joinedOn": joined.map(time),
			"leftOn": left.map(time),
		})
	}

	/// Set whether they may be mailed as the site does, dating the change.
	pub fn mail(contact: &mut Json, accepts: bool) {
		let held = &mut contact["primaryEmail"]["acceptsMarketing"];
		if held["acceptsMarketing"] == accepts {
			return;
		}
		held["acceptsMarketing"] = json!(accepts);
		held[match accepts {
			true => "joinedOn",
			false => "leftOn",
		}] = json!(time(now()));
	}

	fn merge(row: &mut Json, change: Json) {
		for (key, value) in change.as_object().unwrap() {
			row[key] = value.clone();
		}
	}

	/// A page of `rows`, after `cursor` where one is said, by its
	/// [pagination](https://developers.squarespace.com/commerce-apis/making-requests).
	fn page(
		&mut self,
		name: &str,
		asked: Vec<(String, String)>,
		size: usize,
		rows: Vec<Json>,
		changed: &str,
		after: Option<(i64, String)>,
	) -> Json {
		let key = |row: &Json| {
			(
				millis(&row[changed]),
				row["id"].as_str().unwrap().to_string(),
			)
		};
		let mut rows = rows;
		rows.sort_by_key(key);
		let mut rows = rows
			.into_iter()
			.filter(|row| after.as_ref().is_none_or(|after| key(row) > *after))
			.collect::<Vec<_>>();
		let has_more = rows.len() > size;
		rows.truncate(size);
		let cursor = has_more.then(|| {
			if self.is_circling && !self.cursors.is_empty() {
				return "cursor-0".to_string();
			}
			self.cursors.push((
				name.into(),
				asked,
				rows.last().map(key).unwrap(),
			));
			format!("cursor-{}", self.cursors.len() - 1)
		});
		json!({
			name: rows,
			"pagination": {
				"hasNextPage": has_more,
				"nextPageCursor": cursor,
				"nextPageUrl": cursor.map(|cursor| {
					format!("https://api.squarespace.com/?cursor={cursor}")
				}),
			},
		})
	}

	/// What a cursor was told with, which nothing else is asked beside.
	fn resume(
		&self,
		name: &str,
		asked: Vec<(String, String)>,
	) -> std::result::Result<
		(Vec<(String, String)>, Option<(i64, String)>),
		Refused,
	> {
		let cursor = asked.iter().find(|(key, _)| key == "cursor");
		let Some((_, cursor)) = cursor else {
			return Ok((asked, None));
		};
		if asked.len() > 1 {
			return Err(INVALID);
		}
		cursor
			.strip_prefix("cursor-")
			.and_then(|index| index.parse::<usize>().ok())
			.and_then(|index| self.cursors.get(index))
			.filter(|(held, ..)| held == name)
			.map(|(_, asked, after)| (asked.clone(), Some(after.clone())))
			.ok_or(INVALID)
	}

	/// A listing by when each last changed, both ends of the range or neither.
	fn list(&mut self, name: &str, params: &RequestParams) -> Answer {
		let asked = params
			.iter()
			.map(|entry| {
				let value = params.get(&entry.key).unwrap_or_default();
				(entry.key.to_string(), value.to_string())
			})
			.collect::<Vec<_>>();
		let (asked, after) = self.resume(name, asked)?;
		let get = |key: &str| {
			asked
				.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.as_str())
		};
		let bound = |key: &str| get(key).map(|text| millis(&json!(text)));
		let (since, until) = (bound("modifiedAfter"), bound("modifiedBefore"));
		if since.is_some() != until.is_some() {
			return Err(INVALID);
		}
		let states = get("paymentStates")
			.unwrap_or("NOT_CHARGED,AUTHORIZED,PAID,REFUNDED")
			.split(',')
			.map(str::to_string)
			.collect::<Vec<_>>();
		let of_order = get("orderId").map(str::to_string);
		let rows = match name {
			"products" => &self.products,
			"result" => &self.orders,
			_ => &self.documents,
		}
		.iter()
		.filter(|row| {
			let changed = millis(&row["modifiedOn"]);
			// a state it does not document is beyond its own filter
			let state = row["paymentState"].as_str();
			since.is_none_or(|since| changed > since)
				&& until.is_none_or(|until| changed < until)
				&& state.is_none_or(|state| {
					state == "DISPUTED"
						|| states.iter().any(|held| held == state)
				}) && of_order
				.as_ref()
				.is_none_or(|order| row["salesOrderId"] == *order)
		})
		.cloned()
		.collect();
		Ok((200, self.page(name, asked, 50, rows, "modifiedOn", after)))
	}

	/// Several by their ids, all of them missing where one is.
	fn several(rows: &[Json], name: &str, ids: &str) -> Answer {
		ids.split(',')
			.map(|id| rows.iter().find(|row| row["id"] == id).cloned())
			.collect::<Option<Vec<_>>>()
			.map(|rows| (200, json!({ name: rows })))
			.ok_or(MISSING)
	}

	/// By [Retrieve specific inventory](https://developers.squarespace.com/commerce-apis/inventory),
	/// which counts what is sent or served.
	fn stock(&self, variant: &str) -> Answer {
		self.products
			.iter()
			.filter(|product| product["type"] == "PHYSICAL")
			.flat_map(|product| product["variants"].as_array().unwrap())
			.find(|held| held["id"] == variant)
			.map(|held| {
				(
					200,
					json!({ "inventory": [{
						"variantId": variant,
						"sku": held["sku"],
						"descriptor": "Paper",
						"quantity": held["stock"]["quantity"],
						"isUnlimited": held["stock"]["unlimited"],
					}]}),
				)
			})
			.ok_or((
				404,
				"INVALID_REQUEST_ERROR",
				Some("INVALID_ARGUMENT"),
				"Not found.",
			))
	}

	fn is_held(&self, email: &str, by_other_than: Option<&str>) -> bool {
		self.contacts.iter().any(|contact| {
			let held = contact["primaryEmail"]["email"].as_str().unwrap();
			held.eq_ignore_ascii_case(email)
				&& by_other_than != contact["id"].as_str()
		})
	}

	/// The [contacts](https://developers.squarespace.com/commerce-apis/contacts).
	fn people(
		&mut self,
		method: &str,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> Answer {
		const DUPLICATE: Refused = (
			409,
			"CONFLICT",
			Some("DUPLICATE_USER_CONFLICT"),
			"A contact with this email already exists.",
		);
		match (method, path) {
			("GET", []) => {
				let size = params.get("pageSize").unwrap().parse().unwrap();
				let cursor = params.get("cursor").map(str::to_string);
				self.search("", size, cursor)
			}
			("POST", ["query"]) => self.search(
				body["searchString"].as_str().unwrap(),
				body["pageSize"].as_u64().unwrap() as usize,
				body["cursor"].as_str().map(str::to_string),
			),
			("GET", [id]) => self
				.contacts
				.iter()
				.find(|contact| contact["id"] == *id)
				.map(|contact| (200, json!({ "contact": contact })))
				.ok_or(MISSING),
			("POST", []) => {
				let email = &body["primaryEmail"];
				let is_whole = ["firstName", "lastName", "locale"]
					.iter()
					.all(|key| body[key].is_string())
					&& email["email"].is_string();
				if !is_whole {
					return Err(INVALID);
				}
				if self.is_held(email["email"].as_str().unwrap(), None) {
					return Err(DUPLICATE);
				}
				let index = self.contacts.len();
				self.meet(index);
				let contact = self.contacts.last_mut().unwrap();
				for key in ["firstName", "lastName", "locale"] {
					contact[key] = body[key].clone();
				}
				contact["createdOn"] = json!(time(now()));
				contact["primaryEmail"] = json!({
					"email": email["email"],
					"createdOn": time(now()),
					"acceptsMarketing": Self::marketing(false, None, None),
				});
				Self::mail(contact, email["acceptsMarketing"] == true);
				Ok((201, json!({ "contact": contact })))
			}
			("PATCH", [id]) => {
				let email = body["primaryEmail"]["email"].as_str();
				if email.is_some_and(|email| self.is_held(email, Some(*id))) {
					return Err(DUPLICATE);
				}
				let contact = self
					.contacts
					.iter_mut()
					.find(|contact| contact["id"] == *id)
					.ok_or(MISSING)?;
				for (key, value) in body.as_object().unwrap() {
					match key.as_str() {
						"primaryEmail" => {
							if let Some(email) = email {
								contact[key]["email"] = json!(email);
							}
							if let Some(accepts) =
								value["acceptsMarketing"].as_bool()
							{
								Self::mail(contact, accepts);
							}
						}
						"firstName" | "lastName" if value.is_string() => {
							contact[key] = value.clone()
						}
						_ => return Err(INVALID),
					}
				}
				Ok((200, json!({ "contact": contact })))
			}
			_ => Err(MISSING),
		}
	}

	/// Those whose names or address contain `text`, in any case.
	fn search(
		&mut self,
		text: &str,
		size: usize,
		cursor: Option<String>,
	) -> Answer {
		if !(1..=1_000).contains(&size) {
			return Err(INVALID);
		}
		let after = match cursor {
			Some(cursor) => {
				self.resume("contacts", vec![("cursor".into(), cursor)])?.1
			}
			None => None,
		};
		let text = text.to_lowercase();
		let rows = self
			.contacts
			.iter()
			.filter(|contact| {
				[
					&contact["firstName"],
					&contact["lastName"],
					&contact["primaryEmail"]["email"],
				]
				.iter()
				.any(|held| {
					held.as_str().unwrap().to_lowercase().contains(&text)
				})
			})
			.cloned()
			.collect();
		let asked = Vec::new();
		Ok((
			200,
			self.page("contacts", asked, size, rows, "createdOn", after),
		))
	}

	fn answer(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		let header = |name: &str| parts.headers.first_raw(name);
		if !header("authorization")
			.is_some_and(|header| header.starts_with("Bearer "))
		{
			return Err((
				401,
				"AUTHORIZATION_ERROR",
				None,
				"You are not authorized to do that.",
			));
		}
		assert_eq!(header("user-agent"), Some("beet_adapters"));
		let url = parts.url();
		assert_eq!(url.host(), Some("api.squarespace.com"));
		let path = url.path().iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let method = parts.method().as_str();
		// a change is said to be one
		let expected = match method {
			"PATCH" => Some("application/merge-patch+json"),
			"POST" => Some("application/json"),
			_ => None,
		};
		assert_eq!(header("content-type"), expected);
		let body = serde_json::from_slice::<Json>(body).unwrap_or_default();
		let params = url.params();
		match (method, path.as_slice()) {
			// https://developers.squarespace.com/commerce-apis/retrieve-basic-site-info
			("GET", ["1.0", "authorization", "website"]) => Ok((
				200,
				json!({
					"id": SITE,
					"siteId": "paper-shop",
					"title": "Paper Shop",
					"url": "https://shop.example.com",
					"currency": "USD",
					"language": "en-US",
					"timeZone": "America/New_York",
				}),
			)),
			// https://developers.squarespace.com/commerce-apis/website-overview
			("GET", ["1.0", "commerce", "store_pages"]) => Ok((
				200,
				json!({
					"storePages": [
						{ "id": ENABLED, "title": "Store", "isEnabled": true,
							"urlSlug": "store" },
						{ "id": DISABLED, "title": "Old", "isEnabled": false,
							"urlSlug": "old" },
					],
					"pagination": {
						"hasNextPage": false, "nextPageCursor": null,
						"nextPageUrl": null,
					},
				}),
			)),
			("GET", ["v2", "commerce", "products"]) => {
				self.list("products", params)
			}
			("GET", ["v2", "commerce", "products", ids]) => {
				Self::several(&self.products, "products", ids)
			}
			("GET", ["1.0", "commerce", "orders"]) => {
				self.list("result", params)
			}
			("GET", ["1.0", "commerce", "orders", id]) => self
				.orders
				.iter()
				.find(|order| order["id"] == *id)
				.map(|order| (200, order.clone()))
				.ok_or(MISSING),
			("GET", ["1.0", "commerce", "transactions"]) => {
				self.list("documents", params)
			}
			("GET", ["1.0", "commerce", "transactions", ids]) => {
				Self::several(&self.documents, "documents", ids)
			}
			("GET", ["1.0", "commerce", "inventory", ids]) => self.stock(ids),
			(_, ["v1", "contacts", path @ ..]) => {
				self.people(method, path, params, &body)
			}
			_ => Err(MISSING),
		}
	}
}

impl Default for MockSquarespace {
	fn default() -> Self { Self(Arc::new(Mutex::new(MockSite::new()))) }
}

impl MockSquarespace {
	pub fn site(&self) -> MutexGuard<'_, MockSite> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// By [Error objects](https://developers.squarespace.com/commerce-apis/responses-error-handling).
	fn refused((status, kind, subtype, message): Refused) -> Response {
		Response::from_status_body(
			StatusCode::new(status),
			json!({
				"type": kind,
				"subtype": subtype,
				"message": message,
				"details": null,
				"contextId": "RUPSUSPOW",
			})
			.to_string(),
			MediaType::Json,
		)
	}
}

impl VendorMock for MockSquarespace {
	fn install(&self, app: &mut App) { app.add_plugins(SquarespacePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.site().answer(&parts, &body) {
				Ok((status, answer)) => Response::from_status_body(
					StatusCode::new(status),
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
			// a throttle names no time and lasts a
			// [minute](https://developers.squarespace.com/commerce-apis/rate-limits),
			// the header standing in for a wait a test can sit out
			MockRefusal::Throttled { wait } => {
				return Self::refused((
					429,
					"TOO_MANY_REQUESTS",
					None,
					"Too many requests.",
				))
				.with_header(
					"retry-after",
					&wait.as_secs_f64().ceil().to_string(),
				)
				.xsome();
			}
			MockRefusal::LapsedToken => (
				401,
				"AUTHORIZATION_ERROR",
				None,
				"You are not authorized to do that.",
			),
			MockRefusal::RefusedScope => (
				403,
				"AUTHORIZATION_ERROR",
				Some("MISSING_SCOPE"),
				"The key does not have the permission.",
			),
			MockRefusal::Forbidden => (
				403,
				"AUTHORIZATION_ERROR",
				Some("FORBIDDEN_RESOURCE"),
				"The resource is not this site's.",
			),
			MockRefusal::NotFound => MISSING,
			MockRefusal::Unavailable => (
				503,
				"SERVICE_UNAVAILABLE",
				None,
				"The service is unavailable.",
			),
			// it has no quota, and a cursor is not said to lapse
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		})
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut site = self.site();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"catalog" => site.sell(now()),
				"subscriptions" => {
					// known already, and joining now
					let contact =
						site.contacts
							.iter_mut()
							.find(|contact| {
								let held = &contact["primaryEmail"]["acceptsMarketing"];
								held["joinedOn"].is_null()
							})
							.unwrap();
					MockSite::mail(contact, true);
				}
				_ => site.order(now()),
			},
			MockEvent::Changes { .. } => {
				site.orders[20]["modifiedOn"] = json!(time(now()));
			}
			MockEvent::Vanishes { .. } => {}
		}
	}
}
