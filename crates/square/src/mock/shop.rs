//! What the mock seller sells, and what was paid for it.
use super::*;

/// The orders by what became of each.
pub(super) const BIG: usize = 0;
pub(super) const UNPAID: usize = 1;
pub(super) const HELD: usize = 2;
pub(super) const PAID: usize = 3;
pub(super) const PART_REFUNDED: usize = 4;
pub(super) const REFUNDED: usize = 5;
pub(super) const CANCELED: usize = 6;
pub(super) const DRAFT: usize = 7;
pub(super) const PART_PAID: usize = 8;
pub(super) const FREE: usize = 9;
pub(super) const FAILED: usize = 10;
/// The order that a refund of [`REFUNDED`] made.
pub(super) const RETURN: usize = 11;

/// The items by what there is to tell of each.
pub(super) const TEA: usize = 0;
pub(super) const SHIRT: usize = 1;
pub(super) const ARCHIVED: usize = 2;
pub(super) const OPEN_PRICE: usize = 3;
pub(super) const NOT_HERE: usize = 4;
pub(super) const HAIRCUT: usize = 5;
pub(super) const COLOR: usize = 6;
pub(super) const ITEMS: usize = 7;
/// The version of every variation at first.
pub(super) const VERSION: i64 = 1_599_775_456_731;

impl MockSeller {
	pub fn order_id(index: usize) -> String { format!("MOCKORDER{index:02}Z") }
	pub fn payment_id(order: usize, tender: usize) -> String {
		format!("MOCKPAY{order:02}T{tender}ZY")
	}
	pub fn item_id(index: usize) -> String { format!("MOCKITEM{index:02}") }
	pub fn variation_id(item: usize, variation: usize) -> String {
		format!("MOCKVARIATION{item:02}V{variation}")
	}

	// ---- catalog ----

	fn item(index: usize, name: &str, variations: Vec<Json>) -> Json {
		let id = Self::item_id(index);
		let updated = after(-3 * DAY - index as i64 * HOUR);
		let variations = variations
			.into_iter()
			.enumerate()
			.map(|(place, mut data)| {
				data["item_id"] = json!(id);
				json!({
					"type": "ITEM_VARIATION",
					"id": Self::variation_id(index, place),
					"updated_at": updated,
					"version": VERSION,
					"is_deleted": false,
					"present_at_all_locations": true,
					"item_variation_data": data,
				})
			})
			.collect::<Vec<_>>();
		json!({
			"type": "ITEM",
			"id": id,
			"updated_at": updated,
			"version": VERSION,
			"is_deleted": false,
			"present_at_all_locations": true,
			"item_data": {
				"name": name,
				"is_archived": false,
				"product_type": "REGULAR",
				"variations": variations,
			},
		})
	}

	fn fixed(name: &str, price: i64) -> Json {
		json!({
			"name": name,
			"sku": format!("SKU-{price}"),
			"pricing_type": "FIXED_PRICING",
			"price_money": money(price),
			"track_inventory": true,
		})
	}

	fn service(name: &str, minutes: i64, fee: Option<i64>) -> Json {
		let mut service = Self::fixed(name, 4_000);
		service["track_inventory"] = json!(false);
		service["service_duration"] = json!(minutes * 60_000);
		service["available_for_booking"] = json!(true);
		service["team_member_ids"] = json!([Self::member_id(0)]);
		if let Some(fee) = fee {
			service["no_show_fee"] = money(fee);
		}
		service
	}

	pub fn stock(&mut self) {
		// 1. what is sold over the counter
		let mut tea = Self::fixed("Regular", 1_200);
		// dearer at this location, and not at the other
		tea["location_overrides"] = json!([
			{ "location_id": ELSEWHERE, "price_money": money(1_000) },
			{ "location_id": HERE, "price_money": money(1_500) },
		]);
		let mut archived =
			Self::item(ARCHIVED, "Mug", vec![Self::fixed("Regular", 900)]);
		archived["item_data"]["is_archived"] = json!(true);
		let mut not_here =
			Self::item(NOT_HERE, "Vase", vec![Self::fixed("Regular", 700)]);
		not_here["present_at_all_locations"] = json!(false);
		not_here["present_at_location_ids"] = json!([ELSEWHERE]);
		// 2. and by appointment
		let mut haircut = Self::item(HAIRCUT, "Haircut", vec![
			Self::service("Short", 30, None),
			Self::service("Long", 60, None),
		]);
		let mut color = Self::item(COLOR, "Color", vec![Self::service(
			"Regular",
			90,
			Some(2_000),
		)]);
		for item in [&mut haircut, &mut color] {
			item["item_data"]["product_type"] = json!("APPOINTMENTS_SERVICE");
		}
		self.items = vec![
			Self::item(TEA, "Tea", vec![tea]),
			Self::item(SHIRT, "Shirt", vec![
				Self::fixed("Small", 2_000),
				Self::fixed("Large", 2_500),
			]),
			archived,
			Self::item(OPEN_PRICE, "Repair", vec![json!({
				"name": "Regular",
				"pricing_type": "VARIABLE_PRICING",
			})]),
			not_here,
			haircut,
			color,
		];
		self.counts.insert(Self::variation_id(SHIRT, 0), "7".into());
	}

