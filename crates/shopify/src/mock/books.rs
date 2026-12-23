//! [`MockShopify`], what the shop holds and how it answers.
use super::graph::*;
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

/// The app's client secret, which signs its webhooks too.
pub const SECRET: &str = "mock-shopify-client-secret";
pub const HOST: &str = "wren-hill.myshopify.com";
/// How many orders and products make three pages of fifty.
pub const MANY: usize = 105;
/// How many customers make three pages of a hundred.
pub const CUSTOMERS: usize = 205;
const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

/// A clone is the same shop.
#[derive(Clone, Default)]
pub struct MockShopify(Arc<Mutex<MockBooks>>);

/// What the shop holds, a list within an object as `{"$list": [..]}`, which is
/// answered a page at a time.
pub struct MockBooks {
	pub products: Vec<Json>,
	pub orders: Vec<Json>,
	pub refunds: Vec<Json>,
	pub customers: Vec<Json>,
	pub webhooks: Vec<Json>,
	/// The fields the app is not approved for.
	pub hidden: Vec<&'static str>,
	/// The next mutation is saved and then answered with a server error.
	pub breaks_next_write: bool,
	/// Each idempotency key, the refund it came with and what was answered.
	keys: HashMap<String, (Json, Json)>,
	/// How many ids have been made.
	made: usize,
}

/// A top level error, by
/// [status and error codes](https://shopify.dev/docs/api/admin-graphql/2026-10#status-and-error-codes).
fn error(message: &str, code: &str) -> Json {
	json!({ "message": message, "extensions": { "code": code } })
}

/// A mutation's own errors.
fn refused(field: Json, message: &str) -> Json {
	json!([{ "field": field, "message": message }])
}

fn now() -> i64 { Timestamp::now().secs() }

fn iso(secs: i64) -> String { Timestamp::from_secs(secs).format_iso8601_secs() }

fn list(items: impl IntoIterator<Item = Json>) -> Json {
	json!({ "$list": items.into_iter().collect::<Vec<_>>() })
}

fn items(list: &mut Json) -> &mut Vec<Json> {
	list["$list"].as_array_mut().expect("no list there")
}

pub fn gid(kind: &str, id: impl core::fmt::Display) -> String {
	format!("gid://shopify/{kind}/{id}")
}

/// By [`MoneyBag`](https://shopify.dev/docs/api/admin-graphql/2026-10/objects/MoneyBag),
/// the shop's own money another than its buyer's.
fn money(minor_units: i64) -> Json {
	let amount = format!("{}.{:02}", minor_units / 100, minor_units % 100);
	json!({
		"presentmentMoney": { "amount": amount, "currencyCode": "USD" },
		"shopMoney": { "amount": "1.00", "currencyCode": "AUD" },
	})
}

fn minor_units(amount: &str) -> i64 {
	let (whole, part) = amount.split_once('.').unwrap_or((amount, "0"));
	let part = format!("{part:0<2}");
	assert!(part[2..].bytes().all(|digit| digit == b'0'));
	whole.parse::<i64>().unwrap() * 100 + part[..2].parse::<i64>().unwrap()
}

fn amount(transaction: &Json) -> i64 {
	minor_units(
		transaction["amountSet"]["presentmentMoney"]["amount"]
			.as_str()
			.unwrap(),
	)
}

