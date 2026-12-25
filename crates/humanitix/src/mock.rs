//! [`MockHumanitix`], one host on Humanitix, and the suites run over it.
//!
//! Written from Humanitix's own
//! [schema](https://developer.humanitix.com/v1/documentation/json), and from its
//! [webhooks guide](https://developer.humanitix.com/guides/webhooks.md).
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

const KEY: &str = "mock-key";
/// `whsec_` and the base64 of [`HOOK_KEY`].
const HOOK_SECRET: &str = "whsec_YSBtb2NrIHNpZ25pbmcga2V5";
const HOOK_KEY: &[u8] = b"a mock signing key";

/// Fewer than the hundred a page may hold, each reply naming how many it does,
/// so three pages take few records.
const A_PAGE: usize = 3;

/// The event tickets are sold to, and every other in Australia, one in each
/// state the API tells apart.
const FAIR: u64 = 1;
const DRAFT: u64 = 2;
const CUSTOM: u64 = 3;
const UNPLACED: u64 = 4;
const UNDATED: u64 = 5;
const EVENTS: u64 = 8;
/// Sold in New Zealand.
const ABROAD: u64 = 9;

/// How many orders the fair has.
const MANY: u64 = 8;
/// One of another event, and one of years ago.
const ELSEWHERE: u64 = 20;
const OLD: u64 = 21;

const EVENT: u64 = 0xe;
const DATE: u64 = 0xda;
const KIND: u64 = 0x7e;
const ORDER: u64 = 0x0d;
const TICKET: u64 = 0x71;

/// The id of the record of `kind` numbered `index`, of 24 digits.
fn id(kind: u64, index: u64) -> String { format!("{kind:08x}{index:016x}") }

/// A clone is the same host.
#[derive(Clone)]
struct MockHumanitix(Arc<Mutex<MockBoxOffice>>);

/// Each record as Humanitix answers it.
struct MockBoxOffice {
	events: Vec<Json>,
	orders: Vec<Json>,
	tickets: Vec<Json>,
	made: u64,
}

