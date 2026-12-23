//! The suites of every contract of [`Wix`], and what is its own.
use super::shop::*;
use super::site::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The site of the mock, and what `product` says of it.
fn scene(product: &str) -> String {
	format!(
		r#"<WixAccount bx:ref="site" name="site" secret="wix" site="{SITE}"/>
		<Wix account=$entity:site {product}/>"#
	)
}

fn transport(mock: &MockWix) -> MockTransport {
	MockTransport::new(mock.clone())
}

fn post(index: usize) -> ArticleId {
	ArticleId::parse(&id(POST, index)).unwrap()
}

fn form(index: usize) -> FormId { FormId::parse(&id(FORM, index)).unwrap() }

fn response(index: usize) -> FormResponseId {
	FormResponseId::parse(&id(SUBMISSION, index)).unwrap()
}

fn product(index: usize) -> CatalogProductId {
	CatalogProductId::parse(&id(PRODUCT, index)).unwrap()
}

fn order(index: usize) -> OrderId { OrderId::parse(&id(ORDER, index)).unwrap() }

fn payment(index: usize, count: usize) -> PaymentId {
	let payment = id(PAYMENT, index * 10 + count);
	PaymentId::parse(&format!("{}:{payment}", id(ORDER, index))).unwrap()
}

fn contact(index: usize) -> ContactId {
	ContactId::parse(&id(CONTACT, index)).unwrap()
}

fn usd_money(minor_units: i64) -> Money {
	Money::from_minor_units(minor_units, Currency::parse("USD").unwrap())
}

fn kind(err: BevyError) -> ApiFailureKind {
	err.downcast_ref::<ApiError>().unwrap().failure.kind
}

fn png() -> MediaBytes {
	MediaBytes::new(MediaType::Png, vec![0x89, b'P', b'N', b'G'])
}

/// An article of every field, at `slug`.
fn article(slug: &str) -> Article {
	Article {
		slug: slug.into(),
		meta: DocMeta {
			title: Some("Open day".into()),
			description: Some("Every bed, in flower".into()),
			..default()
		},
		body_html: "<p>The garden is open</p>".into(),
		cover: None,
	}
}