impl Default for MockBooks {
	fn default() -> Self {
		let mut this = Self {
			products: default(),
			orders: default(),
			refunds: default(),
			customers: default(),
			webhooks: default(),
			hidden: default(),
			breaks_next_write: false,
			keys: default(),
			made: 0,
		};
		// 1. products, the first with itself as its one variant
		for index in 0..MANY {
			let mut product = Self::product(1_000 + index, now() - DAY);
			product["updatedAt"] =
				json!(iso(now() - (index + 1) as i64 * HOUR));
			match index {
				1 => {
					product["hasOnlyDefaultVariant"] = json!(false);
					product["variants"] = list((0..45).map(|place| {
						Self::variant(20_000 + place, &format!("Size {place}"))
					}));
				}
				2 => product["status"] = json!("ARCHIVED"),
				3 => product["status"] = json!("UNLISTED"),
				_ => {}
			}
			this.products.push(product);
		}
		// 2. orders an hour apart, a few in another state, and one years old
		for index in 0..MANY {
			let mut order =
				Self::order(3_000 + index, now() - (index + 1) as i64 * HOUR);
			let id = 3_000 + index;
			match index {
				1 => {
					order["lineItems"] = list((0..45).map(|place| {
						Self::line(&format!("Notebook {place}"), Some(20_000))
					}));
				}
				2 => {
					order["cancelledAt"] = order["updatedAt"].clone();
					order["closedAt"] = order["updatedAt"].clone();
					order["displayFinancialStatus"] = json!("VOIDED");
					order["transactions"] = json!([
						Self::transaction(id, 0, "AUTHORIZATION", None),
						Self::transaction(id, 1, "VOID", Some(0)),
					]);
				}
				3 => {
					order["displayFinancialStatus"] = json!("AUTHORIZED");
					order["transactions"] = json!([Self::transaction(
						id,
						0,
						"AUTHORIZATION",
						None
					)]);
				}
				// taken in two parts of what was held, and one that failed
				4 => {
					order["closedAt"] = order["updatedAt"].clone();
					let mut first =
						Self::transaction(id, 1, "CAPTURE", Some(0));
					first["amountSet"] = money(3_000);
					let mut second = first.clone();
					second["id"] = json!(gid("OrderTransaction", id * 100 + 2));
					second["amountSet"] = money(1_500);
					let mut failed =
						Self::transaction(id, 3, "CAPTURE", Some(0));
					failed["status"] = json!("FAILURE");
					order["transactions"] = json!([
						Self::transaction(id, 0, "AUTHORIZATION", None),
						first,
						second,
						failed,
					]);
				}
				// a gift card, and a card for the rest
				5 => {
					let mut gift = Self::transaction(id, 0, "SALE", None);
					gift["gateway"] = json!("gift_card");
					gift["amountSet"] = money(2_000);
					order["transactions"] =
						json!([gift, Self::transaction(id, 1, "SALE", None)]);
				}
				6 => {
					order["displayFinancialStatus"] = json!("PENDING");
					let mut sale = Self::transaction(id, 0, "SALE", None);
					sale["status"] = json!("PENDING");
					order["transactions"] = json!([sale]);
				}
				// cash, with change given
				7 => {
					let mut cash = Self::transaction(id, 0, "SALE", None);
					cash["gateway"] = json!("cash");
					let mut change =
						Self::transaction(id, 1, "CHANGE", Some(0));
					change["amountSet"] = money(1_250);
					order["transactions"] = json!([cash, change]);
				}
				// nothing to pay
				8 => {
					order["displayFinancialStatus"] = json!("PAID");
					order["totalPriceSet"] = money(0);
					order["transactions"] = json!([]);
				}
				// a refund of an import, which names nothing it is of
				9 => {
					order["displayFinancialStatus"] =
						json!("PARTIALLY_REFUNDED");
					let mut refund = Self::transaction(id, 1, "REFUND", None);
					refund["amountSet"] = money(500);
					order["transactions"] =
						json!([Self::transaction(id, 0, "SALE", None), refund]);
				}
				_ => {}
			}
			this.orders.push(order);
		}
		this.orders.push(Self::order(2_999, now() - 500 * DAY));
		// 3. customers in every state of consent, one with many fields of its
		// own and one known by a phone alone
		for index in 0..CUSTOMERS {
			let mut customer = Self::customer(7_000 + index, now() - 9 * DAY);
			customer["updatedAt"] =
				json!(iso(now() - (index + 1) as i64 * HOUR));
			let state = [
				"NOT_SUBSCRIBED",
				"SUBSCRIBED",
				"PENDING",
				"UNSUBSCRIBED",
				"INVALID",
			][index % 5];
			let email = format!("Person{index}@Example.com");
			customer["defaultEmailAddress"] = Self::consent(&email, state);
			customer["firstName"] = json!("Wren");
			customer["lastName"] = json!(format!("Hill {index}"));
			if index == 2 {
				customer["metafields"] = list((0..45).map(|place| {
					Self::metafield(
						"custom",
						&format!("note{place}"),
						"single_line_text_field",
						"tea",
					)
				}));
			}
			if index + 1 == CUSTOMERS {
				customer["defaultEmailAddress"] = json!(null);
				customer["defaultPhoneNumber"] =
					json!({ "phoneNumber": "+61255509999" });
			}
			this.customers.push(customer);
		}
		this
	}
}

impl MockBooks {
	pub fn id(&mut self) -> usize {
		self.made += 1;
		900_000 + self.made
	}

	// ---- each as its page has it ----

	pub fn product(id: usize, created: i64) -> Json {
		json!({
			"id": gid("Product", id),
			"title": format!("Notebook {id}"),
			"handle": format!("notebook-{id}"),
			"status": "ACTIVE",
			"createdAt": iso(created),
			"updatedAt": iso(created),
			"hasOnlyDefaultVariant": true,
			"variants": list([Self::variant(id * 10, "Default Title")]),
		})
	}