	/// Sell something new.
	pub fn offer(&mut self) {
		let index = self.items.len();
		let mut item =
			Self::item(index, "Scarf", vec![Self::fixed("Regular", 3_000)]);
		item["updated_at"] = json!(after(0));
		self.items.push(item);
	}

	/// Price a variation again, which says nothing of its item.
	pub fn reprice(&mut self, item: usize, variation: usize, price: i64) {
		let held = &mut self.items[item]["item_data"]["variations"][variation];
		held["updated_at"] = json!(after(0));
		held["version"] = json!(VERSION + 1);
		held["item_variation_data"]["price_money"] = money(price);
	}

	fn objects(&self) -> Vec<Json> {
		self.items
			.iter()
			.flat_map(|item| {
				let variations = item["item_data"]["variations"].as_array();
				core::iter::once(item)
					.chain(variations.into_iter().flatten())
					.cloned()
			})
			.collect()
	}

	// ---- orders ----

	/// `lines` ordered, the ids of its payments and what of it is still due.
	fn ordered(
		index: usize,
		state: &str,
		total: i64,
		due: i64,
		lines: Json,
	) -> Json {
		let created = -(30 - index as i64) * DAY;
		json!({
			"id": Self::order_id(index),
			"location_id": HERE,
			"line_items": lines,
			"created_at": after(created),
			"updated_at": after(created + HOUR),
			"state": state,
			"version": 1,
			"total_money": money(total),
			"net_amount_due_money": money(due),
		})
	}

	fn line(name: &str, quantity: &str) -> Json {
		json!({
			"uid": format!("uid-{name}"),
			"name": name,
			"quantity": quantity,
			"item_type": "ITEM",
		})
	}

	/// Take `amount` toward the order at `index`, of which `tip` is a tip.
	fn take(
		&mut self,
		index: usize,
		amount: i64,
		tip: i64,
		status: (&str, &str),
	) {
		let order = &mut self.orders[index];
		let tender = order["tenders"].as_array().map_or(0, Vec::len);
		let id = Self::payment_id(index, tender);
		if order["tenders"].is_null() {
			order["tenders"] = json!([]);
		}
		let tender_of = json!({
			"id": id,
			"location_id": order["location_id"],
			"transaction_id": order["id"],
			"amount_money": money(amount),
			"tip_money": money(tip),
			"type": "CARD",
			"card_details": { "status": status.1 },
		});
		order["tenders"].as_array_mut().unwrap().push(tender_of);
		let created = order["created_at"].as_str().unwrap();
		let created = Timestamp::parse_rfc3339(created).unwrap();
		let created = Timestamp::from_secs(created.secs() + 60 + tender as i64);
		self.payments.push(json!({
			"id": id,
			"created_at": created.format_iso8601(),
			"updated_at": created.format_iso8601(),
			"amount_money": money(amount - tip),
			"tip_money": money(tip),
			"total_money": money(amount),
			"status": status.0,
			"source_type": "CARD",
			"location_id": order["location_id"],
			"order_id": order["id"],
			"customer_id": Self::customer_id(0),
			"buyer_email_address": "wren@example.com",
			"version_token": "56pRkL3slrzet2iQrTp9n0bdJVYTB9YEWdTNjQfZOPV6o",
		}));
	}

