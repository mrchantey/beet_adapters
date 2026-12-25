//! The suites of every contract of [`Shopify`], and what is its own.
use super::books::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

const HOOK: &str = "https://us.example.com/changes/hook/shopify";

/// A shop of the mock, and what `product` says of it.
fn scene(product: &str) -> String {
	format!(
		r#"<ShopifyAccount bx:ref="shop" name="shop" shop="wren-hill"
			client_id="beetmania" secret="shopify"/>
		<Shopify account=$entity:shop {product}/>"#
	)
}

fn transport(mock: &MockShopify) -> MockTransport {
	MockTransport::new(mock.clone()).with_secret("shopify", SECRET)
}

fn order(index: usize) -> OrderId {
	OrderId::parse(&format!("{}", 3_000 + index)).unwrap()
}

fn payment(index: usize, place: usize) -> PaymentId {
	let order = 3_000 + index;
	PaymentId::parse(&format!("{order}:{}", order * 100 + place)).unwrap()
}

fn customer(index: usize) -> ContactId {
	ContactId::parse(&format!("{}", 7_000 + index)).unwrap()
}

fn usd(minor_units: i64) -> Money {
	Money::from_minor_units(minor_units, Currency::parse("USD").unwrap())
}

/// The client the scene's one shop landed.
async fn client(scene: &MockScene) -> ShopifyClient {
	scene
		.world()
		.with_state::<Query<&ShopifyClient>, _>(|query| {
			query.iter().next().cloned()
		})
		.await
		.unwrap()
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_catalog() {
	let product = |index: usize| {
		CatalogProductId::parse(&format!("{}", 1_000 + index)).unwrap()
	};
	let ids = CatalogMockIds {
		products: (0..MANY).map(product).collect(),
		product: product(0),
		price: usd(1_250),
		varied: (product(1), 45),
		withdrawn: Some(product(2)),
	};
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			// a product without variants is its own, by its own name
			let whole = catalog.get(product(0)).await?.unwrap();
			whole.variants[0].name.clone().xpect_eq(whole.name);
			// sold to whoever has its link
			catalog
				.get(product(3))
				.await?
				.unwrap()
				.is_offered
				.xpect_true();
			Catalog::run(catalog, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_orders() {
	let mock = MockShopify::default();
	let time = |key: &str| {
		Timestamp::parse_iso8601(mock.books().orders[0][key].as_str().unwrap())
			.unwrap()
	};
	let quantity = Decimal::parse("2").unwrap();
	let whole = Order {
		id: order(0),
		number: "#3000".into(),
		created: time("createdAt"),
		changed: time("updatedAt"),
		status: OrderStatus::Open,
		payment: OrderPayment::Paid,
		// as its buyer was shown it, not as its shop counts
		total: usd(5_000),
		buyer: Buyer {
			contact: Some(customer(1)),
			name: Some("Wren Hill".into()),
			email: Some("wren@example.com".into()),
		},
		is_test: false,
		lines: vec![
			OrderLine {
				name: "Notebook - Ruled".into(),
				variant: Some(VariantId::parse("20000").unwrap()),
				quantity,
			},
			OrderLine {
				name: "Gift wrap".into(),
				variant: None,
				quantity,
			},
		],
	};
	let ids = OrderMockIds {
		orders: (0..MANY).map(order).collect(),
		order: whole,
		states: vec![
			(order(2), OrderStatus::Canceled, OrderPayment::Unpaid),
			(order(3), OrderStatus::Open, OrderPayment::Pending),
			(order(4), OrderStatus::Completed, OrderPayment::Paid),
			(order(9), OrderStatus::Open, OrderPayment::PartlyRefunded),
		],
		long: Some((order(1), 45)),
		old: Some(OrderId::parse("2999").unwrap()),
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
	let mock = MockShopify::default();
	let bank = mock.clone();
	let ids = PaymentMockIds {
		payments: vec![
			payment(0, 0),
			payment(2, 0),
			payment(3, 0),
			payment(4, 0),
			payment(5, 0),
			payment(5, 1),
			payment(6, 0),
			payment(7, 0),
			payment(9, 0),
		],
		paid: payment(0, 0),
		held: Some(payment(3, 0)),
		order: Some((order(5), vec![payment(5, 0), payment(5, 1)])),
		fail_refund: Some(FailMockRefund::new(move |id| {
			bank.books().fail_refund(id)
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
		contacts: (0..CUSTOMERS).map(customer).collect(),
		archived: None,
		contact: customer(1),
		email: "Person1@Example.com".into(),
		details: ContactDetails {
			given_name: Some("Wren".into()),
			family_name: Some("Hill".into()),
			email: Some("wren@example.com".into()),
			phone: Some("+61255501234".into()),
			custom_fields: [
				("custom.birthday".into(), Value::str("1990-01-02")),
				("custom.points".into(), Value::Int(12)),
				("loyalty.member".into(), Value::Bool(true)),
			]
			.into(),
			..default()
		},
	};
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_newsletter() {
	let shop = AudienceId::parse("548380009").unwrap();
	let ids = NewsletterMockIds {
		audiences: vec![shop.clone()],
		audience: shop,
		confirmed: None,
		missing: AudienceId::parse("1").unwrap(),
		// the last is known by a phone alone
		subscriptions: (0..CUSTOMERS - 1)
			.map(|index| {
				let state = match index % 5 {
					0 => SubscriptionState::NotSubscribed,
					1 => SubscriptionState::Subscribed,
					2 => SubscriptionState::Pending,
					3 => SubscriptionState::Unsubscribed,
					_ => SubscriptionState::Undeliverable,
				};
				(format!("Person{index}@Example.com").into(), state)
			})
			.collect(),
		campaigns: Vec::new(),
		report: None,
	};
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
			let newsletter = scene.handle::<NewsletterClient>().await?;
			NewsletterClient::run(newsletter, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	let feeds = ["catalog", "orders", "payments", "contacts", "subscriptions"]
		.map(async |resource| {
			// a shop each, an order being a change of its payments too
			transport(&MockShopify::default())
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

/// A shop closed or unpaid is watched no more.
#[beet::test]
async fn ends_with_the_shop() {
	transport(&MockShopify::default())
		.run(&scene(r#"watch=["orders"]"#), async move |scene| {
			let feed = scene.feed("orders").await?;
			feed.pass().await?;
			let refuse = |refusal| {
				scene.mock.fail_next(MockFault::Refuse(refusal));
			};
			refuse(MockRefusal::Forbidden);
			let err = feed.pass().await.unwrap_err();
			WatchEnded::is(&err).xpect_true();
			// a token that lapsed is traded for another
			refuse(MockRefusal::LapsedToken);
			feed.pass().await?;
			OK
		})
		.await
		.unwrap();
}

/// An authorization and what was taken of it are one payment, and each says
/// what truly changed hands.
#[beet::test]
async fn reads_each_payment() {
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			for (id, status, amount, refunded) in [
				(payment(0, 0), PaymentStatus::Paid, 5_000, 0),
				(payment(2, 0), PaymentStatus::Canceled, 5_000, 0),
				(payment(3, 0), PaymentStatus::Authorized, 5_000, 0),
				(payment(4, 0), PaymentStatus::Paid, 4_500, 0),
				(payment(6, 0), PaymentStatus::Pending, 5_000, 0),
				(payment(7, 0), PaymentStatus::Paid, 3_750, 0),
				(payment(9, 0), PaymentStatus::Paid, 5_000, 500),
			] {
				let read = payments.get(id).await?.unwrap();
				(read.status, read.amount, read.refunded).xpect_eq((
					status,
					usd(amount),
					usd(refunded),
				));
				read.is_test.xpect_true();
			}
			// a capture is no payment of its own, nor is another's order
			payments.get(payment(4, 1)).await?.xpect_none();
			payments
				.get(PaymentId::parse("3000:300400")?)
				.await?
				.xpect_none();
			payments
				.get(PaymentId::parse("300000")?)
				.await?
				.xpect_none();
			let free = PaymentScope::Order(order(8));
			payments.list(free, None).await?.items.len().xpect_eq(0);
			OK
		})
		.await
		.unwrap();
}

/// What was taken in two parts goes back from both.
#[beet::test]
async fn refunds_across_captures() {
	let mock = MockShopify::default();
	let books = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			let refund = |amount, before| {
				payments.refund(RefundRequest {
					payment: payment(4, 0),
					amount: usd(amount),
					refunded_before: usd(before),
				})
			};
			refund(1_000, 0).await?.amount.xpect_eq(usd(1_000));
			refund(3_000, 1_000).await?.amount.xpect_eq(usd(3_000));
			let parts = books.books().refunds[1]["transactions"]["$list"]
				.as_array()
				.unwrap()
				.iter()
				.map(|part| {
					part["amountSet"]["presentmentMoney"]["amount"].clone()
				})
				.collect::<Vec<_>>();
			parts.xpect_eq(vec![json!("20.00"), json!("10.00")]);
			payments
				.get(payment(4, 0))
				.await?
				.unwrap()
				.refunded
				.xpect_eq(usd(4_000));
			OK
		})
		.await
		.unwrap();
}

/// A server error may follow a change that was saved, so a refund is asked
/// again under its key, and what has none is told as unknown.
#[beet::test(timeout_ms = 30_000)]
async fn takes_a_server_error_for_no_refusal() {
	let mock = MockShopify::default();
	let books = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"verbs=["payments", "contacts"]"#),
			async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				books.books().breaks_next_write = true;
				payments
					.refund(RefundRequest {
						payment: payment(0, 0),
						amount: usd(1_000),
						refunded_before: usd(0),
					})
					.await?
					.amount
					.xpect_eq(usd(1_000));
				books.books().refunds.len().xpect_eq(1);
				let contacts = scene.handle::<ContactBook>().await?;
				books.books().breaks_next_write = true;
				let details = ContactDetails {
					email: Some("wren@example.com".into()),
					..default()
				};
				contacts
					.create(details, CallToken::mint())
					.await
					.unwrap_err()
					.downcast_ref::<ApiError>()
					.unwrap()
					.failure
					.kind
					.xpect_eq(ApiFailureKind::OutcomeUnknown);
				OK
			},
		)
		.await
		.unwrap();
}

/// A refund made elsewhere between the read and the act is found by the
/// refusal.
#[beet::test]
async fn says_what_another_refunded() {
	let mock = MockShopify::default();
	let books = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let shopify = client(&scene).await;
			let asked = |amount: i64| RefundRequest {
				payment: payment(9, 0),
				amount: usd(amount),
				refunded_before: usd(0),
			};
			// the loose refund counts toward the one payment there is, though
			// Shopify itself does not say so
			shopify
				.send_refund(asked(4_600), CallToken::mint())
				.await
				.unwrap_err()
				.downcast_ref::<CommerceError>()
				.cloned()
				.xpect_eq(Some(CommerceError::PastRemaining {
					asked: usd(4_600),
					remaining: usd(4_500),
				}));
			books.books().refunds.len().xpect_eq(0);
			OK
		})
		.await
		.unwrap();
}

/// An app without `read_all_orders` reads sixty days, and says so of more.
#[beet::test]
async fn says_how_far_back_it_reaches() {
	let range = |days: u32| TimeRange {
		since: Timestamp::now() - Duration::from_secs(86_400) * days,
		until: Timestamp::now(),
	};
	for (scope, is_whole) in [
		("read_orders,read_products", false),
		("read_all_orders,read_orders", true),
	] {
		transport(&MockShopify::default())
			.with_scope(scope)
			.run(&scene(r#"verbs=["orders"]"#), async move |scene| {
				let orders = scene.handle::<Orders>().await?;
				orders.list(range(59), None).await?;
				let limit = orders.list(range(61), None).await.err();
				limit.is_none().xpect_eq(is_whole);
				limit
					.is_none_or(|err| {
						matches!(
							err.downcast_ref::<CommerceError>(),
							Some(CommerceError::HistoryLimit { .. })
						)
					})
					.xpect_true();
				OK
			})
			.await
			.unwrap();
	}
}

/// What an app may not see of a buyer is unknown, and of a customer is an
/// error, since it would be written back as nothing.
#[beet::test]
async fn never_takes_a_hidden_field_for_an_empty_one() {
	let mock = MockShopify::default();
	mock.books().hidden = vec!["email", "customer"];
	let books = mock.clone();
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let orders = scene.handle::<Orders>().await?;
			let read = orders.get(order(0)).await?.unwrap();
			read.buyer.xpect_eq(Buyer::default());
			read.lines.len().xpect_eq(2);
			books.books().hidden = vec!["defaultEmailAddress"];
			let is_refused = |err: BevyError| {
				err.downcast_ref::<ApiError>()
					.is_some_and(|err| {
						err.failure.kind == ApiFailureKind::MissingScope
					})
					.xpect_true();
			};
			let contacts = scene.handle::<ContactBook>().await?;
			is_refused(contacts.get(customer(1)).await.unwrap_err());
			let newsletter = scene.handle::<NewsletterClient>().await?;
			is_refused(
				newsletter
					.subscription(
						AudienceId::parse("548380009")?,
						"Person1@Example.com".into(),
					)
					.await
					.unwrap_err(),
			);
			OK
		})
		.await
		.unwrap();
}

/// Fields past the first page are read, and one is written as the type it is
/// and cleared alone.
#[beet::test]
async fn keeps_custom_fields() {
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let read = contacts.get(customer(2)).await?.unwrap();
			read.details.custom_fields.len().xpect_eq(45);
			let updated = contacts
				.update(customer(2), ContactUpdate {
					custom_fields: [
						("custom.note0".into(), FieldUpdate::Clear),
						(
							"custom.note1".into(),
							FieldUpdate::Set(Value::str("milk")),
						),
						(
							"custom.tags".into(),
							FieldUpdate::Set(value!(["a", "b"])),
						),
					]
					.into(),
					..default()
				})
				.await?;
			let fields = updated.details.custom_fields;
			fields.len().xpect_eq(45);
			fields.get("custom.note0").xpect_none();
			fields["custom.note1"].clone().xpect_eq(Value::str("milk"));
			fields["custom.tags"].clone().xpect_eq(value!(["a", "b"]));
			// names no metafield
			let sent = scene.mock.calls().len();
			contacts
				.update(customer(2), ContactUpdate {
					custom_fields: [("vip".into(), FieldUpdate::Clear)].into(),
					..default()
				})
				.await
				.xpect_err();
			scene.mock.calls().len().xpect_eq(sent);
			OK
		})
		.await
		.unwrap();
}