	fn variant(id: usize, title: &str) -> Json {
		let level = |place: &str, available: i64| {
			json!({
				"id": format!("{}?inventory_item_id={id}", gid("InventoryLevel", 5)),
				"location": { "id": gid("Location", 5), "name": place },
				"quantities": [
					{ "name": "available", "quantity": available },
					{ "name": "on_hand", "quantity": available + 3 },
				],
			})
		};
		json!({
			"id": gid("ProductVariant", id),
			"title": title,
			"sku": format!("NB-{id}"),
			"price": "12.50",
			"inventoryItem": {
				"id": gid("InventoryItem", id),
				// one of these is a gift card, of which there is no end
				"tracked": id != 10_020,
				"inventoryLevels":
					list([level("Maple Street", 12), level("Warehouse", -2)]),
			},
		})
	}

	fn line(name: &str, variant: Option<usize>) -> Json {
		json!({
			"id": gid("LineItem", 1),
			"name": name,
			"quantity": 2,
			"variant": variant
				.map(|variant| json!({ "id": gid("ProductVariant", variant) })),
		})
	}

	/// One of 50 dollars, paid by one card.
	pub fn order(id: usize, time: i64) -> Json {
		json!({
			"id": gid("Order", id),
			"name": format!("#{id}"),
			"createdAt": iso(time),
			"updatedAt": iso(time),
			"cancelledAt": null,
			"closedAt": null,
			"test": false,
			"email": "wren@example.com",
			"displayFinancialStatus": "PAID",
			"totalPriceSet": money(5_000),
			"customer": {
				"id": gid("Customer", 7_001),
				"firstName": "Wren",
				"lastName": "Hill",
			},
			"lineItems": list([
				Self::line("Notebook - Ruled", Some(20_000)),
				Self::line("Gift wrap", None),
			]),
			"transactions": [Self::transaction(id, 0, "SALE", None)],
		})
	}

	fn transaction(
		order: usize,
		place: usize,
		kind: &str,
		parent: Option<usize>,
	) -> Json {
		let id = |place: usize| gid("OrderTransaction", order * 100 + place);
		json!({
			"id": id(place),
			"kind": kind,
			"status": "SUCCESS",
			"createdAt": "2026-12-01T10:00:00Z",
			"gateway": "shopify_payments",
			"test": true,
			"amountSet": money(5_000),
			"parentTransaction": parent.map(|parent| json!({ "id": id(parent) })),
		})
	}

	fn consent(email: &str, state: &str) -> Json {
		json!({
			"emailAddress": email,
			"marketingState": state,
			"marketingOptInLevel": null,
			"marketingUpdatedAt": match state {
				"NOT_SUBSCRIBED" => json!(null),
				_ => json!("2026-11-02T19:47:54Z"),
			},
		})
	}

	pub fn customer(id: usize, created: i64) -> Json {
		json!({
			"id": gid("Customer", id),
			"firstName": null,
			"lastName": null,
			"createdAt": iso(created),
			"updatedAt": iso(created),
			"defaultEmailAddress": null,
			"defaultPhoneNumber": null,
			"metafields": list([]),
		})
	}

	/// By the [types](https://shopify.dev/docs/apps/build/metafields/list-of-data-types),
	/// each value kept as text and answered as its type has it.
	fn metafield(namespace: &str, key: &str, kind: &str, value: &str) -> Json {
		json!({
			"namespace": namespace,
			"key": key,
			"type": kind,
			"value": value,
			"jsonValue": match kind {
				"boolean" | "number_integer" | "json" => {
					serde_json::from_str::<Json>(value).unwrap()
				}
				_ => json!(value),
			},
		})
	}

	// ---- what every document has in common ----