	pub fn sell(&mut self) {
		const TAKEN: (&str, &str) = ("COMPLETED", "CAPTURED");
		let tea = || json!([Self::line("Tea", "1")]);
		// 1. one of everything there is to say
		let mut shirt = Self::line("Shirt", "2");
		shirt["variation_name"] = json!("Small");
		shirt["catalog_object_id"] = json!(Self::variation_id(SHIRT, 0));
		let mut wool = Self::line("Wool", "0.75");
		wool["variation_name"] = json!("Regular");
		let custom = json!({
			"uid": "uid-custom",
			"quantity": "1",
			"item_type": "CUSTOM_AMOUNT",
		});
		let mut big = Self::ordered(
			BIG,
			"COMPLETED",
			6_000,
			0,
			json!([shirt, wool, custom]),
		);
		big["reference_id"] = json!("A-1001");
		big["customer_id"] = json!(Self::customer_id(0));
		big["fulfillments"] = json!([{
			"uid": "uid-pickup",
			"type": "PICKUP",
			"state": "COMPLETED",
			"pickup_details": { "recipient": {
				"display_name": "Wren Hill",
				"email_address": "wren@example.com",
			}},
		}]);
		// 2. and one in each state
		self.orders = vec![
			big,
			Self::ordered(UNPAID, "OPEN", 5_000, 5_000, tea()),
			Self::ordered(HELD, "OPEN", 5_000, 0, tea()),
			Self::ordered(PAID, "COMPLETED", 5_500, 0, tea()),
			Self::ordered(PART_REFUNDED, "COMPLETED", 5_000, 0, tea()),
			Self::ordered(REFUNDED, "COMPLETED", 5_000, 0, tea()),
			Self::ordered(CANCELED, "CANCELED", 5_000, 5_000, tea()),
			Self::ordered(DRAFT, "DRAFT", 5_000, 5_000, tea()),
			Self::ordered(PART_PAID, "OPEN", 5_000, 3_000, tea()),
			Self::ordered(FREE, "COMPLETED", 0, 0, tea()),
			Self::ordered(FAILED, "OPEN", 5_000, 5_000, tea()),
		];
		self.take(BIG, 2_000, 0, TAKEN);
		self.take(BIG, 4_000, 0, TAKEN);
		self.take(HELD, 5_000, 0, ("APPROVED", "AUTHORIZED"));
		self.take(PAID, 5_500, 500, TAKEN);
		self.take(PART_REFUNDED, 5_000, 0, TAKEN);
		self.take(REFUNDED, 5_000, 0, TAKEN);
		self.take(CANCELED, 5_000, 0, ("CANCELED", "VOIDED"));
		self.take(PART_PAID, 2_000, 0, TAKEN);
		self.take(FAILED, 5_000, 0, ("FAILED", "FAILED"));
		// 3. what was given back, one long settled and one not yet
		self.give_back(&Self::payment_id(REFUNDED, 0), 5_000, 11);
		self.settle_refund(0);
		self.give_back(&Self::payment_id(PART_REFUNDED, 0), 1_000, 10);
		// 4. an old one, and one of the other location's
		let mut old = Self::ordered(13, "COMPLETED", 0, 0, tea());
		old["created_at"] = json!(after(-401 * DAY));
		old["updated_at"] = json!(after(-400 * DAY));
		let mut elsewhere = Self::ordered(14, "COMPLETED", 5_000, 0, tea());
		elsewhere["location_id"] = json!(ELSEWHERE);
		self.orders.push(old);
		self.orders.push(elsewhere);
		self.take(14, 5_000, 0, TAKEN);
	}

	/// Refund `amount`, `ago` days ago, which makes an order of its own and
	/// says nothing on the one it is of.
	fn give_back(&mut self, payment: &str, amount: i64, ago: i64) -> Json {
		let index = self.orders.len();
		let made = after(-ago * DAY - 1 - index as i64);
		let held = Self::found_mut(&mut self.payments, payment).ok().unwrap();
		let id = format!("{payment}_{index}");
		if held["refund_ids"].is_null() {
			held["refund_ids"] = json!([]);
		}
		held["refund_ids"].as_array_mut().unwrap().push(json!(id));
		let refund = json!({
			"id": id,
			"status": "PENDING",
			"amount_money": money(amount),
			"payment_id": payment,
			"order_id": Self::order_id(index),
			"location_id": held["location_id"],
			"created_at": made,
			"updated_at": made,
		});
		let mut order = Self::ordered(index, "COMPLETED", 0, 0, json!(null));
		order["created_at"] = json!(made);
		order["updated_at"] = json!(made);
		order["returns"] = json!([{
			"source_order_id": held["order_id"],
			"return_line_items": [{ "name": "Tea", "quantity": "1" }],
		}]);
		order.as_object_mut().unwrap().remove("line_items");
		self.orders.push(order);
		self.refunds.push(refund.clone());
		refund
	}