/// A refusal, by [its codes](https://developer.humanitix.com/v1/documentation/json).
struct Refused(u16, &'static str);

type Answer = std::result::Result<Json, Refused>;

impl Refused {
	const NO_EVENT: Self = Self(404, "event_not_found");
	const NO_ORDER: Self = Self(404, "order_not_found");
	const NO_TICKET: Self = Self(404, "ticket_not_found");
	const NO_ROUTE: Self = Self(404, "route_not_found");

	fn respond(&self) -> Response {
		Response::from_status_body(
			StatusCode::new(self.0),
			json!({
				"statusCode": self.0,
				"error": "Refused",
				"code": self.1,
				"message": format!("refused as {}", self.1),
				"requestId": "00000000-0000-4000-8000-000000000000",
			})
			.to_string(),
			MediaType::Json,
		)
	}
}

impl MockBoxOffice {
	const DAY: Duration = Duration::from_secs(24 * 60 * 60);

	fn ago(days: u64) -> Json {
		json!(
			(Timestamp::now() - Self::DAY * u32::try_from(days).unwrap())
				.format_iso8601()
		)
	}

	fn event(index: u64) -> Json {
		let day = |hour: u64| format!("2040-03-{index:02}T0{hour}:00:00.000Z");
		let mut event = json!({
			"_id": id(EVENT, index),
			"userId": id(0xa, 1),
			"currency": "AUD",
			"name": format!("Pottery fair {index}"),
			"description": "",
			"slug": format!("pottery-fair-{index}"),
			"url": format!("https://events.humanitix.com/pottery-fair-{index}"),
			"public": true,
			"published": index != DRAFT,
			"timezone": "Australia/Sydney",
			"startDate": day(1),
			"endDate": day(3),
			"totalCapacity": 100,
			"eventLocation": {
				"type": "address",
				"address": "1 Example Street, Sampleton",
			},
			"dates": [{
				"_id": id(DATE, index * 10),
				"startDate": day(1),
				"endDate": day(3),
			}],
			"ticketTypes": [],
			"location": "AU",
			"createdAt": Self::ago(500),
			"updatedAt": Self::ago(400),
		});
		match index {
			FAIR => {
				event["eventLocation"]["venueName"] = json!("Sample Hall");
				event["dates"] = json!([
					// not in order, and one there is no more
					{
						"_id": id(DATE, FAIR * 10 + 1),
						"startDate": "2040-04-01T01:00:00.000Z",
						"endDate": "2040-04-01T03:00:00.000Z",
					},
					event["dates"][0],
					{
						"_id": id(DATE, FAIR * 10 + 2),
						"startDate": "2040-05-01T01:00:00.000Z",
						"endDate": "2040-05-01T03:00:00.000Z",
						"deleted": true,
					},
				]);
				event["ticketTypes"] = json!([
					{ "_id": id(KIND, 1), "name": "Adult", "price": 37.5,
						"quantity": 60 },
					{ "_id": id(KIND, 2), "name": "Child", "price": 0 },
					{ "_id": id(KIND, 3), "name": "Supporter", "price": 0,
						"isDonation": true },
					{ "_id": id(KIND, 4), "name": "Pay as you can", "price": 5,
						"priceRange": { "enabled": true, "min": 5, "max": 50 } },
					{ "_id": id(KIND, 5), "name": "Early", "price": 25,
						"priceRange": { "enabled": false },
						"quantity": 10, "deleted": true },
					{ "_id": id(KIND, 6), "name": "Group" },
				]);
			}
			DRAFT => event["eventLocation"] = json!({ "type": "online" }),
			CUSTOM => {
				event["eventLocation"] = json!({
					"type": "custom",
					"instructions": "By the old jetty",
				});
			}
			UNPLACED => {
				event["eventLocation"] = json!({ "type": "toBeAnnounced" });
			}
			UNDATED => {
				event.as_object_mut().unwrap().remove("dates");
			}
			ABROAD => event["location"] = json!("NZ"),
			_ => {}
		}
		event
	}

	/// An order of one ticket to `event`, changed `days` ago. The second's
	/// ticket is canceled, the third's holder has arrived, the fourth's comes
	/// to the other date and the fifth names nobody.
	fn sell(&mut self, index: u64, event: u64, days: u64) {
		let changed = Self::ago(days);
		let (total, left, status) = match index {
			5 => (json!(0), json!(0), "free"),
			6 => (json!(39.99), json!(20), "partiallyRefunded"),
			7 => (json!(39.99), json!(0), "refunded"),
			_ => (json!(39.99), json!(39.99), "paid"),
		};
		let mut order = json!({
			"_id": id(ORDER, index),
			"orderName": format!("MOCK{index:04}"),
			"eventId": id(EVENT, event),
			"currency": "AUD",
			"eventDateId": id(DATE, event * 10),
			"status": "complete",
			"financialStatus": status,
			"firstName": "Ada",
			"lastName": "Sample",
			"email": "ada@example.com",
			"manualOrder": false,
			"completedAt": Self::ago(days + 1),
			"totals": { "total": left },
			"purchaseTotals": { "total": total },
			"salesChannel": "online",
			"location": "AU",
			"createdAt": Self::ago(days + 1),
			"updatedAt": changed,
		});
		if index == 8 {
			order["invoice"] = json!({ "paid": false, "sent": true });
		}
		self.orders.push(order);
		let mut ticket = json!({
			"_id": id(TICKET, index),
			"eventId": id(EVENT, event),
			"orderId": id(ORDER, index),
			"orderName": format!("MOCK{index:04}"),
			"currency": "AUD",
			"eventDateId": id(DATE, event * 10 + u64::from(index == 4)),
			"ticketTypeName": "Early",
			"ticketTypeId": id(KIND, 5),
			"discount": 0,
			"netPrice": 37.5,
			"taxes": 3.64,
			"fee": 2.49,
			"status": if index == 2 { "cancelled" } else { "complete" },
			"checkIn": { "checkedIn": index == 3 },
			"salesChannel": "online",
			"location": "AU",
			"createdAt": Self::ago(days + 1),
			"updatedAt": changed,
		});
		if index != 5 {
			ticket["firstName"] = json!("Bo");
			ticket["lastName"] = json!("Sample");
		}
		self.tickets.push(ticket);
	}

	fn sell_now(&mut self) -> u64 {
		self.made += 1;
		self.sell(self.made, FAIR, 0);
		self.made
	}

	fn ticket(&mut self, index: u64) -> &mut Json {
		self.tickets
			.iter_mut()
			.find(|ticket| ticket["_id"] == id(TICKET, index).as_str())
			.unwrap()
	}

	fn find(records: &[Json], key: &str, missing: Refused) -> Answer {
		records
			.iter()
			.find(|held| held["_id"] == key)
			.cloned()
			.ok_or(missing)
	}

	/// A page of `records` as the schema's lists are.
	fn page(name: &str, records: Vec<Json>, parts: &RequestParts) -> Answer {
		let number = |name: &str| {
			parts
				.get_param(name)
				.and_then(|value| value.parse::<usize>().ok())
		};
		// `page` is required, from 1, and `pageSize` at most a hundred
		let (Some(page @ 1..), Some(size @ 1..=100)) =
			(number("page"), number("pageSize"))
		else {
			return Err(Refused(400, "invalid_request"));
		};
		// changed at or after
		let since = parts
			.get_param("since")
			.map(|since| Timestamp::parse_rfc3339(since).unwrap());
		let is_since = |held: &Json| {
			let changed = held["updatedAt"].as_str().unwrap();
			since.is_none_or(|since| {
				Timestamp::parse_rfc3339(changed).unwrap() >= since
			})
		};
		let records = records.into_iter().filter(is_since).collect::<Vec<_>>();
		let size = size.min(A_PAGE);
		Ok(json!({
			"total": records.len(),
			"page": page,
			"pageSize": size,
			name: records
				.into_iter()
				.skip((page - 1) * size)
				.take(size)
				.collect::<Vec<_>>(),
		}))
	}

	fn read(&self, path: &[&str], parts: &RequestParts) -> Answer {
		let market = parts.get_param("overrideLocation").unwrap_or("AU");
		let of = |records: &[Json], event: &str| {
			records
				.iter()
				.filter(|held| held["eventId"] == event)
				.cloned()
				.collect::<Vec<_>>()
		};
		if let ["events"] = path {
			let events = self.events.iter();
			let events = events.filter(|event| event["location"] == market);
			return Self::page("events", events.cloned().collect(), parts);
		}
		let ["events", event, rest @ ..] = path else {
			return Err(Refused::NO_ROUTE);
		};
		// every id is checked before it is looked for
		if path.iter().any(|part| {
			part.len() < 6
				|| (part.len() != 24
					&& !["events", "orders", "tickets"].contains(part))
		}) {
			return Err(Refused(400, "invalid_request"));
		}
		let held = Self::find(&self.events, event, Refused::NO_EVENT)?;
		match rest {
			[] => Ok(held),
			["orders"] => Self::page("orders", of(&self.orders, event), parts),
			["tickets"] => {
				Self::page("tickets", of(&self.tickets, event), parts)
			}
			["orders", order] => {
				Self::find(&of(&self.orders, event), order, Refused::NO_ORDER)
			}
			["tickets", ticket] => Self::find(
				&of(&self.tickets, event),
				ticket,
				Refused::NO_TICKET,
			),
			_ => Err(Refused::NO_ROUTE),
		}
	}

	fn act(&mut self, path: &[&str], body: &[u8]) -> Answer {
		let ["events", event, "tickets", ticket, act] = path else {
			return Err(Refused::NO_ROUTE);
		};
		let made = self.made + 1;
		let held = self
			.tickets
			.iter_mut()
			.find(|held| held["_id"] == *ticket && held["eventId"] == *event)
			.ok_or(Refused::NO_TICKET)?;
		let is_complete = held["status"] == "complete";
		let is_in = held["checkIn"]["checkedIn"] == true;
		let now = Self::ago(0);
		match *act {
			"check-in" if !is_complete => {
				Err(Refused(409, "ticket_not_complete"))
			}
			"check-in" | "check-out" => {
				let arrives = *act == "check-in";
				if arrives != is_in {
					held["checkIn"] = json!({ "checkedIn": arrives });
					held["updatedAt"] = now;
				}
				Ok(json!({ "scanningMessages": [] }))
			}
			"transfer" if !is_complete || is_in => {
				Err(Refused(422, "ticket_not_transferable"))
			}
			"transfer" => {
				let to = serde_json::from_slice::<Json>(body).unwrap();
				for name in ["firstName", "lastName", "email", "mobile"] {
					if to[name].as_str().is_none_or(str::is_empty) {
						return Err(Refused(400, "invalid_request"));
					}
				}
				// the one there was ends, and another is made
				held["status"] = json!("cancelled");
				held["updatedAt"] = now.clone();
				let mut ticket = held.clone();
				ticket["_id"] = json!(id(TICKET, made));
				ticket["orderId"] = json!(id(ORDER, made));
				ticket["status"] = json!("complete");
				ticket["firstName"] = to["firstName"].clone();
				ticket["lastName"] = to["lastName"].clone();
				self.made = made;
				self.tickets.push(ticket.clone());
				ticket["orderHasUnansweredRequiredQuestions"] = json!(false);
				ticket["orderEditLink"] = json!("");
				Ok(ticket)
			}
			_ => Err(Refused::NO_ROUTE),
		}
	}
}

impl MockHumanitix {
	fn office(&self) -> MutexGuard<'_, MockBoxOffice> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// `body` as [Humanitix signs it](https://developer.humanitix.com/guides/webhooks.md#verify-the-signature),
	/// `ago` seconds ago.
	fn delivery(body: &Json, ago: i64) -> Request {
		let (body, time) = (body.to_string(), Timestamp::now().secs() - ago);
		let signature = HmacSha256::sign(
			HOOK_KEY,
			format!("evt_mock.{time}.{body}").as_bytes(),
		);
		Request::post("https://example.com/changes/hook/humanitix")
			.with_header_raw("webhook-id", "evt_mock")
			.with_header_raw("webhook-timestamp", &time.to_string())
			.with_header_raw(
				"webhook-signature",
				&format!("v1,{}", BASE64_STANDARD.encode(signature)),
			)
			.with_body(body)
	}
}

impl Default for MockHumanitix {
	fn default() -> Self {
		let mut office = MockBoxOffice {
			events: (1..=ABROAD).map(MockBoxOffice::event).collect(),
			orders: Vec::new(),
			tickets: Vec::new(),
			made: 100,
		};
		for index in 1..=MANY {
			office.sell(index, FAIR, index * 2);
		}
		office.sell(ELSEWHERE, CUSTOM, 31);
		office.sell(OLD, DRAFT, 500);
		Self(Arc::new(Mutex::new(office)))
	}
}

impl VendorMock for MockHumanitix {
	fn install(&self, app: &mut App) { app.add_plugins(HumanitixPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			if parts.headers.first_raw("x-api-key") != Some(KEY) {
				return Refused(401, "api_key_invalid").respond().xok();
			}
			let path =
				parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
			let ["v1", path @ ..] = path.as_slice() else {
				return Refused::NO_ROUTE.respond().xok();
			};
			let mut office = this.office();
			let answer = match parts.method().as_str() {
				"GET" => office.read(path, &parts),
				_ => office.act(path, &body),
			};
			match answer {
				Ok(answer) => Response::with_json(&answer),
				Err(refused) => refused.respond().xok(),
			}
		})
	}

	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_transfer =
			request.path().last().is_some_and(|part| part == "transfer");
		match refusal {
			MockRefusal::LapsedToken => Refused(401, "api_key_revoked"),
			MockRefusal::RefusedScope => Refused(403, "scope_required"),
			MockRefusal::Forbidden => Refused(401, "account_disabled"),
			MockRefusal::NotFound => Refused::NO_EVENT,
			MockRefusal::Unavailable => Refused(503, "service_unavailable"),
			MockRefusal::Throttled { wait } => {
				return Refused(429, "rate_limited")
					.respond()
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
			}
			MockRefusal::QuotaSpent if is_transfer => {
				return Refused(429, "transfer_limit_reached")
					.respond()
					.with_header("retry-after", "3600")
					.xsome();
			}
			// nothing else is limited by the day, and a page is a number
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut office = self.office();
		match event {
			MockEvent::Arrives { .. } => {
				office.sell_now();
			}
			MockEvent::Changes { resource } => {
				let records = match resource.as_str() {
					"orders" => &mut office.orders,
					_ => &mut office.tickets,
				};
				records[0]["updatedAt"] = MockBoxOffice::ago(0);
			}
			MockEvent::Vanishes { .. } => {
				let ticket = office.ticket(1);
				ticket["status"] = json!("cancelled");
				ticket["updatedAt"] = MockBoxOffice::ago(0);
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// An account of the mock, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<HumanitixAccount bx:ref="host" name="host" secret="humanitix"
				hook_secret="humanitix-hook"/>
			<Humanitix account=$entity:host {product}/>"#
		)
	}

	fn transport(mock: &MockHumanitix) -> MockTransport {
		MockTransport::new(mock.clone())
			.with_secret("humanitix", KEY)
			.with_secret("humanitix-hook", HOOK_SECRET)
	}

	fn event(index: u64) -> TicketedEventId {
		TicketedEventId::parse(&id(EVENT, index)).unwrap()
	}

	fn order(event: u64, index: u64) -> OrderId {
		OrderId::parse(&format!("{}:{}", id(EVENT, event), id(ORDER, index)))
			.unwrap()
	}

	fn attendee(index: u64) -> AttendeeId {
		AttendeeId::parse(&format!("{}:{}", id(EVENT, FAIR), id(TICKET, index)))
			.unwrap()
	}

	fn time(text: &str) -> Timestamp { Timestamp::parse_rfc3339(text).unwrap() }

	fn session(id: String, start: &str, end: &str) -> EventSession {
		let zone = TimeZoneId::parse("Australia/Sydney").unwrap();
		let zoned = |text| ZonedTime::new(time(text), zone.clone());
		EventSession {
			id: EventSessionId::parse(&id).unwrap(),
			span: TimeSpan::new(zoned(start), zoned(end)).unwrap(),
		}
	}

	/// An event as [`MockBoxOffice::event`] has it.
	fn known(index: u64, place: EventPlace) -> TicketedEvent {
		let session_id = match index {
			UNDATED => id(EVENT, index),
			_ => id(DATE, index * 10),
		};
		let mut sessions = vec![session(
			session_id,
			&format!("2040-03-{index:02}T01:00:00Z"),
			&format!("2040-03-{index:02}T03:00:00Z"),
		)];
		if index == FAIR {
			sessions.push(session(
				id(DATE, 11),
				"2040-04-01T01:00:00Z",
				"2040-04-01T03:00:00Z",
			));
		}
		TicketedEvent {
			id: event(index),
			name: format!("Pottery fair {index}").into(),
			url: Url::parse(format!(
				"https://events.humanitix.com/pottery-fair-{index}"
			))
			.unwrap()
			.xsome(),
			state: match index {
				DRAFT => TicketedEventState::Draft,
				_ => TicketedEventState::Published,
			},
			place,
			sessions,
		}
	}

	fn venue(name: &str, address: Option<&str>) -> EventPlace {
		EventPlace::Venue {
			name: name.into(),
			address: address.map(SmolStr::new),
		}
	}

	fn aud(amount: &str) -> Money {
		Money::parse(&format!("{amount} AUD")).unwrap()
	}

	fn buyer() -> Buyer {
		Buyer {
			contact: None,
			name: Some("Ada Sample".into()),
			email: Some("ada@example.com".into()),
		}
	}

	fn changed(record: &Json, field: &str) -> Timestamp {
		time(record[field].as_str().unwrap())
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_tickets() {
		let mock = MockHumanitix::default();
		let kind = |index, name: &str, price, quantity| TicketType {
			id: TicketTypeId::parse(&id(KIND, index)).unwrap(),
			name: name.into(),
			price,
			quantity,
		};
		let held = |index: u64| TicketAttendee {
			id: attendee(index),
			order: Some(order(FAIR, index)),
			event: event(FAIR),
			session: EventSessionId::parse(&id(DATE, 10)).unwrap(),
			ticket_type: Some(TicketTypeId::parse(&id(KIND, 5)).unwrap()),
			ticket_type_name: "Early".into(),
			name: (index != 5).then(|| "Bo Sample".into()),
			state: match index {
				2 => TicketState::Canceled,
				_ => TicketState::Valid,
			},
			checked_in: index == 3,
		};
		let street = "1 Example Street, Sampleton";
		let placed = changed(&mock.office().orders[0], "completedAt");
		let ids = TicketingMockIds {
			events: (1..=EVENTS).map(event).collect(),
			known: vec![
				known(FAIR, venue("Sample Hall", Some(street))),
				known(DRAFT, EventPlace::Online),
				known(CUSTOM, venue("By the old jetty", None)),
				known(UNPLACED, EventPlace::Unstated),
				known(UNDATED, venue(street, Some(street))),
			],
			event: event(FAIR),
			ticket_types: vec![
				kind(1, "Adult", TicketPrice::Fixed(aud("37.50")), Some(60)),
				kind(2, "Child", TicketPrice::Free, None),
				kind(3, "Supporter", TicketPrice::Chosen, None),
				kind(4, "Pay as you can", TicketPrice::Chosen, None),
				kind(5, "Early", TicketPrice::Fixed(aud("25.00")), Some(10)),
				kind(6, "Group", TicketPrice::Unknown("unstated".into()), None),
			],
			orders: (1..=MANY).map(|index| order(FAIR, index)).collect(),
			order: TicketOrder {
				id: order(FAIR, 1),
				event: event(FAIR),
				buyer: buyer(),
				total: aud("39.99"),
				placed,
			},
			// none is ever answered
			unfinished: None,
			attendees: (1..=MANY).map(attendee).collect(),
			holders: [3, 2, 5].map(held).to_vec(),
			attendance: (EventSessionId::parse(&id(DATE, 10)).unwrap(), {
				Attendance {
					expected: 6,
					arrived: 1,
				}
			}),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["ticketing"]"#), async move |scene| {
				let tickets = scene.handle::<TicketingClient>().await?;
				TicketingClient::run(tickets, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_orders() {
		let mock = MockHumanitix::default();
		let first = mock.office().orders[0].clone();
		let state = |index, payment| {
			(order(FAIR, index), OrderStatus::Completed, payment)
		};
		let ids = OrderMockIds {
			orders: (1..=MANY)
				.map(|index| order(FAIR, index))
				.chain([order(CUSTOM, ELSEWHERE)])
				.collect(),
			order: Order {
				id: order(FAIR, 1),
				number: "MOCK0001".into(),
				created: changed(&first, "createdAt"),
				changed: changed(&first, "updatedAt"),
				status: OrderStatus::Completed,
				payment: OrderPayment::Paid,
				total: aud("39.99"),
				buyer: buyer(),
				is_test: false,
				lines: Vec::new(),
			},
			states: vec![
				state(5, OrderPayment::Paid),
				state(6, OrderPayment::PartlyRefunded),
				state(7, OrderPayment::Refunded),
				state(8, OrderPayment::Unpaid),
			],
			long: None,
			old: Some(order(DRAFT, OLD)),
		};
		transport(&mock)
			.run(&scene(r#"verbs=["orders"]"#), async move |scene| {
				let orders = scene.handle::<Orders>().await?;
				// what a refund left is not what was paid
				let refunded = orders.get(order(FAIR, 7)).await?.unwrap();
				refunded.total.xpect_eq(aud("39.99"));
				Orders::run(orders, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for resource in ["attendees", "orders"] {
			transport(&MockHumanitix::default())
				.run(
					&scene(&format!(r#"watch=["{resource}"]"#)),
					async move |scene| {
						let feed = scene.feed(resource).await?;
						ChangeChecks::new(&scene.mock).feed(&feed).await
					},
				)
				.await
				.unwrap();
		}
	}

	/// An account Humanitix disabled is watched no more.
	#[beet::test]
	async fn ends_with_the_account() {
		transport(&MockHumanitix::default())
			.run(&scene(r#"watch=["orders"]"#), async |scene| {
				let feed = scene.feed("orders").await?;
				feed.pass().await?;
				for refusal in
					[MockRefusal::Forbidden, MockRefusal::LapsedToken]
				{
					scene.mock.fail_next(MockFault::Refuse(refusal));
					let err = feed.pass().await.unwrap_err();
					WatchEnded::is(&err)
						.xpect_eq(refusal == MockRefusal::Forbidden);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A body of a kind with an order, and one of a ticket scanned.
	fn sold(office: &MockBoxOffice) -> Json {
		json!({
			"type": "order.completed",
			"timestamp": "2026-11-20T03:04:05.678Z",
			"data": { "order": office.orders.last().unwrap() },
		})
	}

	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockHumanitix::default();
		let body = sold(&mock.office());
		transport(&mock)
			.run(&scene(r#"watch=["orders"]"#), async move |scene| {
				let hook = scene.hook().await?;
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockHumanitix::delivery(&body, 0),
						old: Some(MockHumanitix::delivery(&body, 3_600)),
					})
					.await
			})
			.await
			.unwrap();
	}

	/// What is both delivered and polled is told once, a ticket named by its id
	/// alone is told, and what is about neither is taken.
	#[beet::test]
	async fn tells_a_delivery_once() {
		let mock = MockHumanitix::default();
		transport(&mock)
			.run(&scene(r#"watch=["attendees", "orders"]"#), {
				let mock = mock.clone();
				async move |scene| {
					let orders = scene.feed("orders").await?;
					let tickets = scene.feed("attendees").await?;
					orders.pass().await?;
					tickets.pass().await?;
					let hook = scene.hook().await?;
					let deliver = async |body: &Json| -> Result {
						let (parts, body) =
							MockHumanitix::delivery(body, 0).into_parts();
						let body = body.into_bytes().await?;
						hook.deliver(&parts, &body, Timestamp::now()).await?;
						OK
					};
					// 1. told as it is sold, and not again as it is polled
					mock.office().sell_now();
					let body = sold(&mock.office());
					deliver(&body).await?;
					orders.pass().await?.landed.xpect_eq(1);
					// 2. scanned at the door
					let mut scanned = body;
					scanned["type"] = json!("ticket.checked_in");
					scanned["data"]["ticketId"] = json!(id(TICKET, 1));
					deliver(&scanned).await?;
					deliver(&scanned).await?;
					let landed = tickets.pass().await?.landed;
					// with the ticket sold above, which only its feed tells
					landed.xpect_eq(2);
					// 3. a test, and an event, which hold neither
					deliver(&json!({
						"type": "webhook.test",
						"timestamp": "2026-11-20T03:04:05.678Z",
						"data": { "subscriptionId": id(0xb, 1) },
					}))
					.await?;
					OK
				}
			})
			.await
			.unwrap();
	}

	/// The door, which may be asked twice of anybody.
	#[beet::test]
	async fn lets_people_in() {
		let mock = MockHumanitix::default();
		transport(&mock)
			.run(&scene(r#"verbs=["humanitix"]"#), async |scene| {
				let client = scene.own::<HumanitixClient>().await?;
				let tickets = TicketingClient::new(client.clone());
				let is_in = async || -> Result<bool> {
					let held = tickets.attendee(attendee(1)).await?;
					held.unwrap().checked_in.xok()
				};
				for _ in 0..2 {
					let held = client.check_in(attendee(1)).await?;
					held.checked_in.xpect_true();
					is_in().await?.xpect_true();
				}
				for _ in 0..2 {
					let held = client.check_out(attendee(1)).await?;
					held.checked_in.xpect_false();
					is_in().await?.xpect_false();
				}
				// one canceled is turned away, and one of nobody is not found
				let kind = |err: BevyError| HumanitixClient::refusal(&err);
				client
					.check_in(attendee(2))
					.await
					.unwrap_err()
					.xmap(kind)
					.xpect_eq(Some(ApiFailureKind::Conflict));
				client
					.check_in(attendee(999))
					.await
					.unwrap_err()
					.xmap(kind)
					.xpect_eq(Some(ApiFailureKind::NotFound));
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn hands_a_ticket_on_once() {
		let mock = MockHumanitix::default();
		let made = mock.clone();
		transport(&mock)
			.run(&scene(r#"verbs=["humanitix"]"#), async move |scene| {
				let transfers = scene
					.own::<HumanitixClient>()
					.await?
					.with_receipts(CallReceipts::new(
						TableStore::new(InMemoryTableStore::new()),
						Humanitix::ID,
						"host",
					));
				// each act has a ticket of its own
				let sold = Arc::new(Mutex::new(Vec::<u64>::new()));
				let ticket = {
					let made = made.clone();
					move |act: usize| {
						let mut sold = sold.lock().unwrap();
						while sold.len() <= act {
							sold.push(made.office().sell_now());
						}
						sold[act]
					}
				};
				let checks = ContractChecks::new(&scene.mock);
				let ask = |act: usize, token| {
					transfers.transfer(
						attendee(ticket(act)),
						HumanitixHolder {
							given_name: format!("Cy {act}").into(),
							family_name: "Sample".into(),
							email: "cy@example.com".into(),
							phone: "0491570006".into(),
						},
						token,
					)
				};
				let happened = |act: usize| -> Reply<usize> {
					let name = format!("Cy {act}");
					let count = made
						.office()
						.tickets
						.iter()
						.filter(|ticket| ticket["firstName"] == name.as_str())
						.count();
					Box::pin(async move { count.xok() })
				};
				checks.act("transfer", false, ask, happened).await?;
				// the answer is the new ticket, and the old one is no good
				let act = checks.next_act();
				let new = ask(act, CallToken::mint()).await?;
				let tickets =
					TicketingClient::new(scene.own::<HumanitixClient>().await?);
				let held = tickets.attendee(new).await?.unwrap();
				held.name.xpect_eq(Some(format!("Cy {act} Sample").into()));
				let old = tickets.attendee(attendee(ticket(act))).await?;
				old.unwrap().state.xpect_eq(TicketState::Canceled);
				// ten in a day
				scene
					.mock
					.fail_next(MockFault::Refuse(MockRefusal::QuotaSpent));
				let act = checks.next_act();
				let refused = ask(act, CallToken::mint()).await.unwrap_err();
				HumanitixClient::refusal(&refused)
					.xpect_eq(Some(ApiFailureKind::QuotaSpent));
				OK
			})
			.await
			.unwrap();
	}

	/// A list answers one market, which a tag names.
	#[beet::test]
	async fn reads_the_market_it_names() {
		let mock = MockHumanitix::default();
		transport(&mock)
			.run(
				&scene(r#"market="nz" verbs=["ticketing"]"#),
				async |scene| {
					let tickets = scene.handle::<TicketingClient>().await?;
					let events = tickets.events(None, None).await?.items;
					events
						.into_iter()
						.map(|event| event.id)
						.collect::<Vec<_>>()
						.xpect_eq(vec![event(ABROAD)]);
					OK
				},
			)
			.await
			.unwrap();
	}

	/// No call of Humanitix's adds a webhook, so whoever would is told where.
	#[beet::test]
	async fn says_where_a_webhook_is_added() {
		transport(&MockHumanitix::default())
			.run(
				r#"<HumanitixAccount bx:ref="host" name="host" secret="humanitix"/>
				<Humanitix account=$entity:host watch=["orders"]/>"#,
				async |scene| {
					scene
						.hook()
						.await?
						.register(Url::parse("https://example.com/hook")?)
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains("account/advanced/webhooks")
						.xpect_contains("`hook_secret`");
					OK
				},
			)
			.await
			.unwrap();
	}
}