	/// The fields `asked` of `held`, refusing any it has not got.
	fn project(
		&self,
		held: &Json,
		asked: &[Field],
		path: &str,
		errors: &mut Vec<Json>,
	) -> Json {
		if let Some(all) = held.as_array() {
			return all
				.iter()
				.enumerate()
				.map(|(place, item)| {
					let path = format!("{path}.{place}");
					self.project(item, asked, &path, errors)
				})
				.collect();
		}
		if held.is_null() || asked.is_empty() {
			assert!(!held.is_object(), "`{path}` is asked for whole");
			return held.clone();
		}
		asked
			.iter()
			.map(|field| {
				let path = match path {
					"" => field.name.clone(),
					path => format!("{path}.{}", field.name),
				};
				// by <https://shopify.dev/docs/apps/launch/protected-customer-data>
				if self.hidden.contains(&field.name.as_str()) {
					errors.push(json!({
						"message": format!(
							"This app is not approved to use the {} field. \
							 See https://partners.shopify.com/ for more \
							 details.",
							field.name
						),
						"path": path.split('.').collect::<Vec<_>>(),
					}));
					return (field.name.clone(), Json::Null);
				}
				let value = held
					.get(&field.name)
					.unwrap_or_else(|| panic!("Field `{path}` doesn't exist"));
				let value = match (value.get("$list"), &field.arguments) {
					(Some(all), arguments) => {
						Self::page(all.as_array().unwrap(), arguments)
					}
					// by <https://shopify.dev/docs/api/admin-graphql/2026-10/objects/InventoryLevel>
					(None, arguments) if field.name == "quantities" => value
						.as_array()
						.unwrap()
						.iter()
						.filter(|quantity| {
							arguments["names"]
								.as_array()
								.unwrap()
								.contains(&quantity["name"])
						})
						.cloned()
						.collect(),
					_ => value.clone(),
				};
				(
					field.name.clone(),
					self.project(&value, &field.fields, &path, errors),
				)
			})
			.collect()
	}

	/// By [Pagination](https://shopify.dev/docs/api/usage/pagination-graphql),
	/// a page of 250 at most.
	fn page(all: &[Json], arguments: &Json) -> Json {
		let first = arguments["first"].as_u64().expect("no `first`") as usize;
		assert!((1..=250).contains(&first), "a page of {first}");
		let start = match arguments["after"].as_str() {
			Some(cursor) => cursor
				.strip_prefix("mock-cursor-")
				.expect("a cursor of another's")
				.parse()
				.unwrap(),
			None => 0,
		};
		let end = (start + first).min(all.len());
		json!({
			"nodes": all[start..end],
			"pageInfo": {
				"hasNextPage": end < all.len(),
				"endCursor": match end > start {
					true => json!(format!("mock-cursor-{end}")),
					false => json!(null),
				},
			},
		})
	}

	/// By the [search syntax](https://shopify.dev/docs/api/usage/search-syntax),
	/// a filter it does not know letting everything through.
	fn search(all: &[Json], arguments: &Json) -> Vec<Json> {
		let query = arguments["query"].as_str().unwrap_or_default();
		let mut found = all
			.iter()
			.filter(|item| {
				let text = |key: &str| item[key].as_str().unwrap_or_default();
				query.split(' ').all(|term| match term.split_once(':') {
					Some(("updated_at", time)) => {
						match time.strip_prefix(">=") {
							Some(since) => {
								text("updatedAt") >= since.trim_matches('\'')
							}
							None => {
								let until = time.strip_prefix('<').unwrap();
								text("updatedAt") < until.trim_matches('\'')
							}
						}
					}
					Some(("status", statuses)) => {
						statuses.split(',').any(|status| {
							status.eq_ignore_ascii_case(text("status"))
						})
					}
					// finds one that is only like it, and none made just now
					Some(("email", email)) => {
						let email = email.trim_matches('"').to_lowercase();
						let held = item["defaultEmailAddress"]["emailAddress"]
							.as_str()
							.unwrap_or_default()
							.to_lowercase();
						text("createdAt") < iso(now() - HOUR).as_str()
							&& held.contains(&email)
					}
					_ => true,
				})
			})
			.cloned()
			.collect::<Vec<_>>();
		match arguments["sortKey"].as_str() {
			Some("UPDATED_AT") => {
				found.sort_by_key(|item| {
					item["updatedAt"].as_str().unwrap().to_string()
				});
			}
			Some("ID") | None => {}
			Some(other) => panic!("sorted by {other}"),
		}
		if arguments["reverse"] == json!(true) {
			found.reverse();
		}
		found
	}

	fn find(all: &[Json], id: &Json) -> Json {
		all.iter()
			.find(|item| item["id"] == *id)
			.cloned()
			.unwrap_or_default()
	}