/// Every article of the mock as it should read.
fn articles(mock: &MockWix) -> Vec<ArticleEntry> {
	let site = mock.site();
	site.drafts
		.iter()
		.enumerate()
		.map(|(index, draft)| {
			let state = match draft["status"].as_str().unwrap() {
				"PUBLISHED" => ArticleState::Published,
				"SCHEDULED" => ArticleState::Scheduled(Timestamp::from_millis(
					millis(&draft["scheduledPublishDate"]),
				)),
				_ => ArticleState::Unpublished,
			};
			let slug = format!("open-day-{index}");
			ArticleEntry {
				id: post(index),
				title: format!("Open day {index}").into(),
				url: (state == ArticleState::Published).then(|| {
					Url::parse(&format!("https://shop.example.com/post/{slug}"))
						.unwrap()
				}),
				slug: slug.into(),
				state,
				updated: Timestamp::from_millis(millis(&draft["editedDate"])),
			}
		})
		.collect()
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_articles() {
	let mock = MockWix::default();
	let ids = ArticleMockIds {
		articles: articles(&mock),
		missing: post(99_999),
		image: png(),
		is_keyed: false,
	};
	transport(&mock)
		.run(&scene(r#"verbs=["articles"]"#), async move |scene| {
			let site = scene.handle::<ArticleSite>().await?;
			ArticleSite::run(site, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

/// Each field is kept as the blog holds it, and one left out is cleared.
#[beet::test]
async fn writes_every_field() {
	let mock = MockWix::default();
	let site = mock.clone();
	transport(&mock)
		.run(&scene(r#"author="mock-member""#), async move |scene| {
			let blog = scene.handle::<ArticleSite>().await?;
			let last = || site.site().drafts.last().unwrap().clone();
			// 1. all of them, by the author the tag says
			let mut whole = article("spring");
			let alt_text = "Tulips".to_string();
			whole.cover = Some(blog.upload_image(png(), alt_text).await?);
			let made = blog.create(whole, CallToken::mint()).await?;
			let held = last();
			held["memberId"].xpect_eq(json!("mock-member"));
			held["excerpt"].xpect_eq(json!("Every bed, in flower"));
			held["media"]["altText"].xpect_eq(json!("Tulips"));
			held["media"]["displayed"].xpect_eq(json!(true));
			held["richContent"]["nodes"][0]["nodes"][0]["textData"]["text"]
				.xpect_eq(json!("The garden is open"));
			// 2. one out is changed where its readers see it
			blog.publish(made.id.clone(), PublishTime::Now).await?;
			let mut bare = article("spring");
			bare.meta.title = Some("Spring".into());
			bare.meta.description = None;
			bare.body_html = default();
			let updated = blog.save(bare, true).await?;
			updated.title.xpect_eq("Spring");
			updated.state.xpect_eq(ArticleState::Published);
			site.site().posts.last().unwrap()["title"]
				.xpect_eq(json!("Spring"));
			last()["excerpt"].xpect_eq(json!(""));
			last()["media"]["displayed"].xpect_eq(json!(false));
			// 3. removed, it is in the trash
			blog.remove(made.id).await?;
			last()["status"].xpect_eq(json!("DELETED"));
			// 4. a slug readers know, and what is too long
			for wrong in [
				article("open-day-0"),
				Article {
					body_html: "a".repeat(30_001),
					..article("summer")
				},
				Article {
					meta: DocMeta {
						title: Some("a".repeat(201)),
						..default()
					},
					..article("summer")
				},
			] {
				let count = site.site().drafts.len();
				blog.create(wrong, CallToken::mint()).await.xpect_err();
				site.site().drafts.len().xpect_eq(count);
			}
			OK
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_forms() {
	let mock = MockWix::default();
	let submitted = millis(&mock.site().submissions[0]["createdDate"]);
	let file = FormFile {
		source: FormFileSource::Url(
			Url::parse("https://files.example.com/plan.pdf").unwrap(),
		),
		name: Some("plan.pdf".into()),
		media_type: None,
	};
	let mut answers = Map::default();
	for (question, answer) in [
		("first_name_1a2b", json!("Wren 0")),
		("email", json!("wren@example.com")),
		("guests", json!(2)),
		("rating", json!(5)),
		("agree", json!(true)),
		("day", json!("2027-03-01")),
		("hour", json!("14:30:00")),
		// by its label, and one typed
		("size", json!("Large")),
		("color", json!("Teal")),
		("extras", json!(["Wrapping", "Card"])),
		("address", json!({ "city": "Wollongong", "country": "AU" })),
		// the form asks this no more
		("nickname", json!("Wrenny")),
	] {
		answers.insert(question, Value::from_serde(&answer).unwrap());
	}
	answers.insert("plan", FormFile::answer(&[file]).unwrap());
	let question = |id: &str| QuestionId::parse(id).unwrap();
	let ids = FormMockIds {
		form: form(0),
		title: "Order a print".into(),
		questions: [
			("first_name_1a2b", FormMockKind::Text),
			("story", FormMockKind::Text),
			("email", FormMockKind::Email),
			("phone", FormMockKind::Text),
			("guests", FormMockKind::Number),
			("rating", FormMockKind::Number),
			("agree", FormMockKind::Bool),
			("day", FormMockKind::Time),
			("hour", FormMockKind::Time),
			("size", FormMockKind::Choice),
			("color", FormMockKind::OpenChoice),
			("extras", FormMockKind::Choices),
			("plan", FormMockKind::Files),
			("address", FormMockKind::Other),
		]
		.into_iter()
		.map(|(id, kind)| (question(id), kind))
		.collect(),
		// two of them wait, one for a person and one for a payment
		responses: (0..MANY)
			.filter(|index| ![1, 2].contains(index))
			.map(response)
			.collect(),
		whole: FormResponse {
			id: response(0),
			form: form(0),
			submitted: Timestamp::from_millis(submitted),
			answers,
		},
		files: Some(question("plan")),
		other: form(1),
		missing: form(9),
		missing_response: response(99_999),
	};
	transport(&mock)
		.run(&scene(r#"verbs=["forms"]"#), async move |scene| {
			let forms = scene.handle::<Forms>().await?;
			// 1. a label of rich text, and only what is always asked needed
			let asked = forms.form(form(0)).await?.unwrap().schema.fields;
			asked[0].required.xpect_true();
			asked[0]
				.description
				.clone()
				.unwrap()
				.xpect_eq("As on your card.");
			asked[1].required.xpect_false();
			asked[6]
				.label
				.clone()
				.unwrap()
				.xpect_eq("I agree to the terms");
			// 2. one still waiting, and one of another form
			forms.response(form(0), response(1)).await?.xpect_none();
			forms.response(form(1), response(0)).await?.xpect_none();
			// 3. another app's forms are not among them
			forms.forms(None).await?.items.len().xpect_eq(2);
			Forms::run(forms, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

/// Both catalogs, a site having one of them.
#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_catalog() {
	let run = async |version, count: usize, only: String, blue: String| {
		let ids = CatalogMockIds {
			products: (0..count).map(product).collect(),
			product: product(0),
			price: usd_money(1_250),
			varied: (product(1), 2),
			withdrawn: Some(product(2)),
		};
		let mock = MockWix::default();
		mock.site().version = version;
		transport(&mock)
			.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
				let catalog = scene.handle::<Catalog>().await?;
				// 1. one of no options has one variant, named as its line is
				let one = catalog.get(product(0)).await?.unwrap();
				one.variants[0].name.clone().xpect_eq("Paper 0");
				one.variants[0].id.as_str().xpect_eq(only);
				// 2. named in the order it is shown, at what is paid now
				let varied = catalog.get(product(1)).await?.unwrap();
				varied.variants[1].name.clone().xpect_eq("S, Blue");
				varied.variants[1]
					.price
					.clone()
					.xpect_eq(Price::Fixed(usd_money(1_500)));
				varied.variants[1].id.as_str().xpect_eq(blue);
				Catalog::run(catalog, scene.mock.clone(), ids).await
			})
			.await
	};
	let under = |variant: &str| format!("{}:{variant}", id(PRODUCT, 1));
	let (one, three) = beet::exports::futures_lite::future::zip(
		run("V1_CATALOG", MANY, id(PRODUCT, 0), under(SMALL_BLUE)),
		run(
			"V3_CATALOG",
			60,
			format!("{}:{}", id(PRODUCT, 0), id(VARIANT, 0)),
			under(&id(VARIANT, 11)),
		),
	)
	.await;
	one.unwrap();
	three.unwrap();
}

#[beet::test]
async fn names_a_variant_alike() {
	transport(&MockWix::default())
		.run(&scene(""), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let orders = scene.handle::<Orders>().await?;
			let sold = catalog.get(product(0)).await?.unwrap();
			let bought = orders.get(order(0)).await?.unwrap();
			bought.lines[1]
				.variant
				.clone()
				.xpect_eq(Some(sold.variants[0].id.clone()));
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn says_there_is_no_store() {
	let mock = MockWix::default();
	mock.site().version = "STORES_NOT_INSTALLED";
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let answer = catalog.list(None, None).await.unwrap_err();
			answer.to_string().xpect_contains("no store");
			OK
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_orders() {
	let mock = MockWix::default();
	let first = mock.site().orders[0].clone();
	let variant = |text: &str| Some(VariantId::parse(text).unwrap());
	let quantity = |text: &str| Decimal::parse(text).unwrap();
	let whole = Order {
		id: order(0),
		number: "10001".into(),
		created: Timestamp::from_millis(millis(&first["createdDate"])),
		changed: Timestamp::from_millis(millis(&first["updatedDate"])),
		status: OrderStatus::Completed,
		payment: OrderPayment::Paid,
		total: usd_money(5_000),
		buyer: Buyer {
			contact: Some(contact(1)),
			name: Some("Wren Hill".into()),
			email: Some("person1@example.com".into()),
		},
		is_test: false,
		lines: vec![
			OrderLine {
				name: "Paper 1 - S, Blue".into(),
				variant: variant(&format!("{}:{SMALL_BLUE}", id(PRODUCT, 1))),
				quantity: quantity("2"),
			},
			OrderLine {
				name: "Paper 0".into(),
				variant: variant(&format!(
					"{}:{}",
					id(PRODUCT, 0),
					id(VARIANT, 0)
				)),
				quantity: quantity("1"),
			},
		],
	};
	let state = |index, status, payment| (order(index), status, payment);
	let ids = OrderMockIds {
		orders: (0..MANY).map(order).collect(),
		order: whole,
		states: vec![
			state(1, OrderStatus::Unplaced, OrderPayment::Pending),
			state(2, OrderStatus::Canceled, OrderPayment::Refunded),
			state(3, OrderStatus::Open, OrderPayment::Pending),
			state(4, OrderStatus::Open, OrderPayment::PartlyPaid),
			state(6, OrderStatus::Canceled, OrderPayment::Failed),
			state(7, OrderStatus::Open, OrderPayment::Unpaid),
			// put away, and of nothing to pay
			state(8, OrderStatus::Completed, OrderPayment::Paid),
			state(9, OrderStatus::Completed, OrderPayment::PartlyRefunded),
			state(
				10,
				OrderStatus::Unknown("HELD".into()),
				OrderPayment::Unknown("UNSPECIFIED".into()),
			),
		],
		long: None,
		old: Some(order(MANY)),
	};
	transport(&mock)
		.run(&scene(r#"verbs=["orders"]"#), async move |scene| {
			let orders = scene.handle::<Orders>().await?;
			let read = async |index| {
				orders.get(order(index)).await?.unwrap().xok::<BevyError>()
			};
			read(5).await?.is_test.xpect_true();
			// a line whose variant is not said, one of no product, and cloth
			let lines = read(11).await?.lines;
			lines.iter().all(|line| line.variant.is_none()).xpect_true();
			lines[2].quantity.clone().xpect_eq(quantity("2.75"));
			Orders::run(orders, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_payments() {
	let mock = MockWix::default();
	let site = mock.clone();
	let two = vec![payment(4, 0), payment(4, 1)];
	let ids = PaymentMockIds {
		// two had nothing paid, and one was paid by a plan
		payments: (0..MANY)
			.filter(|index| ![4, 7, 8, 14].contains(index))
			.map(|index| payment(index, 0))
			.chain(two.clone())
			.collect(),
		paid: payment(0, 0),
		held: Some(payment(3, 0)),
		order: Some((order(4), two)),
		fail_refund: Some(FailMockRefund::new(move |refund_id| {
			for held in &mut site.site().transactions {
				for refund in held["refunds"].as_array_mut().unwrap() {
					if refund["id"] == *refund_id {
						refund["transactions"][0]["refundStatus"] =
							"FAILED".into();
					}
				}
			}
		})),
		links: None,
	};
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			let refund = async |index: usize, amount: i64| {
				payments
					.refund(RefundRequest {
						payment: payment(index, 0),
						amount: usd_money(amount),
						refunded_before: usd_money(0),
					})
					.await
			};
			// 1. one still on its way counts, and one that failed does not
			let part = payments.get(payment(9, 0)).await?.unwrap();
			part.refunded.xpect_eq(usd_money(500));
			let whole = payments.get(payment(2, 0)).await?.unwrap();
			whole.refunded.xpect_eq(usd_money(5_000));
			let test = payments.get(payment(5, 0)).await?.unwrap();
			test.is_test.xpect_true();
			// 2. cash is given back by hand, and a gift card whole
			let by_hand = refund(12, 500).await.unwrap_err();
			by_hand.to_string().xpect_contains("by hand");
			let card = refund(13, 500).await.unwrap_err();
			card.to_string().xpect_contains("gift card");
			refund(13, 5_000).await?.amount.xpect_eq(usd_money(5_000));
			// 3. which Wix calls voided, having been paid and given back
			let card = payments.get(payment(13, 0)).await?.unwrap();
			card.status.xpect_eq(PaymentStatus::Paid);
			card.refunded.xpect_eq(usd_money(5_000));
			Payments::run(payments, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_contacts() {
	let ids = ContactMockIds {
		contacts: (0..MANY).map(contact).collect(),
		archived: None,
		contact: contact(1),
		email: "Person1@Example.com".into(),
		details: ContactDetails {
			given_name: Some("Wren".into()),
			family_name: Some("Hill".into()),
			email: Some("wren@example.com".into()),
			phone: Some("0255691234".into()),
			company_name: Some("Hill & Co".into()),
			..default()
		},
	};
	transport(&MockWix::default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

/// Which of the two is another's, and what else a part holds is kept.
#[beet::test]
async fn changes_contacts_with_care() {
	let mock = MockWix::default();
	let site = mock.clone();
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			// 1. an address, a number, and whichever of both
			for (email, phone, field) in [
				(Some("person2@example.com"), None, "email"),
				(None, Some("0255500002"), "phone"),
				(Some("new@example.com"), Some("0255500002"), "phone"),
				(Some("Person2@example.com"), Some("0255599999"), "email"),
			] {
				let details = ContactDetails {
					email: email.map(SmolStr::from),
					phone: phone.map(SmolStr::from),
					..default()
				};
				contacts
					.create(details, CallToken::mint())
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.xpect_eq(Some(&ContactError::Taken {
						field: field.into(),
					}));
			}
			// 2. another's change just before is read again, once
			let rename = || ContactUpdate {
				given_name: FieldUpdate::Set("Ash".into()),
				company_name: FieldUpdate::Clear,
				..default()
			};
			site.site().races = 1;
			let renamed = contacts.update(contact(3), rename()).await?;
			renamed.details.given_name.xpect_eq(Some("Ash".into()));
			renamed.details.company_name.xpect_none();
			let held = site.site().contacts[3].clone();
			held["name"]["last"].xpect_eq(json!("Family 3"));
			held["company"]["jobTitle"].xpect_eq(json!("Printer"));
			site.site().races = 2;
			contacts
				.update(contact(4), rename())
				.await
				.unwrap_err()
				.downcast_ref::<ContactError>()
				.xpect_eq(Some(&ContactError::Conflict { id: contact(4) }));
			OK
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	let feeds = [
		("articles", "V3_CATALOG"),
		("form-responses", "V3_CATALOG"),
		("catalog", "V1_CATALOG"),
		("catalog", "V3_CATALOG"),
		("orders", "V3_CATALOG"),
		("payments", "V3_CATALOG"),
		("contacts", "V3_CATALOG"),
	]
	.map(async |(resource, version)| {
		// a site each, an order being a change of its payments too
		let mock = MockWix::default();
		mock.site().version = version;
		transport(&mock)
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

/// A cursor that leads back to its own page ends the walk by an error.
#[beet::test]
async fn never_walks_in_a_circle() {
	let mock = MockWix::default();
	mock.site().is_circling = true;
	transport(&mock)
		.run(&scene(""), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			let next = contacts.list(None).await?.next;
			let answer = contacts.list(next).await;
			kind(answer.unwrap_err()).xpect_eq(ApiFailureKind::Invalid);
			OK
		})
		.await
		.unwrap();
}