/// One address and one number are one customer's, and nobody there is told as
/// that.
#[beet::test]
async fn says_what_another_customer_holds() {
	transport(&MockShopify::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let taken = |err: BevyError, field: &str| {
				err.downcast_ref::<ContactError>().cloned().xpect_eq(Some(
					ContactError::Taken {
						field: field.into(),
					},
				));
			};
			let details = ContactDetails {
				email: Some("Person1@Example.com".into()),
				..default()
			};
			let answer = contacts.create(details, CallToken::mint()).await;
			taken(answer.unwrap_err(), "email");
			let phone = || ContactUpdate {
				phone: FieldUpdate::Set("+61255509999".into()),
				..default()
			};
			let answer = contacts.update(customer(1), phone()).await;
			taken(answer.unwrap_err(), "phone");
			let nobody = ContactId::parse("1")?;
			let err = contacts.update(nobody, phone()).await.unwrap_err();
			err.downcast_ref::<ApiError>()
				.unwrap()
				.failure
				.kind
				.xpect_eq(ApiFailureKind::NotFound);
			OK
		})
		.await
		.unwrap();
}

/// How many of a thing there are at each place, and nothing said of one the
/// shop does not count.
#[beet::test]
async fn counts_its_stock() {
	let markup =
		format!("<Router>{}</Router>", scene(r#"verbs=["shopify/stock"]"#));
	transport(&MockShopify::default())
		.run(&markup, async move |scene| {
			let router = scene
				.world()
				.with_state::<Query<Entity, With<Router>>, _>(|routers| {
					routers.iter().next()
				})
				.await
				.unwrap();
			let stock = async |variant: &str| {
				scene
					.world()
					.entity(router)
					.exchange(Request::get(format!("shopify/stock/{variant}")))
					.await
					.into_result()
					.await?
					.text()
					.await
			};
			let level = |place: &str, available: &str| ShopifyStockLevel {
				place: place.into(),
				available: Decimal::parse(available).unwrap(),
			};
			serde_json::from_str::<Vec<ShopifyStockLevel>>(
				&stock("20001").await?,
			)?
			.xpect_eq(vec![
				level("Maple Street", "12"),
				level("Warehouse", "-2"),
			]);
			stock("1").await?.trim().xpect_eq("null");
			client(&scene)
				.await
				.stock(VariantId::parse("10020")?)
				.await
				.xpect_err();
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn takes_its_deliveries() {
	let mock = MockShopify::default();
	let books = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"watch=["orders", "contacts"]"#),
			async move |scene| {
				let hook = scene.hook().await?;
				let changed = json!({
					"id": 3_000,
					"updated_at": "2026-12-01T10:00:00Z",
				});
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockShopify::delivery(
							"orders/updated",
							HOST,
							changed.clone(),
						),
						old: None,
					})
					.await?;
				// one of something gone lands, but for another shop's
				let feed = scene.feed("contacts").await?;
				feed.pass().await?;
				for (host, landed) in
					[("other.myshopify.com", 0), (HOST, 1), (HOST, 1)]
				{
					let (parts, body) = MockShopify::delivery(
						"customers/delete",
						host,
						json!({ "id": 7_000 }),
					)
					.into_parts();
					let body = body.into_bytes().await?;
					hook.deliver(&parts, &body, Timestamp::now())
						.await?
						.xpect_some();
					feed.pass().await?.landed.xpect_eq(landed);
				}
				books.books().webhooks.len().xpect_eq(0);
				OK
			},
		)
		.await
		.unwrap();
}

/// What is watched is subscribed to once, and unregistering leaves another
/// machine's alone.
#[beet::test]
async fn registers_what_it_watches() {
	let mock = MockShopify::default();
	let books = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"watch=["contacts", "subscriptions"]"#),
			async move |scene| {
				let hook = scene.hook().await?;
				let other = "https://eu.example.com/hook";
				books.books().webhooks.push(json!({
					"id": gid("WebhookSubscription", 1),
					"topic": "ORDERS_CREATE",
					"uri": HOOK,
				}));
				for url in [other, HOOK, HOOK] {
					hook.hook
						.register(Url::parse(url)?, hook.minted.clone())
						.await?
						.xpect_none();
				}
				let topics = |url: &str| {
					books
						.books()
						.webhooks
						.iter()
						.filter(|webhook| webhook["uri"] == url)
						.map(|webhook| {
							webhook["topic"].as_str().unwrap().to_string()
						})
						.collect::<Vec<_>>()
				};
				topics(HOOK).xpect_eq(vec![
					"CUSTOMERS_CREATE".to_string(),
					"CUSTOMERS_UPDATE".into(),
					"CUSTOMERS_DELETE".into(),
					"CUSTOMERS_EMAIL_MARKETING_CONSENT_UPDATE".into(),
				]);
				// nothing a person said of themself is sent
				books
					.books()
					.webhooks
					.iter()
					.all(|webhook| {
						webhook["includeFields"].as_array().is_some_and(
							|fields| {
								!fields.is_empty()
									&& !fields.contains(&json!("email"))
							},
						)
					})
					.xpect_true();
				hook.hook.unregister(Url::parse(HOOK)?).await?;
				topics(HOOK).len().xpect_eq(0);
				topics(other).len().xpect_eq(4);
				OK
			},
		)
		.await
		.unwrap();
}

/// The shop says who it is, whatever its app may read.
#[beet::test]
async fn names_its_shop() {
	transport(&MockShopify::default())
		.run(&scene(""), async move |scene| {
			let account = scene
				.world()
				.with_state::<Query<&VendorAccount>, _>(|query| {
					query.iter().next().cloned()
				})
				.await
				.unwrap();
			let shop = account.check().await?;
			(shop.id, shop.name).xpect_eq((
				Some("548380009".into()),
				Some("Wren Hill Paper".into()),
			));
			OK
		})
		.await
		.unwrap();
}
