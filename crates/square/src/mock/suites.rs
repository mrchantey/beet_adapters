//! Every suite, and what is Square's own.
use super::people::*;
use super::shop::*;
use super::*;

/// The seller's account, and what `product` says of its location.
fn scene(product: &str) -> String {
	format!(
		r#"<SquareAccount bx:ref="shop" name="shop" secret="square"
			is_sandbox=true hook_secret="square_hook"/>
		<Square account=$entity:shop location="{HERE}" {product}/>"#
	)
}

fn transport(mock: &MockSquare) -> MockTransport {
	MockTransport::new(mock.clone()).with_secret("square_hook", HOOK_KEY)
}

/// The one location of `scene`.
async fn square(scene: &MockScene) -> SquareClient {
	scene
		.world()
		.with_state::<Query<&SquareClient>, _>(|query| {
			query.iter().next().cloned()
		})
		.await
		.unwrap()
}

fn order(index: usize) -> OrderId {
	OrderId::parse(&MockSeller::order_id(index)).unwrap()
}

fn payment(index: usize, tender: usize) -> PaymentId {
	PaymentId::parse(&MockSeller::payment_id(index, tender)).unwrap()
}

fn item(index: usize) -> CatalogProductId {
	CatalogProductId::parse(&MockSeller::item_id(index)).unwrap()
}

fn variant(item: usize, variation: usize) -> VariantId {
	VariantId::parse(&MockSeller::variation_id(item, variation)).unwrap()
}

fn contact(index: usize) -> ContactId {
	ContactId::parse(&MockSeller::customer_id(index)).unwrap()
}

fn booking(index: usize) -> BookingId {
	BookingId::parse(&MockSeller::booking_id(index)).unwrap()
}

fn person(index: usize) -> StaffId {
	StaffId::parse(&MockSeller::member_id(index)).unwrap()
}

/// So many minutes from `start`, by the clock there.
fn span(start: Timestamp, minutes: i64) -> TimeSpan {
	let end = Timestamp::from_secs(start.secs() + minutes * 60);
	TimeSpan::new(ZonedTime::new(start, zone()), ZonedTime::new(end, zone()))
		.unwrap()
}

/// The days bookings are listed over.
fn days() -> DateRange {
	let first = MockSeller::first_day();
	DateRange::days(first, first.add_days(DAYS - 1)).unwrap()
}