	fn settle_refund(&mut self, index: usize) {
		self.refunds[index]["status"] = json!("COMPLETED");
		let refund = self.refunds[index].clone();
		let payment =
			Self::found_mut(&mut self.payments, text(&refund, "payment_id"))
				.ok()
				.unwrap();
		let before = payment["refunded_money"]["amount"]
			.as_i64()
			.unwrap_or_default();
		payment["refunded_money"] =
			money(before + refund["amount_money"]["amount"].as_i64().unwrap());
	}

	/// The buyer's bank turns a refund away.
	pub fn fail_refund(&mut self, id: &str) {
		let refund = Self::found_mut(&mut self.refunds, id).ok().unwrap();
		refund["status"] = json!("FAILED");
		let (payment, given) = (
			text(refund, "payment_id").to_string(),
			refund["amount_money"]["amount"].as_i64().unwrap(),
		);
		let payment =
			Self::found_mut(&mut self.payments, &payment).ok().unwrap();
		let before = payment["refunded_money"]["amount"].as_i64().unwrap();
		payment["refunded_money"] = money(before - given);
	}

	/// How much `payment` has left to give back.
	fn left(&self, payment: &Json) -> i64 {
		let given = self
			.refunds
			.iter()
			.filter(|refund| refund["payment_id"] == payment["id"])
			.filter(|refund| text(refund, "status") != "FAILED")
			.map(|refund| refund["amount_money"]["amount"].as_i64().unwrap())
			.sum::<i64>();
		payment["total_money"]["amount"].as_i64().unwrap() - given
	}

	pub fn refund(&mut self, body: &Json) -> Answer {
		const KIND: &str = "REFUND_ERROR";
		let payment =
			Self::found(&self.payments, text(body, "payment_id"))?.clone();
		let amount = body["amount_money"]["amount"].as_i64().unwrap_or(0);
		if text(&payment, "status") != "COMPLETED" {
			return Err(Refused::new(
				400,
				KIND,
				"REFUND_ERROR_PAYMENT_NEEDS_COMPLETION",
				"The payment needs to be completed.",
			));
		}
		if amount < 1 || amount > self.left(&payment) {
			return Err(Refused::new(
				400,
				KIND,
				"REFUND_AMOUNT_INVALID",
				"The requested refund amount exceeds the amount available to \
				 refund.",
			));
		}
		let refund = self.give_back(text(&payment, "id"), amount, 0);
		// answered as pending, and done by the time it is next looked at
		self.settle_refund(self.refunds.len() - 1);
		self.tell(
			"refund.created",
			text(&refund, "id"),
			json!({ "refund": refund }),
		);
		json!({ "refund": refund }).xok()
	}

	/// Take another payment, and the order it is of.
	pub fn pay(&mut self) -> Json {
		self.order();
		let index = self.orders.len() - 1;
		self.take(index, 5_000, 0, ("COMPLETED", "CAPTURED"));
		let payment = self.payments.last_mut().unwrap();
		payment["created_at"] = json!(after(0));
		let payment = payment.clone();
		self.tell(
			"payment.updated",
			text(&payment, "id"),
			json!({ "payment": payment }),
		)
	}

	/// Take another order.
	pub fn order(&mut self) -> Json {
		let index = self.orders.len();
		let mut order = Self::ordered(
			index,
			"OPEN",
			5_000,
			5_000,
			json!([Self::line("Tea", "1")]),
		);
		order["created_at"] = json!(after(0));
		order["updated_at"] = json!(after(0));
		self.orders.push(order);
		let id = Self::order_id(index);
		self.tell(
			"order.created",
			&id,
			json!({ "order_created": {
				"order_id": id,
				"location_id": HERE,
				"state": "OPEN",
				"version": 1,
				"created_at": after(0),
			}}),
		)
	}

	/// Change the first order.
	pub fn change_order(&mut self) {
		self.orders[UNPAID]["updated_at"] = json!(after(0));
		self.orders[UNPAID]["ticket_name"] = json!("Table 4");
	}

