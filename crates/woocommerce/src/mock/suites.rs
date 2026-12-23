//! The suites of every contract of [`WooCommerce`], and what is its own.
use super::shop::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

const HOOK: &str = "https://us.example.com/changes/hook/woocommerce";

/// A shop of the mock, and what `product` says of it.
fn scene(product: &str) -> String {
	format!(
		r#"<WooCommerceAccount bx:ref="shop" name="shop"
			site="https://shop.example.com" key="ck_beetmania"
			secret="woocommerce"/>
		<WooCommerce account=$entity:shop {product}/>"#
	)
}

fn transport(mock: &MockWooCommerce) -> MockTransport {
	MockTransport::new(mock.clone()).with_secret("woocommerce", SECRET)
}

fn product(index: u64) -> CatalogProductId {
	CatalogProductId::parse(&format!("{}", PRODUCTS + index)).unwrap()
}

fn order(index: u64) -> OrderId {
	OrderId::parse(&format!("{}", ORDERS + index)).unwrap()
}

fn payment(index: u64) -> PaymentId {
	PaymentId::parse(&format!("{}", ORDERS + index)).unwrap()
}

fn customer(index: u64) -> ContactId {
	ContactId::parse(&format!("{}", CUSTOMERS + index)).unwrap()
}

fn aud(minor_units: i64) -> Money {
	Money::from_minor_units(minor_units, Currency::parse("AUD").unwrap())
}