// ---- the shop ----

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_catalog() {
	let ids = CatalogMockIds {
		products: (0..ITEMS).map(item).collect(),
		product: item(TEA),
		price: usd(1_500),
		varied: (item(SHIRT), 2),
		withdrawn: Some(item(ARCHIVED)),
	};
	transport(&default())
		.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			Catalog::run(catalog, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_orders() {
	let mock = MockSquare::default();
	let big = mock.seller().orders[BIG].clone();
	let line = |name: &str, variant, quantity: &str| OrderLine {
		name: name.into(),
		variant,
		quantity: Decimal::parse(quantity).unwrap(),
	};
	let ids = OrderMockIds {
		// the refunds' own orders among them
		orders: (BIG..=RETURN + 1).map(order).collect(),
		order: Order {
			id: order(BIG),
			number: "A-1001".into(),
			created: Timestamp::from_millis(time(&big["created_at"])),
			changed: Timestamp::from_millis(time(&big["updated_at"])),
			status: OrderStatus::Completed,
			payment: OrderPayment::Paid,
			total: usd(6_000),
			buyer: Buyer {
				contact: Some(contact(0)),
				name: Some("Wren Hill".into()),
				email: Some("wren@example.com".into()),
			},
			is_test: true,
			lines: vec![
				line("Shirt - Small", Some(variant(SHIRT, 0)), "2"),
				line("Wool - Regular", None, "0.75"),
				line("Custom amount", None, "1"),
			],
		},
		states: [
			(UNPAID, OrderStatus::Open, OrderPayment::Unpaid),
			(HELD, OrderStatus::Open, OrderPayment::Pending),
			(PAID, OrderStatus::Completed, OrderPayment::Paid),
			(
				PART_REFUNDED,
				OrderStatus::Completed,
				OrderPayment::PartlyRefunded,
			),
			(REFUNDED, OrderStatus::Completed, OrderPayment::Refunded),
			(
				super::shop::CANCELED,
				OrderStatus::Canceled,
				OrderPayment::Unpaid,
			),
			(DRAFT, OrderStatus::Unplaced, OrderPayment::Unpaid),
			(PART_PAID, OrderStatus::Open, OrderPayment::PartlyPaid),
			(FREE, OrderStatus::Completed, OrderPayment::Paid),
			(FAILED, OrderStatus::Open, OrderPayment::Failed),
			(RETURN, OrderStatus::Completed, OrderPayment::Refunded),
		]
		.map(|(index, status, payment)| (order(index), status, payment))
		.to_vec(),
		long: None,
		old: Some(order(13)),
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
	let mock = MockSquare::default();
	let (links, bank) = (mock.clone(), mock.clone());
	let ids = PaymentMockIds {
		payments: vec![
			payment(BIG, 0),
			payment(BIG, 1),
			payment(HELD, 0),
			payment(PAID, 0),
			payment(PART_REFUNDED, 0),
			payment(REFUNDED, 0),
			payment(super::shop::CANCELED, 0),
			payment(PART_PAID, 0),
			payment(FAILED, 0),
		],
		paid: payment(PAID, 0),
		held: Some(payment(HELD, 0)),
		order: Some((order(BIG), vec![payment(BIG, 0), payment(BIG, 1)])),
		fail_refund: Some(FailMockRefund::new(move |id| {
			bank.seller().fail_refund(id)
		})),
		links: Some(PaymentMockLinks {
			made: Arc::new(move |asked| {
				let as_asked = json!({
					"location_id": HERE,
					"reference_id": asked.reference,
					"line_items": [{
						"name": asked.name,
						"quantity": "1",
						"base_price_money": money(asked.price.minor_units()),
					}],
				});
				let seller = links.seller();
				seller
					.links
					.iter()
					.filter(|link| **link == as_asked)
					.count()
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

/// What the location takes is all that is reached, and what was paid has the
/// tip that came with it.
#[beet::test]
async fn reads_a_payment_whole() {
	transport(&default())
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let payments = scene.handle::<Payments>().await?;
			for (index, status, amount, refunded) in [
				(PAID, PaymentStatus::Paid, 5_500, 0),
				(HELD, PaymentStatus::Authorized, 5_000, 0),
				// one refund has settled, and the other has not
				(REFUNDED, PaymentStatus::Paid, 5_000, 5_000),
				(PART_REFUNDED, PaymentStatus::Paid, 5_000, 1_000),
				(FAILED, PaymentStatus::Failed, 5_000, 0),
				(super::shop::CANCELED, PaymentStatus::Canceled, 5_000, 0),
			] {
				let read = payments.get(payment(index, 0)).await?.unwrap();
				(read.status, read.amount, read.refunded).xpect_eq((
					status,
					usd(amount),
					usd(refunded),
				));
				read.is_test.xpect_true();
				read.buyer.contact.xpect_eq(Some(contact(0)));
			}
			// the other location's
			payments.get(payment(14, 0)).await?.xpect_none();
			let orders = square(&scene).await;
			OrderProvider::get(&orders, order(14)).await?.xpect_none();
			OK
		})
		.await
		.unwrap();
}

/// A refund made elsewhere between the read and the act is found by the
/// refusal.
#[beet::test]
async fn says_what_another_refunded() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
			let square = square(&scene).await;
			let refunded = seller.seller().refund(&json!({
				"payment_id": payment(PAID, 0),
				"amount_money": money(5_000),
			}));
			refunded.is_ok().xpect_true();
			square
				.send_refund(
					RefundRequest {
						payment: payment(PAID, 0),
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

/// A variation priced again says so by itself, so its item is told.
#[beet::test]
async fn tells_a_new_price() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(
			&scene(r#"verbs=["catalog"] watch=["catalog"]"#),
			async move |scene| {
				let feed = scene.feed("catalog").await?;
				feed.pass().await?.landed.xpect_eq(0);
				let since = Timestamp::from_secs(Timestamp::now().secs() - 60);
				seller.seller().reprice(SHIRT, 1, 2_700);
				feed.pass().await?.landed.xpect_eq(1);
				let changed = scene
					.handle::<Catalog>()
					.await?
					.list(Some(since), None)
					.await?
					.items;
				changed.len().xpect_eq(1);
				changed[0].id.xpect_eq(item(SHIRT));
				changed[0].variants[1]
					.price
					.xpect_eq(Price::Fixed(usd(2_700)));
				OK
			},
		)
		.await
		.unwrap();
}

/// What is sold only at the other location is not offered at this, and an
/// amount named at the sale is none.
#[beet::test]
async fn offers_what_the_location_does() {
	transport(&default())
		.run(&scene(r#"verbs=["catalog"]"#), async move |scene| {
			let catalog = scene.handle::<Catalog>().await?;
			let read = async |index| {
				catalog.get(item(index)).await?.unwrap().xok::<BevyError>()
			};
			read(NOT_HERE).await?.is_offered.xpect_false();
			let repair = read(OPEN_PRICE).await?;
			repair.is_offered.xpect_true();
			repair.variants[0].price.xpect_eq(Price::EnteredAtSale);
			// a variation is of an item, and is not one
			let variation =
				CatalogProductId::parse(variant(SHIRT, 0).as_str())?;
			catalog.get(variation).await?.xpect_none();
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn reads_stock() {
	transport(&default())
		.run(&scene(r#"verbs=["square/stock"]"#), async move |scene| {
			let square = square(&scene).await;
			let level = |available: &str| {
				Some(SquareStockLevel {
					place: "Harbor Street".into(),
					available: Decimal::parse(available).unwrap(),
				})
			};
			square.stock(variant(SHIRT, 0)).await?.xpect_eq(level("7"));
			// counted, and never yet
			square.stock(variant(SHIRT, 1)).await?.xpect_eq(level("0"));
			square.stock(VariantId::parse("NONE")?).await?.xpect_none();
			square
				.stock(variant(HAIRCUT, 0))
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("does not count the stock");
			OK
		})
		.await
		.unwrap();
}

// ---- who comes ----

#[beet::test(timeout_ms = 60_000)]
async fn keeps_contacts() {
	let text = |text: &str| Some(SmolStr::new(text));
	let ids = ContactMockIds {
		contacts: (0..7).map(contact).collect(),
		archived: None,
		contact: contact(1),
		email: "bo@example.com".into(),
		details: ContactDetails {
			given_name: text("Tay"),
			family_name: text("Lowe"),
			display_name: None,
			email: text("tay@example.com"),
			phone: text("+1 555 010 0099"),
			company_name: text("Lowe & Daughters"),
			custom_fields: [
				("favorite-tea", value!("Oolong")),
				("is.regular", value!(true)),
			]
			.map(|(name, value)| (name.into(), value))
			.into_iter()
			.collect(),
		},
	};
	transport(&default())
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let contacts = scene.handle::<ContactBook>().await?;
			ContactBook::run(contacts, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

/// A field the seller has not got is refused before anybody is made.
#[beet::test]
async fn writes_no_unknown_field() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
			let details = ContactDetails {
				given_name: Some("Tay".into()),
				custom_fields: [("shoe".into(), value!("8"))]
					.into_iter()
					.collect(),
				..default()
			};
			ContactProvider::create(
				&square(&scene).await,
				details,
				CallToken::mint(),
			)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("no custom attribute `shoe`");
			seller.seller().customers.len().xpect_eq(7);
			OK
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_bookings() {
	let mock = MockSquare::default();
	let ids = BookingsMockIds {
		days: days(),
		bookings: (0..OUTSIDE).map(booking).collect(),
		outside: booking(OUTSIDE),
		canceled: Some(booking(super::people::CANCELED)),
		open: [0, 1, 2, 3, 7, 8].map(booking).to_vec(),
		guest: Guest {
			contact: Some(contact(0)),
			name: Some("Wren Hill".into()),
			email: Some("wren@example.com".into()),
			phone: Some("+1 555 010 0000".into()),
		},
		channel: None,
		requests: Vec::new(),
		free: EventSpan::Times(span(MockSeller::on(3, 16), 30)),
		missing: BookingId::parse("nosuchbooking").unwrap(),
		told: Arc::new(|_| 0),
	};
	transport(&mock)
		.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
			let bookings = scene.handle::<Bookings>().await?;
			Bookings::run(bookings, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn keeps_appointments() {
	let mock = MockSquare::default();
	let noted = mock.clone();
	let open = mock
		.seller()
		.openings(0, i64::MAX)
		.into_iter()
		.map(|start| span(start, 30))
		.collect();
	let services = [(0, "Haircut - Short", 30), (1, "Haircut - Long", 60)]
		.map(|(index, name, minutes)| Service {
			id: ServiceId::parse(variant(HAIRCUT, index).as_str()).unwrap(),
			name: name.into(),
			duration: Duration::from_secs(minutes * 60),
		})
		.to_vec();
	transport(&mock)
		.run(
			&scene(r#"verbs=["bookings", "appointments"]"#),
			async move |scene| {
				let ids = AppointmentsMockIds {
					bookings: scene.handle::<Bookings>().await?,
					service: services[0].id.clone(),
					services,
					days: days(),
					open,
					class: None,
					guest: BookFor::New {
						name: "Tay Lowe".into(),
						email: "tay@example.com".into(),
						phone: Some("+1 555 010 0099".into()),
					},
					known: Some(contact(1)),
					told: Arc::new(|_| 0),
					noted: Arc::new(move |id| {
						let seller = noted.seller();
						let held =
							MockSeller::found(&seller.bookings, id.as_str());
						text(held.ok().unwrap(), "customer_note").into()
					}),
				};
				let appointments = scene.handle::<Appointments>().await?;
				Appointments::run(appointments, scene.mock.clone(), ids).await
			},
		)
		.await
		.unwrap();
}

/// Somebody without a number is not booked, and nobody is made of them.
#[beet::test]
async fn books_nobody_without_a_phone() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["appointments"]"#), async move |scene| {
			let square = square(&scene).await;
			let service = ServiceId::parse(variant(HAIRCUT, 0).as_str())?;
			let slot = square
				.open_slots(service, days())
				.await?
				.into_iter()
				.next()
				.unwrap();
			square
				.book(
					NewAppointment {
						slot,
						guest: BookFor::New {
							name: "Tay Lowe".into(),
							email: "tay@example.com".into(),
							phone: None,
						},
						note: String::new(),
						notice: None,
					},
					CallToken::mint(),
				)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains("without a phone number");
			seller.seller().customers.len().xpect_eq(7);
			OK
		})
		.await
		.unwrap();
}

/// Why it was canceled is kept beside what was noted already, and one moved to
/// a longer time lasts it.
#[beet::test]
async fn keeps_why_a_booking_was_canceled() {
	let mock = MockSquare::default();
	mock.seller().bookings[0]["seller_note"] = json!("Prefers mornings");
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
			let square = square(&scene).await;
			let longer = span(MockSeller::on(3, 16), 45);
			let moved = square
				.reschedule(booking(0), EventSpan::Times(longer.clone()))
				.await?;
			let Reserved::Appointment { span, .. } = moved.reserved else {
				panic!("it is an appointment");
			};
			span.xpect_eq(longer);
			square
				.cancel(booking(0), Cancellation {
					reason: "Closed for the storm".into(),
					notice: None,
				})
				.await?;
			let held = seller.seller().bookings[0].clone();
			text(&held, "status").xpect_eq("CANCELLED_BY_SELLER");
			text(&held, "seller_note")
				.xpect_eq("Prefers mornings\nCanceling: Closed for the storm");
			OK
		})
		.await
		.unwrap();
}

// ---- who works ----

#[beet::test(timeout_ms = 60_000)]
async fn keeps_a_roster() {
	let mock = MockSquare::default();
	let told = mock.clone();
	let names = [
		"Robin Fox",
		"Sam Wells",
		"Alex Brook",
		"Jo Stone",
		"Lee Birch",
		"Max Heath",
		"Pat Ridge",
		"Dee Vale",
	];
	let shift = |id: &str| ShiftId::parse(id).unwrap();
	let sheet = |index: usize, person: StaffId, until, state| Timesheet {
		id: TimesheetId::parse(&MockSeller::timecard_id(index)).unwrap(),
		person,
		since: MockSeller::hours(index.min(SHIFTS - 1)).since,
		until,
		state,
	};
	let hours = |first: i64, last: i64| {
		TimeRange::new(MockSeller::rostered(first), MockSeller::rostered(last))
			.unwrap()
	};
	let ids = StaffMockIds {
		working: None,
		people: names
			.iter()
			.enumerate()
			.map(|(index, name)| StaffMember {
				id: person(index),
				name: SmolStr::new(name),
			})
			.collect(),
		areas: JOBS
			.map(|(id, title)| RosterArea {
				id: AreaId::parse(id).unwrap(),
				name: title.into(),
				workplace: "Harbor Street".into(),
			})
			.to_vec(),
		// an hour into the first, and to an hour before the end of the last
		rostered: hours(1, SHIFTS as i64 * 6 - 1),
		shifts: (0..SHIFTS)
			.map(|index| Shift {
				id: shift(&MockSeller::shift_id(index)),
				person: (index != OPEN_SHIFT).then(|| person(index % 5)),
				area: AreaId::parse(JOBS[index % 2].0).unwrap(),
				hours: MockSeller::hours(index),
				note: (index == 3).then(|| "Stocktake".into()),
				state: match index % 2 {
					0 => ShiftState::Draft,
					_ => ShiftState::Published,
				},
			})
			.collect(),
		missing: shift("NOSUCHSHIFT"),
		free: hours(-24 * 60, -24 * 30),
		told: Arc::new(move |id| {
			told.seller()
				.published
				.iter()
				.filter(|ids| ids.iter().any(|held| held == id.as_str()))
				.count()
		}),
		worked: hours(1, SHIFTS as i64 * 6 - 1),
		timesheets: (0..SHIFTS)
			.map(|index| {
				sheet(
					index,
					person(index % 5),
					Some(MockSeller::hours(index).until),
					TimesheetState::Finished,
				)
			})
			.chain([sheet(
				SHIFTS,
				person(AT_WORK),
				None,
				TimesheetState::Running,
			)])
			.collect(),
		finished: Vec::new(),
		processed: None,
		away: days(),
		absences: Vec::new(),
	};
	transport(&mock)
		.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
			let staff = scene.handle::<StaffClient>().await?;
			StaffClient::run(staff, scene.mock.clone(), ids).await
		})
		.await
		.unwrap();
}

/// Clocking somebody off keeps what they earn, which nothing here reads.
#[beet::test]
async fn clocks_off_with_their_wage_kept() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
			let square = square(&scene).await;
			square.clock_off(person(AT_WORK)).await?;
			let card = seller.seller().timecards[SHIFTS].clone();
			card["wage"]["hourly_rate"].xpect_eq(money(1_100));
			card["declared_cash_tip_money"].xpect_eq(money(500));
			text(&card, "status").xpect_eq("CLOSED");
			OK
		})
		.await
		.unwrap();
}

/// Removing a shift staff know of tells them once, and one only planned tells
/// nobody.
#[beet::test]
async fn takes_a_shift_off_the_roster() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"verbs=["staff"]"#), async move |scene| {
			let square = square(&scene).await;
			for (index, told) in [(0, 0), (1, 1)] {
				let id = ShiftId::parse(&MockSeller::shift_id(index))?;
				square.remove_shift(id.clone()).await?;
				square.shift(id).await?.xpect_none();
				seller.seller().published.len().xpect_eq(told);
			}
			OK
		})
		.await
		.unwrap();
}

// ---- what changes ----

#[beet::test(timeout_ms = 60_000)]
async fn feeds_its_changes() {
	for resource in crate::feed::SquareResource::ALL {
		let resource = resource.as_str();
		let watched = format!(r#"watch=["{resource}"]"#);
		transport(&default())
			.run(&scene(&watched), async move |scene| {
				let feed = scene.feed(resource).await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}
}

/// A feed left for days reads on over every page, and a refund is told as the
/// payment it is of.
#[beet::test]
async fn reads_every_page_of_events() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["payments"]"#), async move |scene| {
			let feed = scene.feed("payments").await?;
			feed.pass().await?.landed.xpect_eq(0);
			for _ in 0..20 {
				seller.seller().pay();
			}
			let _ = seller.seller().refund(&json!({
				"payment_id": payment(PAID, 0),
				"amount_money": money(100),
			}));
			// the other location's, and another seller's
			let mut seller = seller.seller();
			for (field, value) in
				[("location_id", ELSEWHERE), ("merchant_id", "ANOTHER")]
			{
				let mut event = seller.pay();
				seller.events.pop();
				event[field] = json!(value);
				seller.events.push(event);
			}
			drop(seller);
			feed.pass().await?.landed.xpect_eq(21);
			OK
		})
		.await
		.unwrap();
}

#[beet::test]
async fn takes_its_deliveries() {
	let mock = MockSquare::default();
	let event = mock.seller().pay();
	let mut elsewhere = event.clone();
	elsewhere["location_id"] = json!(ELSEWHERE);
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["payments"]"#), async move |scene| {
			let hook = scene.hook().await?;
			let feed = scene.feed("payments").await?;
			hook.register(Url::parse("https://example.com")?).await?;
			let key = {
				let seller = seller.seller();
				let made = seller.subscriptions.last().unwrap();
				made["api_version"].xpect_eq(json!("2026-12-16"));
				// it watches payments, so is told of nothing else
				made["event_types"].as_array().unwrap().len().xpect_eq(4);
				text(made, "signature_key").to_string()
			};
			ChangeChecks::new(&scene.mock)
				.hook(&hook, MockDeliveries {
					good: MockSquare::delivery(&event, &key),
					old: None,
				})
				.await?;
			// one of another location is taken, and says nothing
			let landed = feed.state().await?.landed;
			let (parts, body) =
				MockSquare::delivery(&elsewhere, &key).into_parts();
			let body = body.into_bytes().await?;
			hook.deliver(&parts, &body, Timestamp::now())
				.await?
				.xpect_some();
			feed.state().await?.landed.xpect_eq(landed);
			OK
		})
		.await
		.unwrap();
}

/// What is both delivered and found is told once.
#[beet::test]
async fn tells_a_delivery_and_its_event_once() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["payments"]"#), async move |scene| {
			let feed = scene.feed("payments").await?;
			feed.pass().await?;
			let event = seller.seller().pay();
			let hook = scene.hook().await?;
			hook.register(Url::parse("https://example.com")?).await?;
			let key = {
				let seller = seller.seller();
				let made = seller.subscriptions.last().unwrap();
				text(made, "signature_key").to_string()
			};
			let (parts, body) = MockSquare::delivery(&event, &key).into_parts();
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

/// A webhook made here is the only one at its address however often it is
/// registered, and no other is touched.
#[beet::test]
async fn registers_a_webhook() {
	let mock = MockSquare::default();
	let seller = mock.clone();
	transport(&mock)
		.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
			let hook = scene.hook().await?;
			let url = Url::parse(HOOK_URL)?;
			let other = Url::parse("https://eu.example.com/hook")?;
			for url in [&other, &url, &url] {
				hook.hook
					.register(url.clone(), hook.minted.clone())
					.await?
					.xpect_none();
			}
			// the one made by hand was at this address
			seller.seller().subscriptions.len().xpect_eq(2);
			hook.hook.unregister(url).await?;
			let left = seller.seller().subscriptions.clone();
			left.len().xpect_eq(1);
			text(&left[0], "notification_url")
				.xpect_eq("https://eu.example.com/hook");
			OK
		})
		.await
		.unwrap();
}