	/// What `field` of the root of a query is, whole.
	fn read(&self, field: &Field) -> Json {
		let arguments = &field.arguments;
		let id = &arguments["id"];
		let searched =
			|all: &[Json]| Self::page(&Self::search(all, arguments), arguments);
		match field.name.as_str() {
			"shop" => json!({
				"id": gid("Shop", 548_380_009),
				"name": "Wren Hill Paper",
				"currencyCode": "USD",
			}),
			"products" => searched(&self.products),
			"product" => Self::find(&self.products, id),
			"productVariant" => self
				.products
				.iter()
				.flat_map(|product| {
					product["variants"]["$list"].as_array().unwrap()
				})
				.find(|variant| variant["id"] == *id)
				.cloned()
				.unwrap_or_default(),
			"orders" => searched(&self.orders),
			"order" => Self::find(&self.orders, id),
			"refund" => Self::find(&self.refunds, id),
			"customers" => searched(&self.customers),
			"customer" => Self::find(&self.customers, id),
			"customerByIdentifier" => {
				let email = &arguments["identifier"]["emailAddress"];
				self.customers
					.iter()
					.find(|customer| {
						customer["defaultEmailAddress"]["emailAddress"]
							== *email
					})
					.cloned()
					.unwrap_or_default()
			}
			"metafieldDefinitions" => {
				assert_eq!(arguments["ownerType"], "CUSTOMER");
				Self::page(
					&[json!({
						"namespace": "custom",
						"key": "birthday",
						"type": { "name": "date" },
					})],
					arguments,
				)
			}
			"webhookSubscriptions" => {
				let at = self
					.webhooks
					.iter()
					.filter(|webhook| webhook["uri"] == arguments["uri"])
					.cloned()
					.collect::<Vec<_>>();
				Self::page(&at, arguments)
			}
			other => panic!("Field `{other}` doesn't exist on QueryRoot"),
		}
	}

	pub fn answer(&mut self, body: &Json) -> Json {
		let document =
			Document::read(body["query"].as_str().unwrap(), &body["variables"]);
		assert_eq!(body["operationName"], json!(document.name));
		let mut errors = Vec::new();
		let mut data = document
			.fields
			.iter()
			.map(|field| {
				let held = match document.is_mutation {
					true => self.write(field),
					false => self.read(field),
				};
				let asked = &field.fields;
				(
					field.name.clone(),
					self.project(&held, asked, &field.name, &mut errors),
				)
			})
			.collect::<Json>();
		// by <https://shopify.dev/docs/api/admin-graphql/2026-10#error-handling>,
		// a server error may follow a change already saved, and by
		// <https://spec.graphql.org/October2021/#sec-Errors> its field is null
		if document.is_mutation
			&& core::mem::take(&mut self.breaks_next_write)
		{
			for value in data.as_object_mut().unwrap().values_mut() {
				*value = Json::Null;
			}
			errors.push(error(
				"Internal error. Looks like something went wrong on our end.",
				"INTERNAL_SERVER_ERROR",
			));
		}
		let mut answer = json!({ "data": data });
		if !errors.is_empty() {
			answer["errors"] = json!(errors);
		}
		answer
	}

	// ---- mutations ----

	fn write(&mut self, field: &Field) -> Json {
		let arguments = &field.arguments;
		match field.name.as_str() {
			"refundCreate" => self.create_refund(field),
			"customerCreate" => {
				let id = self.id();
				let customer = Self::customer(id, now());
				self.write_customer(customer, &arguments["input"])
			}
			"customerUpdate" => {
				let id = &arguments["input"]["id"];
				let customer = Self::find(&self.customers, id);
				if customer.is_null() {
					// by the last example of its page
					return json!({
						"customer": null,
						"userErrors": refused(
							json!(["id"]),
							"Customer does not exist",
						),
					});
				}
				self.write_customer(customer, &arguments["input"])
			}
			"customerEmailMarketingConsentUpdate" => {
				let input = &arguments["input"];
				let customer =
					Self::find(&self.customers, &input["customerId"]);
				let input = json!({
					"emailMarketingConsent": input["emailMarketingConsent"],
				});
				self.write_customer(customer, &input)
			}
			"metafieldsDelete" => {
				for field in arguments["metafields"].as_array().unwrap() {
					let customer = self
						.customers
						.iter_mut()
						.find(|customer| customer["id"] == field["ownerId"])
						.unwrap();
					items(&mut customer["metafields"]).retain(|held| {
						held["namespace"] != field["namespace"]
							|| held["key"] != field["key"]
					});
					customer["updatedAt"] = json!(iso(now()));
				}
				json!({ "userErrors": [] })
			}
			"webhookSubscriptionCreate" => self.create_webhook(arguments),
			"webhookSubscriptionDelete" => {
				self.webhooks
					.retain(|webhook| webhook["id"] != arguments["id"]);
				json!({
					"deletedWebhookSubscriptionId": arguments["id"],
					"userErrors": [],
				})
			}
			other => panic!("Field `{other}` doesn't exist on Mutation"),
		}
	}

