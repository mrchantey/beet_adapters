//! The store of a [`MockSite`]: both catalogs, its orders and what was paid.
use super::rows::*;
use super::site::*;
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

const STORES: &str = "215238eb-22a5-4c36-9e7b-e7c08025e04e";
const ONLY: &str = "00000000-0000-0000-0000-000000000000";
/// A variant of the first catalog, whose ids are the same in every product.
pub const SMALL_BLUE: &str = "00000000-0000-0002-0005-ad9cdc10d3b8";

impl MockSite {
	/// By [Product Object](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v1/catalog/product-object).
	pub fn sell_one(&mut self, changed: i64) {
		let index = self.products_one.len();
		let price = |price: f64, discounted: f64| {
			json!({ "currency": "USD", "price": price,
				"discountedPrice": discounted })
		};
		let variant = |id: &str, choices: Json, data: Json| {
			json!({ "id": id, "choices": choices, "variant": {
				"priceData": data, "sku": "WX-1", "visible": true } })
		};
		let mut product = json!({
			"id": id(PRODUCT, index),
			"name": format!("Paper {index}"),
			"visible": true,
			"productType": "physical",
			"sku": "WX-1",
			"priceData": price(12.5, 12.5),
			"manageVariants": false,
			"productOptions": [],
			"numericId": 1_577_088_000_000_i64 + index as i64,
			"lastUpdated": time(changed),
			"createdDate": time(changed),
			"variants": [variant(ONLY, json!({}), price(12.5, 12.5))],
		});
		let change = match index {
			1 => json!({
				"manageVariants": true,
				"productOptions": [
					{ "name": "Size", "optionType": "drop_down" },
					{ "name": "Color", "optionType": "color" },
				],
				"variants": [
					variant("00000000-0000-0001-0005-ad9cdc10d3b8",
						json!({ "Color": "Red", "Size": "S" }),
						price(12.5, 12.5)),
					variant(SMALL_BLUE,
						json!({ "Color": "Blue", "Size": "S" }),
						price(20., 15.)),
				],
			}),
			2 => json!({ "visible": false }),
			_ => json!({}),
		};
		merge(&mut product, change);
		self.products_one.push(product);
	}

	/// By [Product Object](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v3/products-v3/product-object).
	pub fn sell_three(&mut self, changed: i64) {
		let index = self.products_three.len();
		let variant = |count: usize, choices: &[(&str, &str)], price: Json| {
			json!({
				"id": id(VARIANT, index * 10 + count),
				"visible": true,
				"sku": "WX-1",
				"choices": choices
					.iter()
					.map(|(option, choice)| json!({ "optionChoiceNames": {
						"optionName": option, "choiceName": choice,
						"renderType": "TEXT_CHOICES" } }))
					.collect::<Vec<_>>(),
				"price": price,
			})
		};
		let paid = json!({ "actualPrice": usd(1_250) });
		let mut product = json!({
			"id": id(PRODUCT, index),
			"revision": "1",
			"name": format!("Paper {index}"),
			"visible": true,
			"currency": "USD",
			"options": [],
			"createdDate": time(changed),
			"updatedDate": time(changed),
			"variantsInfo": { "variants": [variant(0, &[], paid.clone())] },
		});
		let change = match index {
			1 => json!({
				"options": [{ "name": "Size" }, { "name": "Color" }],
				"variantsInfo": { "variants": [
					variant(0, &[("Color", "Red"), ("Size", "S")], paid.clone()),
					variant(1, &[("Color", "Blue"), ("Size", "S")], json!({
						"actualPrice": usd(1_500),
						"compareAtPrice": usd(2_000),
					})),
				] },
			}),
			2 => json!({ "visible": false }),
			_ => json!({}),
		};
		merge(&mut product, change);
		self.products_three.push(product);
	}