	pub fn answer_shop(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		let body = &ask.body;
		match (method, path) {
			// ---- catalog ----
			("GET", ["catalog", "list"]) => {
				text(body, "types").xpect_eq("ITEM");
				ask.page("objects", self.items.clone(), 100)
			}
			("POST", ["catalog", "search"]) => {
				// what changed after a time, and not at it
				let begin = time(&body["begin_time"]);
				let mut objects = self.objects();
				objects.retain(|object| {
					is_among(&body["object_types"], &object["type"])
						&& time(&object["updated_at"]) > begin
				});
				ask.page("objects", objects, 1_000)
			}
			("POST", ["catalog", "batch-retrieve"]) => {
				let ids = &body["object_ids"];
				let mut objects = self.objects();
				objects.retain(|object| is_among(ids, &object["id"]));
				json!({ "objects": objects }).xok()
			}
			("POST", ["catalog", "search-catalog-items"]) => {
				let mut items = self.items.clone();
				items.retain(|item| {
					let data = &item["item_data"];
					is_among(&body["product_types"], &data["product_type"])
						&& data["is_archived"] == false
						&& item["present_at_all_locations"] == true
				});
				ask.page("items", items, 100)
			}
			("GET", ["catalog", "object", id]) => {
				json!({ "object": Self::found(&self.objects(), id)? }).xok()
			}
			("POST", ["inventory", "counts", "batch-retrieve"]) => {
				let counts = body["catalog_object_ids"]
					.as_array()
					.into_iter()
					.flatten()
					.filter_map(|id| {
						let quantity = self.counts.get(id.as_str()?)?;
						json!({
							"catalog_object_id": id,
							"catalog_object_type": "ITEM_VARIATION",
							"state": "IN_STOCK",
							"location_id": HERE,
							"quantity": quantity,
							"calculated_at": after(-HOUR),
						})
						.xsome()
					})
					.collect();
				ask.page("counts", counts, 1_000)
			}
			// ---- orders ----
			("POST", ["orders", "search"]) => {
				let query = &body["query"];
				let filter = &query["filter"]["date_time_filter"];
				if !filter.is_null()
					&& (filter["updated_at"].is_null()
						|| query["sort"]["sort_field"] != "UPDATED_AT")
				{
					return Err(Refused::request(
						"BAD_REQUEST",
						"The sort field must match the date time filter.",
					));
				}
				let mut orders = self.orders.clone();
				orders.retain(|order| {
					is_among(&body["location_ids"], &order["location_id"])
						&& is_within(
							&filter["updated_at"],
							&order["updated_at"],
						)
				});
				orders.sort_by_key(|order| time(&order["updated_at"]));
				match body["return_entries"] == true {
					true => {
						let entries = orders
							.iter()
							.map(|order| {
								json!({
									"order_id": order["id"],
									"version": order["version"],
									"location_id": order["location_id"],
								})
							})
							.collect();
						ask.page("order_entries", entries, 1_000)
					}
					false => ask.page("orders", orders, 1_000),
				}
			}
			("GET", ["orders", id]) => {
				json!({ "order": Self::found(&self.orders, id)? }).xok()
			}
			// ---- payments ----
			("GET", ["payments"]) => {
				let range = json!({
					"start_at": body["begin_time"],
					"end_at": body["end_time"],
				});
				let mut payments = self.payments.clone();
				payments.retain(|payment| {
					payment["location_id"] == body["location_id"]
						&& is_within(&range, &payment["created_at"])
				});
				payments.sort_by_key(|payment| time(&payment["created_at"]));
				ask.page("payments", payments, 100)
			}
			("GET", ["payments", id]) => {
				json!({ "payment": Self::found(&self.payments, id)? }).xok()
			}
			("GET", ["refunds"]) => {
				let range = json!({ "start_at": body["begin_time"] });
				let mut refunds = self.refunds.clone();
				refunds.retain(|refund| {
					refund["location_id"] == body["location_id"]
						&& is_within(&range, &refund["created_at"])
						&& (body["status"].is_null()
							|| body["status"] == refund["status"])
				});
				ask.page("refunds", refunds, 100)
			}
			("GET", ["refunds", id]) => {
				json!({ "refund": Self::found(&self.refunds, id)? }).xok()
			}
			("POST", ["refunds"]) => self.once(ask, 45, Self::refund),
			("POST", ["online-checkout", "payment-links"]) => {
				self.once(ask, 192, |seller, body| {
					let id = seller.id("LINK");
					seller.links.push(body["order"].clone());
					json!({ "payment_link": {
						"id": id,
						"version": 1,
						"order_id": "MOCKLINKORDER",
						"url": format!("https://square.link/u/{id}"),
						"created_at": after(0),
					}})
					.xok()
				})
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}
}