	/// By [`CustomerInput`](https://shopify.dev/docs/api/admin-graphql/2026-10/input-objects/CustomerInput).
	fn write_customer(&mut self, mut customer: Json, input: &Json) -> Json {
		let refuse = |field: Json, message: &str| json!({ "customer": null, "userErrors": refused(field, message) });
		// 1. an address and a number are one customer's alone
		let is_held = |path: &str, value: &Json| {
			self.customers.iter().any(|other| {
				other["id"] != customer["id"]
					&& value.is_string()
					&& other.pointer(path) == Some(value)
			})
		};
		if is_held("/defaultEmailAddress/emailAddress", &input["email"]) {
			return refuse(json!(["email"]), "Email has already been taken");
		}
		if is_held("/defaultPhoneNumber/phoneNumber", &input["phone"]) {
			return refuse(json!(["phone"]), "Phone has already been taken");
		}
		// 2. each field it says
		for (key, value) in input.as_object().unwrap() {
			match key.as_str() {
				"id" => {}
				"firstName" | "lastName" => customer[key] = value.clone(),
				"email" => {
					customer["defaultEmailAddress"] = match value.as_str() {
						Some(email) => Self::consent(email, "NOT_SUBSCRIBED"),
						None => json!(null),
					};
				}
				"phone" => {
					customer["defaultPhoneNumber"] = match value.as_str() {
						Some(phone) if !phone.starts_with('+') => {
							return refuse(
								json!(["phone"]),
								"Phone is invalid",
							);
						}
						Some(phone) => json!({ "phoneNumber": phone }),
						None => json!(null),
					};
				}
				"metafields" => {
					let held = items(&mut customer["metafields"]);
					for field in value.as_array().unwrap() {
						let text = |key: &str| field[key].as_str().unwrap();
						held.retain(|held| {
							held["namespace"] != field["namespace"]
								|| held["key"] != field["key"]
						});
						held.push(Self::metafield(
							text("namespace"),
							text("key"),
							text("type"),
							text("value"),
						));
					}
				}
				// after the address, which it is of
				"emailMarketingConsent" => {}
				other => panic!("CustomerInput has no field `{other}`"),
			}
		}
		// 3. consent, by
		// <https://shopify.dev/docs/api/admin-graphql/2026-10/input-objects/CustomerEmailMarketingConsentInput>
		if let Some(consent) = input.get("emailMarketingConsent") {
			let email = &mut customer["defaultEmailAddress"];
			assert!(email.is_object(), "consent without an address");
			let state = consent["marketingState"].as_str().unwrap();
			assert!(["SUBSCRIBED", "UNSUBSCRIBED", "PENDING"].contains(&state));
			email["marketingState"] = json!(state);
			email["marketingOptInLevel"] =
				consent["marketingOptInLevel"].clone();
			email["marketingUpdatedAt"] = match &consent["consentUpdatedAt"] {
				Json::Null => json!(iso(now())),
				time => time.clone(),
			};
		}
		// 4. kept
		customer["updatedAt"] = json!(iso(now()));
		self.customers.retain(|other| other["id"] != customer["id"]);
		self.customers.push(customer.clone());
		json!({ "customer": customer, "userErrors": [] })
	}