fn kind(err: BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

/// The client the scene's one shop landed.
async fn client(scene: &MockScene) -> WooCommerceShop {
	scene
		.world()
		.with_state::<Query<&WooCommerceShop>, _>(|query| {
			query.iter().next().cloned()
		})
		.await
		.unwrap()
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_catalog() {
	let ids = CatalogMockIds {
		products: (0..MANY).map(product).collect(),
		product: product(0),
		price: aud(1_250),
		varied: (product(1), VARIED as usize),
		withdrawn: Some(product(2)),
	};
	transport(&MockWooCommerce::default())
		.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let whole = catalog.get(product(0)).await?.unwrap();
			whole.name.xpect_eq("Pen & Ink");
			whole.variants[0].name.clone().xpect_eq("Pen & Ink");
			let varied = catalog.get(product(1)).await?.unwrap();
			varied.variants[0].name.clone().xpect_eq("Blue 0, any Size");
			varied.variants[1].name.clone().xpect_eq("Blue 1, M");
			// what has no one price of its own says so
			for index in [4, 5, 6] {
				let read = catalog.get(product(index)).await?.unwrap();
				read.variants.len().xpect_eq(1);
				matches!(read.variants[0].price, Price::Unknown(_))
					.xpect_true();
			}
			// a variation is no product, though its id is answered as one
			let variation = CatalogProductId::parse(&VARIATIONS.to_string())?;
			catalog.get(variation).await?.xpect_none();
			Catalog::run(catalog, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_orders() {
	let mock = MockWooCommerce::default();
	let first = mock.shop().orders[0].clone();
	let line = |name: &str, variant: Option<u64>, quantity: &str| OrderLine {
		name: name.into(),
		variant: variant.map(|id| VariantId::parse(&id.to_string()).unwrap()),
		quantity: Decimal::parse(quantity).unwrap(),
	};
	let whole = Order {
		id: order(0),
		number: "3000".into(),
		created: Timestamp::from_secs(first.created),
		changed: Timestamp::from_secs(first.modified),
		status: OrderStatus::Open,
		payment: OrderPayment::Paid,
		total: aud(5_000),
		buyer: Buyer {
			contact: Some(customer(1)),
			name: Some("Wren O'Hill".into()),
			email: Some("wren@example.com".into()),
		},
		is_test: false,
		lines: vec![
			line("Notebook - Blue 1, M", Some(VARIATIONS + 1), "2"),
			line("Pen & Ink", Some(PRODUCTS), "2"),
			line("Something gone", None, "1"),
		],
	};
	let state = |index, status, payment| (order(index), status, payment);
	let ids = OrderMockIds {
		orders: (0..MANY).map(order).collect(),
		order: whole,
		states: vec![
			state(2, OrderStatus::Canceled, OrderPayment::Unpaid),
			state(3, OrderStatus::Open, OrderPayment::Pending),
			state(4, OrderStatus::Completed, OrderPayment::Paid),
			state(5, OrderStatus::Open, OrderPayment::Unpaid),
			state(6, OrderStatus::Open, OrderPayment::Failed),
			state(7, OrderStatus::Unplaced, OrderPayment::Unpaid),
			state(8, OrderStatus::Completed, OrderPayment::Paid),
			state(9, OrderStatus::Completed, OrderPayment::PartlyRefunded),
			state(10, OrderStatus::Completed, OrderPayment::Refunded),
			state(
				11,
				OrderStatus::Unknown("packed".into()),
				OrderPayment::Paid,
			),
		],
		long: Some((order(1), 45)),
		old: Some(OrderId::parse(&(ORDERS - 1).to_string()).unwrap()),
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
async fn keeps_payments() {
	let mock = MockWooCommerce::default();
	let gateway = mock.clone();
	let ids = PaymentMockIds {
		// a cart nobody placed and an order of nothing have none
		payments: (0..MANY)
			.filter(|index| ![7, 8].contains(index))
			.map(payment)
			.collect(),
		paid: payment(0),
		held: None,
		order: Some((order(4), vec![payment(4)])),
		fail_refund: Some(FailMockRefund::new(move |id| {
			gateway.shop().remove_refund(id)
		})),
		links: None,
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
async fn keeps_contacts() {
	let ids = ContactMockIds {
		contacts: (0..MANY).map(customer).collect(),
		archived: None,
		contact: customer(1),
		email: "Person1@Example.com".into(),
		details: ContactDetails {
			given_name: Some("Wren".into()),
			family_name: Some("Hill".into()),
			display_name: None,
			email: Some("wren@example.com".into()),
			phone: Some("+61255501234".into()),
			company_name: Some("Wren Hill Paper".into()),
			custom_fields: [
				("birthday".into(), Value::str("1990-01-02")),
				("tags".into(), value!(["a", "b"])),
			]
			.into(),
		},
	};
	transport(&MockWooCommerce::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	let feeds =
		["catalog", "orders", "payments", "contacts"].map(async |resource| {
			// a shop each, an order being a change of its payment too
			transport(&MockWooCommerce::default())
				.run(
					&scene(&format!(r#"watch=["{resource}"]"#)),
					async move |scene| {
						let feed = scene.feed(resource).await?;
						ChangeChecks::new(&scene.mock).feed(&feed).await
					},
				)
				.await
		});
	for answer in async_ext::join_all(feeds).await {
		answer.unwrap();
	}
}

/// Every product saved at once, as an import does, is more than a page of one
/// second.
#[beet::test]
async fn walks_through_one_second() {
	let mock = MockWooCommerce::default();
	let second = mock.shop().products[0].modified;
	for product in &mut mock.shop().products {
		product.modified = second;
	}
	let books = mock.clone();
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let since = Timestamp::from_secs(second);
			let mut seen = Vec::new();
			let mut page = None;
			loop {
				let Paged { items, next } =
					catalog.list(Some(since), page).await?;
				seen.extend(items.into_iter().map(|product| product.id));
				page = next;
				if page.is_none() {
					break;
				}
				// one already listed changes, which moves every row after it
				let last = seen.last().unwrap().to_string();
				books
					.shop()
					.products
					.iter_mut()
					.find(|product| product.id.to_string() == last)
					.unwrap()
					.modified = second + 60;
			}
			seen.sort();
			seen.dedup();
			seen.len().xpect_eq(MANY as usize);
			// a shop that does not heed what to leave out says so
			books.shop().ignores_exclude = true;
			let next = catalog.list(Some(since), None).await?.next;
			let answer = catalog.list(Some(since), next).await;
			kind(answer.unwrap_err()).xpect_eq(ApiFailureKind::Invalid);
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn reads_each_payment() {
	transport(&MockWooCommerce::default())
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			for (index, status, refunded) in [
				(0, PaymentStatus::Paid, 0),
				(2, PaymentStatus::Canceled, 0),
				(3, PaymentStatus::Pending, 0),
				(6, PaymentStatus::Failed, 0),
				(9, PaymentStatus::Paid, 500),
				(10, PaymentStatus::Paid, 5_000),
			] {
				let read = payments.get(payment(index)).await?.unwrap();
				(read.status, read.amount, read.refunded).xpect_eq((
					status,
					aud(5_000),
					aud(refunded),
				));
			}
			for index in [7, 8] {
				payments.get(payment(index)).await?.xpect_none();
			}
			OK
		})
		.await
		.unwrap();
}

/// The buyer has the money of a refund a person removed from the shop, so it
/// is sent again neither as the same decision nor as another.
#[beet::test]
async fn pays_no_buyer_twice() {
	let mock = MockWooCommerce::default();
	let books = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			const DAY: Duration = Duration::from_secs(24 * 60 * 60);
			let payments = scene.handle::<Payments>().await?;
			let refund = async |index, amount| {
				payments
					.refund(RefundRequest {
						payment: payment(index),
						amount: aud(amount),
						refunded_before: aud(0),
					})
					.await
			};
			let paid_back = |index: usize| books.shop().orders[index].paid_back;
			let sent = refund(0, 1_000).await?;
			books.shop().remove_refund(&sent.id);
			payments
				.get(payment(0))
				.await?
				.unwrap()
				.refunded
				.xpect_eq(aud(0));
			for days in [0, 300] {
				scene.pass_time(DAY * days).await?;
				for amount in [1_000, 700] {
					let err = refund(0, amount).await.unwrap_err();
					err.to_string()
						.xpect_contains(&*sent.id)
						.xpect_contains("Look at the gateway");
					kind(err).xpect_eq(ApiFailureKind::OutcomeUnknown);
				}
			}
			paid_back(0).xpect_eq(1_000);
			// no other order waits on it
			refund(4, 1_000).await?;
			paid_back(4).xpect_eq(1_000);
			OK
		})
		.await
		.unwrap();
}

/// One paid by a transfer, and one whose gateway was taken away, are given back
/// by a person.
#[beet::test]
async fn refunds_only_through_a_gateway() {
	let mock = MockWooCommerce::default();
	let books = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			for (index, method) in [(12, "bacs"), (13, "closed_down")] {
				payments
					.refund(RefundRequest {
						payment: payment(index),
						amount: aud(1_000),
						refunded_before: aud(0),
					})
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(method)
					.xpect_contains("nothing was sent");
				books.shop().orders[index as usize]
					.refunds
					.len()
					.xpect_eq(0);
			}
			OK
		})
		.await
		.unwrap();
}

/// A field is written by the row it is held in, and cleared alone.
#[beet::test]
async fn keeps_custom_fields() {
	let mock = MockWooCommerce::default();
	mock.shop().customers[2].meta = vec![
		(1, "note".into(), json!("milk")),
		(2, "note".into(), json!("bread")),
		(3, "vip".into(), json!(true)),
	];
	let books = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let write = |name: &str, field| ContactUpdate {
				custom_fields: [(name.into(), field)].into(),
				..default()
			};
			let set = || FieldUpdate::Set(Value::str("eggs"));
			let updated =
				contacts.update(customer(2), write("note", set())).await?;
			updated.details.custom_fields["note"]
				.clone()
				.xpect_eq(Value::str("eggs"));
			let rows = books.shop().customers[2].meta.clone();
			rows.xpect_eq(vec![
				(1, "note".into(), json!("eggs")),
				(3, "vip".into(), json!(true)),
			]);
			let updated = contacts
				.update(customer(2), write("note", FieldUpdate::Clear))
				.await?;
			updated.details.custom_fields.len().xpect_eq(1);
			// the site's own
			contacts
				.update(customer(2), write("_secret", set()))
				.await
				.xpect_err();
			// a key that is not shown them would lose them
			books.shop().is_admin = false;
			contacts.get(customer(2)).await?.xpect_some();
			let refused = contacts
				.update(customer(2), write("vip", set()))
				.await
				.unwrap_err();
			kind(refused).xpect_eq(ApiFailureKind::Forbidden);
			let details = ContactDetails {
				email: Some("new@example.com".into()),
				custom_fields: [("vip".into(), Value::Bool(true))].into(),
				..default()
			};
			contacts
				.create(details, CallToken::mint())
				.await
				.xpect_err();
			books.shop().customers.len().xpect_eq(MANY as usize + 1);
			OK
		})
		.await
		.unwrap();
}

/// An address is one account's, whatever its case and whoever has it.
#[beet::test]
async fn says_what_another_customer_holds() {
	transport(&MockWooCommerce::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let email = |email: &str| ContactUpdate {
				email: FieldUpdate::Set(email.into()),
				..default()
			};
			let failure = |err: BevyError| {
				err.downcast_ref::<ContactError>().cloned().unwrap()
			};
			let taken = ContactError::Taken {
				field: "email".into(),
			};
			let missing = ContactError::Missing {
				field: "email".into(),
			};
			let details = |email: Option<&str>| ContactDetails {
				given_name: Some("Wren".into()),
				email: email.map(SmolStr::from),
				..default()
			};
			let create = async |email| {
				contacts
					.create(details(email), CallToken::mint())
					.await
					.unwrap_err()
			};
			failure(create(Some("ADMIN@example.com")).await)
				.xpect_eq(taken.clone());
			failure(create(None).await).xpect_eq(missing.clone());
			let answer = contacts
				.update(customer(1), email("person2@example.com"))
				.await;
			failure(answer.unwrap_err()).xpect_eq(taken);
			// their own in another case is theirs already
			contacts
				.update(customer(1), email("PERSON1@example.com"))
				.await?;
			let clear = ContactUpdate {
				email: FieldUpdate::Clear,
				..default()
			};
			let answer = contacts.update(customer(1), clear).await;
			failure(answer.unwrap_err()).xpect_eq(missing);
			let answer = contacts
				.update(ContactId::parse("5")?, email("new@example.com"))
				.await;
			kind(answer.unwrap_err()).xpect_eq(ApiFailureKind::NotFound);
			OK
		})
		.await
		.unwrap();
}

/// How many of a thing there are, those of the whole product where that is what
/// is counted.
#[beet::test]
async fn counts_its_stock() {
	let markup = format!(
		"<Router>{}</Router>",
		scene(r#"verbs=["woocommerce/stock"]"#)
	);
	transport(&MockWooCommerce::default())
		.run(&markup, async move |scene| {
			let router = scene
				.world()
				.with_state::<Query<Entity, With<Router>>, _>(|routers| {
					routers.iter().next()
				})
				.await
				.unwrap();
			let text = scene
				.world()
				.entity(router)
				.exchange(Request::get("woocommerce/stock/2001"))
				.await
				.into_result()
				.await?
				.text()
				.await?;
			let level =
				|available: Option<i64>, status: &str| WooCommerceStockLevel {
					available: available.map(|count| {
						Decimal::from_millionths(count as i128 * 1_000_000)
					}),
					status: status.into(),
				};
			serde_json::from_str::<WooCommerceStockLevel>(&text)?
				.xpect_eq(level(Some(-2), "onbackorder"));
			let shop = client(&scene).await;
			for (variant, held) in [
				("1000", Some(level(Some(12), "instock"))),
				("1003", Some(level(None, "instock"))),
				("1", None),
			] {
				shop.stock(VariantId::parse(variant)?).await?.xpect_eq(held);
			}
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn takes_its_deliveries() {
	let mock = MockWooCommerce::default();
	let books = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"watch=["catalog", "orders", "payments"]"#),
			async move |scene| {
				let hook = scene.hook().await?;
				let secret = async || {
					hook.minted
						.get()
						.await
						.unwrap()
						.unwrap()
						.expose()
						.to_string()
				};
				hook.hook
					.register(Url::parse(HOOK)?, hook.minted.clone())
					.await?;
				let good = MockWooCommerce::delivery(
					"order.updated",
					&secret().await,
					books.order(ORDERS),
				);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries { good, old: None })
					.await?;
				let deliver = async |request: Request| {
					let (parts, body) = request.into_parts();
					let body = body.into_bytes().await?;
					hook.deliver(&parts, &body, Timestamp::now()).await
				};
				let catalog = scene.feed("catalog").await?;
				let payments = scene.feed("payments").await?;
				catalog.pass().await?;
				let paid = payments.pass().await?.landed;
				// what a webhook is made with is taken, and does nothing
				deliver(MockWooCommerce::ping()).await?.xpect_some();
				catalog.pass().await?.landed.xpect_eq(0);
				// a variation is its product, and one gone is told of
				let secret = secret().await;
				let changed = wire_time(Timestamp::now().secs());
				for (topic, body, landed) in [
					(
						"product.updated",
						json!({
							"id": VARIATIONS,
							"type": "variation",
							"parent_id": PRODUCTS + 1,
							"date_modified_gmt": changed,
						}),
						1,
					),
					("product.deleted", json!({ "id": PRODUCTS + 9 }), 2),
					("product.deleted", json!({ "id": PRODUCTS + 9 }), 2),
				] {
					deliver(MockWooCommerce::delivery(topic, &secret, body))
						.await?
						.xpect_some();
					catalog.pass().await?.landed.xpect_eq(landed);
				}
				// an order of nothing is no payment
				let free = books.order(ORDERS + 8);
				deliver(MockWooCommerce::delivery(
					"order.updated",
					&secret,
					free,
				))
				.await?
				.xpect_some();
				payments.pass().await?.landed.xpect_eq(paid);
				OK
			},
		)
		.await
		.unwrap();
}

/// A webhook for each topic, turned on again where the shop had turned it off,
/// and unregistering leaves another machine's alone.
#[beet::test]
async fn registers_what_it_watches() {
	let mock = MockWooCommerce::default();
	let books = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"watch=["orders", "payments", "contacts"]"#),
			async move |scene| {
				let hook = scene.hook().await?;
				let other = "https://eu.example.com/hook";
				books.shop().webhooks.push(json!({
					"id": 1,
					"topic": "coupon.created",
					"delivery_url": HOOK,
					"status": "active",
				}));
				for url in [other, HOOK, HOOK] {
					for webhook in &mut books.shop().webhooks {
						webhook["status"] = "disabled".into();
					}
					hook.hook
						.register(Url::parse(url)?, hook.minted.clone())
						.await?
						.xpect_none();
				}
				let topics = |url: &str| {
					books
						.shop()
						.webhooks
						.iter()
						.filter(|webhook| webhook["delivery_url"] == url)
						.map(|webhook| {
							format!(
								"{} {}",
								webhook["topic"].as_str().unwrap(),
								webhook["status"].as_str().unwrap()
							)
						})
						.collect::<Vec<_>>()
				};
				topics(HOOK).xpect_eq(vec![
					"order.created active".to_string(),
					"order.updated active".into(),
					"order.deleted active".into(),
					"customer.created active".into(),
					"customer.updated active".into(),
					"customer.deleted active".into(),
				]);
				hook.hook.unregister(Url::parse(HOOK)?).await?;
				topics(HOOK).len().xpect_eq(0);
				topics(other).len().xpect_eq(6);
				OK
			},
		)
		.await
		.unwrap();
}

/// A key is proven by what it reads, and its shop is its address.
#[beet::test]
async fn names_its_shop() {
	transport(&MockWooCommerce::default())
		.run(&scene(""), async move |scene| {
			let account = scene
				.world()
				.with_state::<Query<&VendorAccount>, _>(|query| {
					query.iter().next().cloned()
				})
				.await
				.unwrap();
			account
				.check()
				.await?
				.id
				.xpect_eq(Some("shop.example.com".into()));
			OK
		})
		.await
		.unwrap();
}
