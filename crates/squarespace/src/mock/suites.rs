//! The suites of every contract of [`Squarespace`], and what is its own.
use super::site::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The site of the mock, and what `product` says of it.
fn scene(product: &str) -> String {
	format!(
		r#"<SquarespaceAccount bx:ref="site" name="site"
			secret="squarespace"/>
		<Squarespace account=$entity:site {product}/>"#
	)
}

fn transport(mock: &MockSquarespace) -> MockTransport {
	MockTransport::new(mock.clone())
}

fn product(index: usize) -> CatalogProductId {
	CatalogProductId::parse(&id(PRODUCT, index)).unwrap()
}

fn variant(index: usize) -> VariantId {
	VariantId::parse(&id(VARIANT, index)).unwrap()
}

fn order(index: usize) -> OrderId { OrderId::parse(&id(ORDER, index)).unwrap() }

fn payment(index: usize, count: usize) -> PaymentId {
	let payment = id(PAYMENT, index * 10 + count);
	PaymentId::parse(&format!("{}:{payment}", id(DOCUMENT, index))).unwrap()
}

fn contact(index: usize) -> ContactId {
	ContactId::parse(&id(CONTACT, index)).unwrap()
}

fn usd(minor_units: i64) -> Money {
	Money::from_minor_units(minor_units, Currency::parse("USD").unwrap())
}