	/// By [`refundCreate`](https://shopify.dev/docs/api/admin-graphql/2026-10/mutations/refundCreate)
	/// and [idempotent requests](https://shopify.dev/docs/api/usage/idempotent-requests).
	fn create_refund(&mut self, field: &Field) -> Json {
		let input = &field.arguments["input"];
		assert_eq!(field.directive["name"], "@idempotent");
		let key = field.directive["with"]["key"].as_str().expect("no key");
		match self.keys.get(key) {
			Some((same, answer)) if same == input => return answer.clone(),
			Some(_) => {
				return json!({
					"refund": null,
					"userErrors": refused(
						Json::Null,
						"The same idempotency key cannot be used with \
						 different operation parameters.",
					),
				});
			}
			None => {}
		}
		assert_eq!(input["currency"], "USD");
		assert_eq!(input["notify"], false);
		// 1. no more of each transaction than is left of it
		let asked = input["transactions"].as_array().unwrap();
		let place = self
			.orders
			.iter()
			.position(|order| order["id"] == input["orderId"])
			.unwrap();
		let held = self.orders[place]["transactions"]
			.as_array()
			.unwrap()
			.clone();
		for part in asked {
			assert_eq!(part["kind"], "REFUND");
			assert_eq!(part["orderId"], input["orderId"]);
			let parent = Self::find(&held, &part["parentId"]);
			let is_taken = ["SALE", "CAPTURE"]
				.contains(&parent["kind"].as_str().unwrap_or_default());
			assert!(is_taken, "a refund of what was never taken");
			assert_eq!(parent["gateway"], part["gateway"]);
			let refunded = held
				.iter()
				.filter(|step| {
					step["parentTransaction"]["id"] == part["parentId"]
						&& step["kind"] == "REFUND"
						&& step["status"] != "FAILURE"
				})
				.map(amount)
				.sum::<i64>();
			let asked = minor_units(part["amount"].as_str().unwrap());
			if asked > amount(&parent) - refunded {
				return json!({
					"refund": null,
					"userErrors": refused(
						json!(["transactions"]),
						"Refund amount is more than what is left",
					),
				});
			}
		}
		// 2. a transaction for each, of the refund and of the order
		let parts = asked
			.iter()
			.map(|part| {
				let asked = minor_units(part["amount"].as_str().unwrap());
				let mut step = Self::transaction(0, 0, "REFUND", None);
				step["id"] = json!(gid("OrderTransaction", self.id()));
				step["parentTransaction"] = json!({ "id": part["parentId"] });
				step["amountSet"] = money(asked);
				step
			})
			.collect::<Vec<_>>();
		let refund = json!({
			"id": gid("Refund", self.id()),
			"totalRefundedSet": money(parts.iter().map(amount).sum()),
			"transactions": list(parts.clone()),
		});
		let order = &mut self.orders[place];
		order["updatedAt"] = json!(iso(now()));
		order["transactions"].as_array_mut().unwrap().extend(parts);
		self.refunds.push(refund.clone());
		let answer = json!({ "refund": refund, "userErrors": [] });
		self.keys
			.insert(key.into(), (input.clone(), answer.clone()));
		answer
	}

	/// The bank of whoever was refunded turns it away.
	pub fn fail_refund(&mut self, id: &str) {
		let refund = self
			.refunds
			.iter_mut()
			.find(|refund| refund["id"] == json!(gid("Refund", id)))
			.unwrap();
		let failed = items(&mut refund["transactions"])
			.iter_mut()
			.map(|step| {
				step["status"] = json!("FAILURE");
				step["id"].clone()
			})
			.collect::<Vec<_>>();
		for step in self
			.orders
			.iter_mut()
			.flat_map(|order| order["transactions"].as_array_mut().unwrap())
			.filter(|step| failed.contains(&step["id"]))
		{
			step["status"] = json!("FAILURE");
		}
	}

	/// By [`webhookSubscriptionCreate`](https://shopify.dev/docs/api/admin-graphql/2026-10/mutations/webhookSubscriptionCreate).
	fn create_webhook(&mut self, arguments: &Json) -> Json {
		let (topic, webhook) =
			(&arguments["topic"], &arguments["webhookSubscription"]);
		assert_eq!(webhook["format"], "JSON");
		let is_held = self.webhooks.iter().any(|held| {
			held["topic"] == *topic && held["uri"] == webhook["uri"]
		});
		if is_held {
			return json!({
				"webhookSubscription": null,
				"userErrors": refused(
					json!(["webhookSubscription", "callbackUrl"]),
					"Address for this topic has already been taken",
				),
			});
		}
		let made = json!({
			"id": gid("WebhookSubscription", self.id()),
			"topic": topic,
			"uri": webhook["uri"],
			"includeFields": webhook["includeFields"],
		});
		self.webhooks.push(made.clone());
		json!({ "webhookSubscription": made, "userErrors": [] })
	}
}

impl MockShopify {
	pub fn books(&self) -> MutexGuard<'_, MockBooks> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// `body` of `topic` as Shopify
	/// [signs it](https://shopify.dev/docs/apps/build/webhooks/verify-deliveries).
	pub fn delivery(topic: &str, host: &str, body: Json) -> Request {
		let body = body.to_string();
		let signature = BASE64_STANDARD
			.encode(HmacSha256::sign(SECRET.as_bytes(), body.as_bytes()));
		Request::post("https://us.example.com/changes/hook/shopify")
			.with_header_raw("x-shopify-hmac-sha256", &signature)
			.with_header_raw("x-shopify-topic", topic)
			.with_header_raw("x-shopify-shop-domain", host)
			.with_header_raw("x-shopify-api-version", "2026-10")
			.with_content_type(MediaType::Json)
			.with_body(body)
	}
}