	pub fn sold(
		&mut self,
		method: &str,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> SiteAnswer {
		const PRODUCTS: Queried = Queried {
			name: "products",
			paging: "pagingMetadata",
			tells_next: true,
			filters: &["id", "slug", "createdDate", "updatedDate", "visible"],
			sorts: &["slug", "createdDate", "updatedDate", "visible"],
		};
		match (method, path) {
			// https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-versioning/get-catalog-version
			("GET", ["stores", "v3", "provision", "version"]) => {
				Ok(json!({ "catalogVersion": self.version }))
			}
			("POST", ["stores-reader", "v1", "products", "query"])
				if self.version == "V1_CATALOG" =>
			{
				self.query_one(body)
			}
			("POST", ["stores", "v3", "products", "query"])
				if self.version == "V3_CATALOG" =>
			{
				// which says none of the variants
				let rows = self
					.products_three
					.iter()
					.map(|product| {
						let mut product = product.clone();
						let fields = product.as_object_mut().unwrap();
						fields.remove("variantsInfo");
						fields.remove("currency");
						product
					})
					.collect::<Vec<_>>();
				PRODUCTS.page(
					&mut self.cursors,
					self.is_circling,
					&body["query"],
					&rows,
				)
			}
			("GET", ["stores", "v3", "products", id])
				if self.version == "V3_CATALOG" =>
			{
				let mut product = by_id(&self.products_three, id)?.clone();
				// each of these is said only where it is asked for
				let asked = params.get_all("fields");
				let has = |name: &str| asked.contains(&name);
				if !has("CURRENCY") {
					product.as_object_mut().unwrap().remove("currency");
				}
				if !has("VARIANT_OPTION_CHOICE_NAMES") {
					let variants = &mut product["variantsInfo"]["variants"];
					for variant in variants.as_array_mut().unwrap() {
						variant["choices"] = json!([]);
					}
				}
				Ok(json!({ "product": product }))
			}
			// the other catalog's
			_ => Err((
				428,
				"CATALOG_V3_CALLING_CATALOG_V1_API",
				"The site has the other catalog.",
			)),
		}
	}

	/// By [Query Products](https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v1/catalog/query-products),
	/// its filter and sort each JSON within a text.
	fn query_one(&self, body: &Json) -> SiteAnswer {
		const FILTERS: &[&str] =
			&["id", "name", "numericId", "lastUpdated", "createdDate"];
		let query = &body["query"];
		let inner = |name: &str| {
			serde_json::from_str::<Json>(query[name].as_str().unwrap_or("{}"))
				.map_err(|_| INVALID)
		};
		let (filter, sort) = (inner("filter")?, inner("sort")?);
		assert_eq!(sort, json!([{ "numericId": "asc" }]));
		let limit = query["paging"]["limit"].as_u64().unwrap() as usize;
		if limit > 100 {
			return Err(INVALID);
		}
		let mut found = Vec::new();
		for product in &self.products_one {
			let is_shown = product["visible"] == true
				|| body["includeHiddenProducts"] == true;
			if is_shown && matches(product, &filter, FILTERS)? {
				let mut product = product.clone();
				if body["includeVariants"] != true {
					product.as_object_mut().unwrap().remove("variants");
				}
				found.push(product);
			}
		}
		let total = found.len();
		found.truncate(limit);
		Ok(json!({
			"products": found,
			"metadata": { "items": limit, "offset": 0 },
			"totalResults": total,
		}))
	}

	/// By [Order Object](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/orders/order-object)
	/// and [List Transactions For Single Order](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-transactions/list-transactions-for-single-order).
	pub fn order(&mut self, changed: i64) {
		let index = self.orders.len();
		let line = |name: &str, reference: Json, quantity: i64| {
			json!({
				"id": id("88888888", 0),
				"productName": { "original": name, "translated": name },
				"catalogReference": reference,
				"quantity": quantity,
				"price": usd(1_250),
			})
		};
		// https://dev.wix.com/docs/api-reference/business-solutions/stores/catalog-v3/e-commerce-integration
		// a line names its variant, the one of a product without options too
		let only = json!({ "options": {}, "variantId": id(VARIANT, 0) });
		let of = |app: &str, options: Json| {
			json!({ "catalogItemId": id(PRODUCT, 1), "appId": app,
				"options": options })
		};
		let blue = json!({
			"options": { "Size": "S", "Color": "Blue" },
			"variantId": SMALL_BLUE,
		});
		let mut order = json!({
			"id": id(ORDER, index),
			"number": (10_001 + index).to_string(),
			"createdDate": time(changed - DAY),
			"updatedDate": time(changed),
			"lineItems": [
				line("Paper 1", of(STORES, blue), 2),
				line("Paper 0", json!({
					"catalogItemId": id(PRODUCT, 0), "appId": STORES,
					"options": only }), 1),
			],
			"buyerInfo": { "contactId": id(CONTACT, 1),
				"email": "person1@example.com" },
			"paymentStatus": "PAID",
			"fulfillmentStatus": "FULFILLED",
			"currency": "USD",
			"priceSummary": { "subtotal": usd(3_750), "total": usd(5_000) },
			"billingInfo": { "contactDetails": {
				"firstName": "Wren", "lastName": "Hill" } },
			"status": "APPROVED",
			"archived": false,
			"demo": false,
		});
		let change = match index {
			1 => json!({ "status": "PENDING",
				"fulfillmentStatus": "NOT_FULFILLED",
				"paymentStatus": "PENDING" }),
			2 => json!({ "status": "CANCELED",
				"paymentStatus": "FULLY_REFUNDED" }),
			3 => json!({ "fulfillmentStatus": "NOT_FULFILLED",
				"paymentStatus": "PENDING_MERCHANT" }),
			4 => json!({ "fulfillmentStatus": "PARTIALLY_FULFILLED",
				"paymentStatus": "PARTIALLY_PAID" }),
			5 => json!({ "demo": true }),
			6 => json!({ "status": "REJECTED",
				"paymentStatus": "DECLINED" }),
			7 => json!({ "fulfillmentStatus": "NOT_FULFILLED",
				"paymentStatus": "NOT_PAID" }),
			8 => json!({ "fulfillmentStatus": "NOT_FULFILLED",
				"paymentStatus": "NOT_PAID", "archived": true,
				"priceSummary": { "total": usd(0) } }),
			9 => json!({ "paymentStatus": "PARTIALLY_REFUNDED" }),
			10 => json!({ "status": "HELD", "paymentStatus": "UNSPECIFIED" }),
			// choices alone, another app's line, and one by the meter
			11 => json!({ "lineItems": [
				line("Paper 1", of(STORES, json!({
					"options": { "Size": "S" } })), 1),
				line("Workshop", of("13d21c63-b5ec-5912-8397-c3a5ddb27a97",
					json!({})), 1),
				{ "productName": { "original": "Cloth" }, "quantity": 1,
					"decimalQuantity": { "value": "2.75",
						"measurementUnit": "M" } },
			] }),
			_ => json!({}),
		};
		merge(&mut order, change);
		self.orders.push(order);

		// what was paid an hour before it last changed
		let payment = |count: usize, cents: i64, status: &str, paid: i64| {
			json!({
				"id": id(PAYMENT, index * 10 + count),
				"createdDate": time(paid),
				"updatedDate": time(changed),
				"amount": usd(cents),
				"status": status,
				"refundDisabled": false,
				"regularPaymentDetails": { "offlinePayment": false },
			})
		};
		let paid = changed - DAY / 24;
		let refund = |cents: i64, status: &str| {
			json!({
				"id": id(REFUND, index),
				"createdDate": time(changed),
				"transactions": [{
					"paymentId": id(PAYMENT, index * 10),
					"amount": usd(cents),
					"refundStatus": status,
					"externalRefund": false,
				}],
			})
		};
		let mut offline = payment(0, 5_000, "APPROVED", paid);
		offline["regularPaymentDetails"]["offlinePayment"] = true.into();
		let mut card = payment(0, 5_000, "APPROVED", paid);
		card["giftcardPaymentDetails"] = json!({ "obfuscatedCode": "***QXY1" });
		card.as_object_mut()
			.unwrap()
			.remove("regularPaymentDetails");
		let (payments, refunds) = match index {
			1 => (vec![payment(0, 5_000, "PENDING", paid)], vec![]),
			2 => (vec![payment(0, 5_000, "REFUNDED", paid)], vec![refund(
				5_000,
				"SUCCEEDED",
			)]),
			3 => (vec![payment(0, 5_000, "AUTHORIZED", paid)], vec![]),
			// a deposit and what came after it
			4 => (
				vec![
					payment(0, 1_000, "APPROVED", paid - DAY / 2),
					payment(1, 2_000, "APPROVED", paid),
				],
				vec![],
			),
			6 => (vec![payment(0, 5_000, "DECLINED", paid)], vec![]),
			7 | 8 => (vec![], vec![]),
			// one that failed gives nothing back
			9 => (vec![payment(0, 5_000, "PARTIALLY_REFUNDED", paid)], vec![
				refund(700, "FAILED"),
				refund(500, "PENDING"),
			]),
			12 => (vec![offline], vec![]),
			13 => (vec![card], vec![]),
			// by a plan, so with no money
			14 => {
				let mut plan = payment(0, 5_000, "APPROVED", paid);
				let fields = plan.as_object_mut().unwrap();
				fields.remove("regularPaymentDetails");
				fields.remove("amount");
				plan["membershipPaymentDetails"] =
					json!({ "membershipId": "plan" });
				(vec![plan], vec![])
			}
			_ => (vec![payment(0, 5_000, "APPROVED", paid)], vec![]),
		};
		self.transactions.push(json!({
			"orderId": id(ORDER, index),
			"payments": payments,
			"refunds": refunds,
		}));
	}

	/// The transactions of `order`, one there is none of having none.
	fn transactions(&self, order: &str) -> Json {
		self.transactions
			.iter()
			.find(|held| held["orderId"] == order)
			.cloned()
			.unwrap_or(json!({
				"orderId": order, "payments": [], "refunds": [],
			}))
	}

	/// By [Get Order Refundability](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-billing/get-order-refundability).
	fn refundability(&self, order: &str) -> SiteAnswer {
		by_id(&self.orders, order)?;
		let payments = self.transactions(order)["payments"]
			.as_array()
			.unwrap()
			.iter()
			.map(|payment| {
				let mut held = json!({ "payment": {
					"paymentId": payment["id"],
					"monetary": { "paid": payment["amount"] },
				} });
				let is_offline =
					payment["regularPaymentDetails"]["offlinePayment"] == true;
				let is_paid = ["APPROVED", "PARTIALLY_REFUNDED"]
					.contains(&payment["status"].as_str().unwrap());
				let change = match (is_offline, is_paid) {
					(true, _) => json!({
						"manuallyRefundable": { "reason": "OFFLINE" },
					}),
					(false, true) => json!({ "refundable": true }),
					_ => json!({ "nonRefundable": { "reason": "NOT_PAID" } }),
				};
				merge(&mut held, change);
				held
			})
			.collect::<Vec<_>>();
		Ok(json!({ "payments": payments }))
	}

	/// By [Refund Payments](https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-billing/refund-payments).
	fn give_back(&mut self, body: &Json) -> SiteAnswer {
		let order = body["orderId"].as_str().ok_or(INVALID)?;
		let asked = &body["paymentRefunds"][0];
		if asked["externalRefund"] == true {
			return Err(INVALID);
		}
		let made = self.made;
		let held = self
			.transactions
			.iter_mut()
			.find(|held| held["orderId"] == order)
			.ok_or((404, "ORDER_NOT_FOUND", "There is no such order."))?;
		let payment = held["payments"]
			.as_array_mut()
			.unwrap()
			.iter_mut()
			.find(|payment| payment["id"] == asked["paymentId"])
			.ok_or((404, "PAYMENT_NOT_FOUND", "There is no such payment."))?;
		// https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/order-transactions/list-transactions-for-single-order
		// a gift card is given back whole, and is then `VOIDED`
		if payment.get("giftcardPaymentDetails").is_some() {
			payment["status"] = "VOIDED".into();
		}
		let refund = json!({
			"id": id(REFUND, 9_000 + made),
			"createdDate": time(now()),
			"transactions": [{
				"paymentId": asked["paymentId"],
				"amount": asked["amount"],
				"refundStatus": "PENDING",
				"externalRefund": false,
			}],
			"details": { "reason": body["customerReason"] },
		});
		held["refunds"].as_array_mut().unwrap().push(refund.clone());
		let transactions = held.clone();
		self.made += 1;
		by_id_mut(&mut self.orders, order)?["updatedDate"] = time(now()).into();
		Ok(json!({ "refund": refund, "orderTransactions": transactions }))
	}

	pub fn bought(
		&mut self,
		method: &str,
		path: &[&str],
		body: &Json,
	) -> SiteAnswer {
		const ORDERS: Queried = Queried {
			name: "orders",
			paging: "metadata",
			tells_next: true,
			filters: &["id", "createdDate", "updatedDate", "status"],
			sorts: &["id", "createdDate", "updatedDate"],
		};
		match (method, path) {
			// By https://dev.wix.com/docs/api-reference/business-solutions/e-commerce/orders/orders/search-orders
			// two states are left out unless one is asked for
			("POST", ["orders", "search"]) => {
				let search = &body["search"];
				let is_first = search["cursorPaging"]["cursor"].is_null();
				let has_status = !search["filter"]["status"].is_null();
				let rows = self
					.orders
					.iter()
					.filter(|order| {
						!is_first
							|| has_status || !["PENDING", "REJECTED"]
							.contains(&order["status"].as_str().unwrap())
					})
					.map(|order| {
						// one it does not document is beyond its own filter
						let mut order = order.clone();
						if order["status"] == "HELD" {
							order["status"] = "APPROVED".into();
							order["was"] = "HELD".into();
						}
						order
					})
					.collect::<Vec<_>>();
				let mut answer = ORDERS.page(
					&mut self.cursors,
					self.is_circling,
					search,
					&rows,
				)?;
				for order in answer["orders"].as_array_mut().unwrap() {
					if order["was"] == "HELD" {
						order["status"] = "HELD".into();
					}
				}
				Ok(answer)
			}
			("GET", ["orders", id]) => {
				Ok(json!({ "order": by_id(&self.orders, id)? }))
			}
			("GET", ["payments", "orders", id]) => {
				Ok(json!({ "orderTransactions": self.transactions(id) }))
			}
			("POST", ["payments", "list-by-ids"]) => {
				let ids = body["orderIds"].as_array().ok_or(INVALID)?;
				if !(1..=100).contains(&ids.len()) {
					return Err(INVALID);
				}
				Ok(json!({ "orderTransactions": ids
					.iter()
					.map(|id| self.transactions(id.as_str().unwrap()))
					.collect::<Vec<_>>() }))
			}
			("POST", ["order-billing", "get-order-refundability"]) => {
				self.refundability(body["orderId"].as_str().ok_or(INVALID)?)
			}
			("POST", ["order-billing", "refund-payments"]) => {
				self.give_back(body)
			}
			_ => Err(MISSING),
		}
	}
}