fn kind(err: BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_catalog() {
	let ids = CatalogMockIds {
		products: (0..MANY).map(product).collect(),
		product: product(0),
		price: usd(1_250),
		varied: (product(1), 4),
		withdrawn: Some(product(2)),
	};
	transport(&MockSquarespace::default())
		.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let read = async |index| {
				catalog
					.get(product(index))
					.await?
					.unwrap()
					.xok::<BevyError>()
			};
			// 1. named by what it differs in, in the order it is shown
			read(0).await?.variants[0].name.clone().xpect_eq("Paper 0");
			let varied = read(1).await?;
			varied.variants[1].name.clone().xpect_eq("S, Blue");
			varied.variants[1].id.clone().xpect_eq(variant(11));
			// 2. a page turned off hides what is on it
			read(3).await?.is_offered.xpect_false();
			// 3. a download is its own variant, on sale here
			let download = read(4).await?;
			download.variants.len().xpect_eq(1);
			download.variants[0]
				.id
				.as_str()
				.xpect_eq(download.id.as_str());
			download.variants[0]
				.price
				.clone()
				.xpect_eq(Price::Fixed(usd(1_500)));
			// 4. a gift card has a variant for each amount
			read(5).await?.variants[1]
				.price
				.clone()
				.xpect_eq(Price::Fixed(usd(5_000)));
			// 5. a comma would ask for two
			let two = format!("{},{}", product(0), product(1));
			let two = CatalogProductId::parse(&two)?;
			catalog.get(two).await?.xpect_none();
			Catalog::run(catalog, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_orders() {
	let mock = MockSquarespace::default();
	let first = mock.site().orders[0].clone();
	let line = |name: &str, held, quantity| OrderLine {
		name: name.into(),
		variant: Some(variant(held)),
		quantity: Decimal::parse(quantity).unwrap(),
	};
	let whole = Order {
		id: order(0),
		number: "1".into(),
		created: Timestamp::from_millis(millis(&first["createdOn"])),
		changed: Timestamp::from_millis(millis(&first["modifiedOn"])),
		status: OrderStatus::Completed,
		payment: OrderPayment::Paid,
		total: usd(5_000),
		buyer: Buyer {
			contact: Some(contact(1)),
			name: Some("Wren Hill".into()),
			email: Some("wren@example.com".into()),
		},
		is_test: false,
		lines: vec![
			line("Paper 1 - S, Blue", 11, "2"),
			line("Paper 0", 0, "1"),
		],
	};
	let state = |index, status, payment| (order(index), status, payment);
	let ids = OrderMockIds {
		orders: (0..MANY).map(order).collect(),
		order: whole,
		states: vec![
			state(2, OrderStatus::Canceled, OrderPayment::Refunded),
			state(3, OrderStatus::Open, OrderPayment::Pending),
			state(4, OrderStatus::Open, OrderPayment::PartlyPaid),
			state(6, OrderStatus::Open, OrderPayment::Failed),
			state(7, OrderStatus::Open, OrderPayment::Unpaid),
			state(8, OrderStatus::Completed, OrderPayment::Paid),
			state(9, OrderStatus::Completed, OrderPayment::PartlyRefunded),
			state(10, OrderStatus::Completed, OrderPayment::Pending),
			state(
				11,
				OrderStatus::Unknown("ON_HOLD".into()),
				OrderPayment::Unknown("DISPUTED".into()),
			),
		],
		long: Some((order(1), 45)),
		old: Some(order(MANY)),
	};
	transport(&mock)
		.run(&scene(r#"verbs=["orders"]"#), async move |scene| {
			let orders = scene.handle::<Orders>().await?;
			let test = orders.get(order(5)).await?.unwrap();
			test.is_test.xpect_true();
			// a download, by the id the catalog has for it
			let download = orders.get(order(12)).await?.unwrap();
			download.lines[0]
				.variant
				.clone()
				.unwrap()
				.as_str()
				.xpect_eq(product(4).as_str());
			Orders::run(orders, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_payments() {
	let plan = vec![payment(4, 0), payment(4, 1)];
	let ids = PaymentMockIds {
		// nothing was taken of five of them
		payments: (0..MANY)
			.filter(|index| ![3, 4, 6, 7, 8, 10].contains(index))
			.map(|index| payment(index, 0))
			.chain(plan.clone())
			.collect(),
		paid: payment(0, 0),
		held: None,
		order: Some((order(4), plan)),
		fail_refund: None,
		links: None,
	};
	transport(&MockSquarespace::default())
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			let read = async |index| {
				payments
					.get(payment(index, 0))
					.await?
					.unwrap()
					.xok::<BevyError>()
			};
			// 1. what was given back in the site itself
			read(9).await?.refunded.xpect_eq(usd(500));
			// 2. a test is told by its order, and a donation has none
			read(5).await?.is_test.xpect_true();
			read(0).await?.is_test.xpect_false();
			read(13).await?.order.xpect_none();
			// 3. each of a document's own alone
			let other = format!("{}:{}", id(DOCUMENT, 0), id(PAYMENT, 10));
			payments.get(PaymentId::parse(&other)?).await?.xpect_none();
			payments
				.get(PaymentId::parse(&id(DOCUMENT, 0))?)
				.await?
				.xpect_none();
			Payments::run(payments, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_contacts() {
	let ids = ContactMockIds {
		contacts: (0..PEOPLE).map(contact).collect(),
		archived: None,
		contact: contact(1),
		email: "Person1@Example.com".into(),
		details: ContactDetails {
			given_name: Some("Wren".into()),
			family_name: Some("Hill".into()),
			email: Some("wren@example.com".into()),
			..default()
		},
	};
	let mock = MockSquarespace::default();
	let site = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			// 1. a number is read, of the address they have things sent to
			let known = contacts.get(contact(1)).await?.unwrap();
			known.details.phone.xpect_eq(Some("0255501234".into()));
			// 2. one made here is on no list, and may have no name
			let made = contacts
				.create(
					ContactDetails {
						email: Some("ash@example.com".into()),
						..default()
					},
					CallToken::mint(),
				)
				.await?;
			made.details.given_name.clone().xpect_none();
			let held = site.site().contacts.last().unwrap().clone();
			held["primaryEmail"]["acceptsMarketing"]["acceptsMarketing"]
				.xpect_eq(json!(false));
			// 3. an address is one contact's alone
			let taken = ContactUpdate {
				email: FieldUpdate::Set("Person2@Example.com".into()),
				..default()
			};
			contacts
				.update(made.id.clone(), taken)
				.await
				.unwrap_err()
				.downcast_ref::<ContactError>()
				.xpect_eq(Some(&ContactError::Taken {
					field: "email".into(),
				}));
			site.site().contacts.pop();
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_newsletter() {
	let site = AudienceId::parse(SITE).unwrap();
	let ids = NewsletterMockIds {
		audiences: vec![site.clone()],
		audience: site,
		confirmed: None,
		missing: AudienceId::parse("5f8d0d55b54764421b7156ff").unwrap(),
		subscriptions: (0..PEOPLE)
			.map(|index| {
				let state = match index % 3 {
					0 => SubscriptionState::NotSubscribed,
					1 => SubscriptionState::Subscribed,
					_ => SubscriptionState::Unsubscribed,
				};
				(format!("Person{index}@Example.com").into(), state)
			})
			.collect(),
		campaigns: Vec::new(),
		report: None,
	};
	transport(&MockSquarespace::default())
		.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
			let newsletter = scene.handle::<NewsletterClient>().await?;
			NewsletterClient::run(newsletter, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	let feeds = ["catalog", "orders", "payments", "subscriptions"].map(
		async |resource| {
			// a site each, an order being a change of its payments too
			transport(&MockSquarespace::default())
				.run(
					&scene(&format!(r#"watch=["{resource}"]"#)),
					async move |scene| {
						let feed = scene.feed(resource).await?;
						ChangeChecks::new(&scene.mock).feed(&feed).await
					},
				)
				.await
		},
	);
	for answer in async_ext::join_all(feeds).await {
		answer.unwrap();
	}
}

/// A cursor that leads back to its own page ends the walk by an error.
#[beet::test]
async fn never_walks_in_a_circle() {
	let mock = MockSquarespace::default();
	mock.site().is_circling = true;
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let next = catalog.list(None, None).await?.next;
			let answer = catalog.list(None, next).await;
			kind(answer.unwrap_err()).xpect_eq(ApiFailureKind::Invalid);
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn says_how_many_there_are() {
	let mock = MockSquarespace::default();
	mock.site().products[1]["variants"][0]["stock"] =
		json!({ "quantity": 7, "unlimited": true });
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let client = scene
				.world()
				.with_state::<Query<&SquarespaceClient>, _>(|query| {
					query.iter().next().cloned()
				})
				.await
				.unwrap();
			for (held, expected) in [
				(variant(0), Some(Some(Decimal::parse("5").unwrap()))),
				// one that never runs out keeps a count from before
				(variant(10), Some(None)),
				// a gift card, and no variant at all
				(variant(50), None),
				(variant(9_999), None),
			] {
				client
					.stock(held)
					.await?
					.map(|stock| stock.available)
					.xpect_eq(expected);
			}
			OK
		})
		.await
		.unwrap();
}