impl VendorMock for MockShopify {
	fn install(&self, app: &mut App) { app.add_plugins(ShopifyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			assert_eq!(
				parts.url().to_string(),
				format!("https://{HOST}/admin/api/2026-10/graphql.json")
			);
			assert!(
				parts.headers.first_raw("x-shopify-access-token").is_some()
			);
			assert!(parts.headers.first_raw("authorization").is_none());
			let body =
				serde_json::from_slice::<Json>(&body.into_bytes().await?)?;
			let answer = this.books().answer(&body);
			Response::with_json(&answer)?
				.with_header("x-shopify-api-version", "2026-10")
				.xok()
		})
	}

	/// By [status and error codes](https://shopify.dev/docs/api/admin-graphql/2026-10#status-and-error-codes).
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let whole = |error: Json| json!({ "errors": [error] });
		let body = request.body.as_bytes().expect("a body in memory");
		let mut body = serde_json::from_slice::<Json>(body).unwrap();
		let answer = match refusal {
			MockRefusal::LapsedToken => {
				return Response::from_status_body(
					StatusCode::new(401),
					json!({ "errors": "[API] Invalid API key or access token \
						(unrecognized login or wrong password)" })
					.to_string(),
					MediaType::Json,
				)
				.xsome();
			}
			// a field that may be null is, its error beside it
			MockRefusal::RefusedScope => {
				let document = Document::read(
					body["query"].as_str().unwrap(),
					&body["variables"],
				);
				let is_nullable = |field: &Field| {
					[
						"product",
						"productVariant",
						"order",
						"refund",
						"customer",
						"customerByIdentifier",
						"customerCreate",
						"customerUpdate",
						"customerEmailMarketingConsentUpdate",
						"refundCreate",
					]
					.contains(&field.name.as_str())
				};
				let denied = document
					.fields
					.iter()
					.filter(|field| field.name != "shop")
					.map(|field| field.name.clone())
					.collect::<Vec<_>>();
				let mut refusal = json!({
					"errors": denied.iter().map(|name| {
						let mut error = error(
							&format!("Access denied for {name} field."),
							"ACCESS_DENIED",
						);
						error["path"] = json!([name]);
						error
					}).collect::<Vec<_>>(),
				});
				let is_partial = document
					.fields
					.iter()
					.all(|field| field.name == "shop" || is_nullable(field));
				if denied.is_empty() {
					return None;
				}
				if is_partial {
					// a mutation refused is not done, and no other is asked for
					// the shop
					let mut data = match document.is_mutation {
						true => json!({}),
						false => self.books().answer(&body)["data"].clone(),
					};
					for name in denied {
						data[name] = Json::Null;
					}
					refusal["data"] = data;
				}
				refusal
			}
			MockRefusal::Forbidden => {
				whole(error("The shop is inactive", "SHOP_INACTIVE"))
			}
			MockRefusal::Throttled { wait } => {
				let mut refusal = whole(error("Throttled", "THROTTLED"));
				refusal["extensions"] = json!({ "cost": {
					"requestedQueryCost": 100 * wait.as_secs() + 2,
					"actualQueryCost": null,
					"throttleStatus": {
						"maximumAvailable": 2000.0,
						"currentlyAvailable": 2,
						"restoreRate": 100.0,
					},
				} });
				refusal
			}
			// what an id of nothing answers: nothing, and no error
			MockRefusal::NotFound => {
				let id = body["variables"]["id"].as_str()?;
				let (kind, _) = id.rsplit_once('/').unwrap();
				body["variables"]["id"] = json!(format!("{kind}/0"));
				self.books().answer(&body)
			}
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
			MockRefusal::Unavailable => {
				return Response::from_status(StatusCode::new(503)).xsome();
			}
		};
		Response::with_json(&answer).unwrap().xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut books = self.books();
		let id = books.id();
		match event {
			MockEvent::Arrives { resource } => match resource.as_str() {
				"catalog" => {
					let product = MockBooks::product(id, now());
					books.products.push(product);
				}
				"orders" | "payments" => {
					let order = MockBooks::order(id, now());
					books.orders.push(order);
				}
				_ => {
					let mut customer = MockBooks::customer(id, now());
					customer["defaultEmailAddress"] = MockBooks::consent(
						&format!("new{id}@example.com"),
						"NOT_SUBSCRIBED",
					);
					books.customers.push(customer);
				}
			},
			MockEvent::Changes { .. } => {
				books.orders[20]["updatedAt"] = json!(iso(now()));
			}
			MockEvent::Vanishes { .. } => {
				books.customers.remove(0);
			}
		}
	}
}
