//! [`MockRaisely`], one campaign, and the suites run over it.
//!
//! Written from the schemas and examples of Raisely's
//! [reference](https://developers.raisely.com/reference) and its guides to
//! [paging](https://developers.raisely.com/docs/pagination-sorting),
//! [errors](https://developers.raisely.com/docs/error-handling) and
//! [webhooks](https://developers.raisely.com/docs/about-webhooks).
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

const CAMPAIGN: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
const DAY: i64 = 24 * 60 * 60 * 1_000;

/// A clone is the same campaign.
#[derive(Clone)]
struct MockRaisely(Arc<Mutex<MockCampaign>>);

struct MockCampaign {
	/// Each as `GET /donations/{uuid}` answers it, private fields with it.
	donations: Vec<Json>,
	webhooks: Vec<Json>,
	/// What changes, once the next page has been answered.
	between: Option<fn(&mut MockCampaign)>,
	/// Whether it sorts by what it is asked to.
	is_sorting: bool,
	/// The most it answers at once, whatever it is asked for.
	most: usize,
}

type Answer = std::result::Result<Json, (u16, &'static str, &'static str)>;

const MISSING: (u16, &str, &str) = (
	404,
	"not found",
	"One or more of the requested records could not be found",
);

fn time(millis: i64) -> String {
	Timestamp::from_millis(millis).format_iso8601()
}

fn millis(time: &Json) -> i64 {
	Timestamp::parse_rfc3339(time.as_str().unwrap())
		.unwrap()
		.millis()
}

fn now() -> i64 { Timestamp::now().millis() }

/// Dollars, by cents.
fn aud(cents: i64) -> Money {
	Money::from_minor_units(cents, Currency::parse("AUD").unwrap())
}

/// The donations it begins with.
const PAID: usize = 0;
const TICKETS: usize = 1;
const TIPPED: usize = 2;
const PART_REFUNDED: usize = 3;
const REFUNDED: usize = 4;
const PENDING: usize = 5;
const FAILED: usize = 6;
const OFFLINE: usize = 7;
const ELSEWHERE: usize = 8;

impl MockCampaign {
	fn new() -> Self {
		let mut this = Self {
			donations: default(),
			webhooks: default(),
			between: None,
			is_sorting: true,
			most: 100,
		};
		for index in 0..=ELSEWHERE {
			let made = now() - (20 - index as i64) * DAY;
			this.donate(made);
			let donation = this.donations.last_mut().unwrap();
			let change = match index {
				TICKETS => json!({
					"orderUuid": "0dde0000-0000-0000-0000-000000000001",
					"items": [
						{ "type": "TICKET", "description": "Dinner",
							"amount": 4000, "quantity": 2 },
						{ "type": "DONATION", "description": null,
							"amount": 1000, "quantity": null },
					],
				}),
				TIPPED => json!({
					"total": 5250, "fee": 250, "feeModel": "OPTIONAL_TIP",
				}),
				// split between two, `designation` being the larger
				PART_REFUNDED => json!({
					"amountRefunded": 2000,
					"allocations": [
						{
							"designationUuid":
								"dddddddd-dddd-dddd-dddd-dddddddddddd",
							"designation": {
								"uuid": "dddddddd-dddd-dddd-dddd-dddddddddddd",
								"name": "general",
								"publicName": "General Fund",
							},
							"amount": 3000,
							"amountRefunded": 2000,
						},
						{
							"designationUuid":
								"ffffffff-ffff-ffff-ffff-ffffffffffff",
							"designation": {
								"uuid": "ffffffff-ffff-ffff-ffff-ffffffffffff",
								"name": "research",
								"publicName": "Research Fund",
							},
							"amount": 2000,
							"amountRefunded": 0,
						},
					],
				}),
				REFUNDED => json!({
					"status": "REFUNDED", "amountRefunded": 5000,
				}),
				PENDING => json!({ "status": "PENDING" }),
				FAILED => json!({
					"status": "FAILED", "declineCode": "insufficient_funds",
				}),
				OFFLINE => json!({
					"type": "OFFLINE", "method": "OFFLINE", "feeModel": null,
					"mode": "LIVE", "date": time(made - 5 * DAY),
					"fee": null,
				}),
				ELSEWHERE => json!({ "campaignUuid": OTHER }),
				_ => json!({}),
			};
			for (key, value) in change.as_object().unwrap() {
				donation[key] = value.clone();
			}
		}
		this
	}

	fn uuid(index: usize) -> String {
		format!("d0000000-0000-0000-0000-{index:012}")
	}

	/// A donation made at `made`, by the published example.
	fn donate(&mut self, made: i64) -> String {
		let uuid = Self::uuid(self.donations.len());
		self.donations.push(json!({
			"uuid": uuid,
			"id": 12345,
			"campaignUuid": CAMPAIGN,
			"createdAt": time(made),
			"updatedAt": time(made),
			"type": "ONLINE",
			"method": "CREDIT_CARD",
			"methodType": "APPLE_PAY",
			"mode": "TEST",
			"status": "OK",
			"processing": "ONCE",
			"currency": "AUD",
			"amount": 5000,
			"fee": 125,
			"feeModel": "FLAT_FEE",
			"total": 5000,
			"amountRefunded": 0,
			"anonymous": true,
			"message": "Go Wren!",
			"email": "ash@example.com",
			"firstName": "Ash",
			"lastName": "Hill",
			"fullName": "Ash Hill",
			"card": "card_mock",
			"cardPreview": "4242",
			"orderUuid": null,
			"items": [],
			"profile": {
				"uuid": "cccccccc-cccc-cccc-cccc-cccccccccccc",
				"name": "Wren runs",
			},
			"designation": {
				"uuid": "dddddddd-dddd-dddd-dddd-dddddddddddd",
				"name": "general",
				"publicName": "General Fund",
			},
			"public": { "team": "Hills" },
			"private": { "crm": "12" },
			"user": {
				"uuid": "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
				"accessToken": format!("{}donor", MockTransport::CREDENTIAL),
			},
		}));
		uuid
	}

	fn find(&self, uuid: &str) -> Option<&Json> {
		self.donations.iter().find(|held| held["uuid"] == uuid)
	}

	fn update(&mut self, uuid: &str, change: Json) {
		let donation = self
			.donations
			.iter_mut()
			.find(|held| held["uuid"] == uuid)
			.unwrap();
		for (key, value) in change.as_object().unwrap() {
			donation[key] = value.clone();
		}
		donation["updatedAt"] = json!(time(now()));
	}

	/// By [Pagination & Sorting](https://developers.raisely.com/docs/pagination-sorting).
	fn page(&self, rows: Vec<Json>, params: &RequestParams) -> Json {
		let number = |key: &str, or: usize| {
			params.get(key).map_or(or, |text| text.parse().unwrap())
		};
		let limit = number("limit", 100).min(self.most);
		let offset = number("offset", 0);
		let total = rows.len();
		json!({
			"data": rows
				.into_iter()
				.skip(offset)
				.take(limit)
				.collect::<Vec<_>>(),
			"pagination": {
				"total": total,
				"pages": total.div_ceil(limit),
				"limit": limit,
				"offset": offset,
				"prevUrl": false,
				"nextUrl": match offset + limit < total {
					true => json!("https://api.raisely.com/v3/next"),
					false => json!(false),
				},
			},
		})
	}

	fn list(&mut self, params: &RequestParams) -> Json {
		for entry in params.iter() {
			assert!(
				["private", "sort", "order", "offset", "limit"]
					.contains(&entry.key.as_str()),
				"no `{}`",
				entry.key
			);
		}
		let mut rows = self
			.donations
			.iter()
			.filter(|donation| donation["campaignUuid"] == CAMPAIGN)
			.cloned()
			.collect::<Vec<_>>();
		let column = match self.is_sorting {
			true => params.get("sort").unwrap(),
			false => "createdAt",
		};
		rows.sort_by_key(|row| millis(&row[column]));
		if params.get("order") == Some("desc") {
			rows.reverse();
		}
		let page = self.page(rows, params);
		let is_whole = params.get("limit") == Some("100")
			&& params.get("order") == Some("asc");
		if is_whole && let Some(change) = self.between.take() {
			change(self);
		}
		page
	}

	fn webhook(
		&mut self,
		method: &str,
		uuid: Option<&str>,
		params: &RequestParams,
		body: &Json,
	) -> Answer {
		let place = self
			.webhooks
			.iter()
			.position(|held| Some(held["uuid"].as_str().unwrap()) == uuid);
		match (method, uuid, place) {
			("GET", None, _) => {
				assert_eq!(params.get("campaign"), Some(CAMPAIGN));
				Ok(self.page(self.webhooks.clone(), params))
			}
			("POST", None, _) => {
				let mut made = body["data"].clone();
				made["uuid"] = json!(format!("f000-{}", self.webhooks.len()));
				self.webhooks.push(made.clone());
				Ok(json!({ "data": made }))
			}
			("PATCH", _, Some(place)) => {
				let held = &mut self.webhooks[place];
				for (key, value) in body["data"].as_object().unwrap() {
					// the one key its update does not take
					assert_ne!(key, "campaignUuid");
					held[key] = value.clone();
				}
				Ok(json!({ "data": held }))
			}
			("DELETE", _, Some(place)) => {
				Ok(json!({ "data": self.webhooks.remove(place) }))
			}
			_ => Err(MISSING),
		}
	}

	fn answer(&mut self, parts: &RequestParts, body: &Bytes) -> Answer {
		if !parts
			.headers
			.first_raw("authorization")
			.is_some_and(|header| header.starts_with("Bearer "))
		{
			return Err((401, "unauthorized", "Not logged in"));
		}
		let url = parts.url();
		assert_eq!(url.host(), Some("api.raisely.com"));
		let path = url.path().iter().map(AsRef::as_ref).collect::<Vec<&str>>();
		let body = serde_json::from_slice::<Json>(body).unwrap_or_default();
		let method = parts.method().as_str();
		let donation = |donation: Option<&Json>| {
			assert_eq!(url.params().get("private"), Some("true"));
			donation
				.map(|donation| json!({ "data": donation }))
				.ok_or(MISSING)
		};
		match (method, path.as_slice()) {
			("GET", ["v3", "authenticate"]) => Ok(json!({
				"data": {
					"uuid": "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
					"email": "admin@example.com",
				},
				"campaigns": [CAMPAIGN],
				"roles": ["ORG_ADMIN"],
			})),
			// by its uuid or its path
			("GET", ["v3", "campaigns", CAMPAIGN | "run-for-a-cure"]) => {
				Ok(json!({ "data": {
					"uuid": CAMPAIGN,
					"name": "Run for a cure",
					"path": "run-for-a-cure",
					"currency": "AUD",
					"mode": "TEST",
				}}))
			}
			("GET", ["v3", "campaigns", CAMPAIGN, "donations"]) => {
				Ok(self.list(url.params()))
			}
			("GET", ["v3", "donations", uuid]) => donation(self.find(uuid)),
			("GET", ["v3", "orders", uuid]) => self
				.donations
				.iter()
				.find(|donation| donation["orderUuid"] == *uuid)
				.map(|donation| {
					json!({ "data": {
						"uuid": uuid,
						"orderId": "ORD-1234",
						"donationUuid": donation["uuid"],
					}})
				})
				.ok_or(MISSING),
			(method, ["v3", "webhooks", uuid @ ..]) => {
				self.webhook(method, uuid.first().copied(), url.params(), &body)
			}
			_ => Err(MISSING),
		}
	}
}

impl Default for MockRaisely {
	fn default() -> Self { Self(Arc::new(Mutex::new(MockCampaign::new()))) }
}

impl MockRaisely {
	fn campaign(&self) -> MutexGuard<'_, MockCampaign> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn refused(status: u16, code: &str, detail: &str) -> Response {
		Response::from_status_body(
			StatusCode::new(status),
			json!({
				"detail": detail,
				"code": code,
				"type": format!("/errors/types/{}", code.replace(' ', "-")),
				"status": status,
				"instance": "/errors/occurrence/mock",
				"time": time(now()),
				"errors": [{
					"code": code, "message": detail, "status": status,
				}],
			})
			.to_string(),
			MediaType::Json,
		)
	}

	/// What it posts of a donation, the secret in the body.
	fn delivery(event: &str, donation: &Json, secret: &str) -> Request {
		// its published example says no more of when than when it was made
		let mut donation = donation.clone();
		donation.as_object_mut().unwrap().remove("updatedAt");
		Request::post("https://us.example.com/changes/hook/raisely")
			.with_json_body(&json!({
				"secret": secret,
				"data": {
					"uuid": "79d37040-c333-11e7-8f3c-c766ac08c846",
					"type": event,
					"createdAt": time(now()),
					"source": format!("campaign:{CAMPAIGN}"),
					"data": donation,
					"context": { "pathname": "/my-example-page" },
				},
			}))
			.unwrap()
	}
}

impl VendorMock for MockRaisely {
	fn install(&self, app: &mut App) { app.add_plugins(RaiselyPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.campaign().answer(&parts, &body) {
				Ok(answer) => Response::with_json(&answer),
				Err((status, code, detail)) => {
					Self::refused(status, code, detail).xok()
				}
			}
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let (status, code, detail) = match refusal {
			MockRefusal::LapsedToken => {
				(401, "invalid token", "The token supplied was invalid")
			}
			MockRefusal::Forbidden => {
				(403, "forbidden", "Logged in but access is denied")
			}
			// which says no time
			MockRefusal::Throttled { .. } => (
				429,
				"rate limit exceeded",
				"Too many requests sent in a short period of time",
			),
			MockRefusal::NotFound => MISSING,
			MockRefusal::Unavailable => {
				(503, "internal error", "Unexpected internal error")
			}
			// a key has no scopes, a day no quota and a list no cursor
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		};
		Some(Self::refused(status, code, detail))
	}

	fn happen(&self, _: MockEvent) { self.campaign().donate(now()); }
}

mod test {
	use super::*;

	fn scene(product: &str) -> String {
		format!(
			r#"<RaiselyAccount bx:ref="run" name="run" campaign="{CAMPAIGN}"
				secret="raisely"/>
			<Raisely account=$entity:run {product}/>"#
		)
	}

	fn transport(mock: &MockRaisely) -> MockTransport {
		MockTransport::new(mock.clone())
	}

	/// What the webhook made here is proven by.
	async fn minted(hook: &ProductHook) -> Result<String> {
		hook.minted.get().await?.unwrap().expose().to_string().xok()
	}

	fn id(index: usize) -> PaymentId {
		PaymentId::parse(&MockCampaign::uuid(index)).unwrap()
	}

	fn order() -> OrderId {
		OrderId::parse("0dde0000-0000-0000-0000-000000000001").unwrap()
	}

	fn since(millis: i64) -> PaymentScope {
		PaymentScope::Made(TimeRange {
			since: Timestamp::from_millis(millis),
			until: Timestamp::from_millis(now() + DAY),
		})
	}

	/// Every payment of `scope`, and how many pages they took.
	async fn every(
		payments: &Payments,
		scope: PaymentScope,
	) -> Result<(Vec<Payment>, usize)> {
		let (mut found, mut page, mut pages) = (Vec::new(), None, 0);
		loop {
			let answer = payments.list(scope.clone(), page).await?;
			found.extend(answer.items);
			pages += 1;
			page = answer.next;
			if page.is_none() {
				return (found, pages).xok();
			}
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_payments() {
		let ids = PaymentMockIds {
			payments: (PAID..=OFFLINE).map(id).collect(),
			paid: id(PAID),
			held: None,
			order: Some((order(), vec![id(TICKETS)])),
			fail_refund: None,
			links: None,
		};
		let mock = MockRaisely::default();
		// fewer than it is asked for, so there is more than a page
		mock.campaign().most = 3;
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				Payments::run(payments, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		transport(&MockRaisely::default())
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let feed = scene.feed("payments").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn reads_each_state() {
		transport(&MockRaisely::default())
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				for (index, status, amount, refunded) in [
					(PAID, PaymentStatus::Paid, 5_000, 0),
					// what the donor added for the fee was paid too
					(TIPPED, PaymentStatus::Paid, 5_250, 0),
					(PART_REFUNDED, PaymentStatus::Paid, 5_000, 2_000),
					(REFUNDED, PaymentStatus::Paid, 5_000, 5_000),
					(PENDING, PaymentStatus::Pending, 5_000, 0),
					(FAILED, PaymentStatus::Failed, 5_000, 0),
					(OFFLINE, PaymentStatus::Paid, 5_000, 0),
				] {
					let read = payments.get(id(index)).await?.unwrap();
					(read.status, read.amount, read.refunded, read.is_test)
						.xpect_eq((
							status,
							aud(amount),
							aud(refunded),
							index != OFFLINE,
						));
					read.buyer.xpect_eq(Buyer {
						contact: None,
						name: Some("Ash Hill".into()),
						email: Some("ash@example.com".into()),
					});
				}
				// a key reads more than its own campaign, and this does not
				payments
					.get(id(ELSEWHERE))
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains(OTHER);
				// nor is an id a way to anything else
				payments
					.get(PaymentId::parse("..?private=false")?)
					.await
					.xpect_err();
				OK
			})
			.await
			.unwrap();
	}

	/// Where a time begins is found in few requests, whatever came before it
	/// and however much came after.
	#[beet::test]
	async fn finds_a_time_among_many() {
		let mock = MockRaisely::default();
		let begun = now() - 10 * DAY;
		for index in 0..700 {
			mock.campaign().donate(begun + index * 60_000);
		}
		transport(&mock)
			.run(&scene(r#"verbs=["payments"]"#), async move |scene| {
				let payments = scene.handle::<Payments>().await?;
				for skipped in [0, 1, 350, 599, 600, 650, 699] {
					let calls = scene.mock.calls().len();
					let from = begun + skipped * 60_000;
					let (found, pages) = every(&payments, since(from)).await?;
					// those it began with are older by days, or later
					let found = found
						.iter()
						.filter(|payment| {
							payment.created.millis() < begun + 700 * 60_000
						})
						.map(|payment| payment.created.millis())
						.collect::<Vec<_>>();
					found.len().xpect_eq(700 - skipped as usize);
					found[0].xpect_eq(from);
					(scene.mock.calls().len() - calls)
						.xpect_less_than(pages + 12);
				}
				// and it ends where the range does
				let range = TimeRange {
					since: Timestamp::from_millis(begun),
					until: Timestamp::from_millis(begun + 150 * 60_000),
				};
				every(&payments, PaymentScope::Made(range))
					.await?
					.0
					.len()
					.xpect_eq(150);
				OK
			})
			.await
			.unwrap();
	}

	/// What changes while pages are read passes no other by.
	#[beet::test]
	async fn loses_none_as_rows_move() {
		let mock = MockRaisely::default();
		let begun = now() - 3 * 60 * 60_000;
		let made = (0..250)
			.map(|index| mock.campaign().donate(begun + index * 1_000))
			.collect::<Vec<_>>();
		let campaign = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let raisely = scene
					.world()
					.with_state::<Query<&RaiselyClient>, _>(|query| {
						query.iter().next().cloned()
					})
					.await
					.unwrap();
				// one told already goes to the end, one untold is removed, and
				// the last told is
				for change in [
					(|campaign| {
						let uuid = MockCampaign::uuid(ELSEWHERE + 5);
						campaign.update(&uuid, json!({ "message": "Changed" }));
					}) as fn(&mut MockCampaign),
					|campaign| {
						let uuid = MockCampaign::uuid(ELSEWHERE + 6);
						campaign.donations.retain(|held| held["uuid"] != uuid);
					},
					|campaign| {
						let uuid = MockCampaign::uuid(ELSEWHERE + 100);
						campaign.donations.retain(|held| held["uuid"] != uuid);
					},
				] {
					campaign.campaign().between = Some(change);
					let mut found = Vec::new();
					let mut page = None;
					loop {
						let answer = raisely
							.donations(
								"list changed donations",
								crate::listing::DonationTime::Updated,
								Some(Timestamp::from_millis(begun)),
								page.as_ref(),
							)
							.await?;
						found.extend(
							answer.items.into_iter().map(|row| row.uuid),
						);
						page = answer.next;
						if page.is_none() {
							break;
						}
					}
					for uuid in &made {
						let is_there = campaign.campaign().find(uuid).is_some();
						(!is_there || found.iter().any(|held| held == uuid))
							.xpect_true();
					}
				}
				// one that does not sort is never taken for one that does
				campaign.campaign().is_sorting = false;
				raisely
					.donations(
						"list changed donations",
						crate::listing::DonationTime::Updated,
						None,
						None,
					)
					.await
					.err()
					.unwrap()
					.to_string()
					.xpect_contains("did not sort");
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockRaisely::default();
		let uuid = mock.campaign().donate(now());
		let donation = mock.campaign().find(&uuid).unwrap().clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let secret = minted(&hook).await?;
				let deliver = |event, donation: &Json, secret: &str| {
					MockRaisely::delivery(event, donation, secret)
				};
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: deliver("donation.succeeded", &donation, &secret),
						old: None,
					})
					.await?;
				let (parts, body) =
					deliver("donation.succeeded", &donation, "another")
						.into_parts();
				let body = body.into_bytes().await?;
				hook.deliver(&parts, &body, Timestamp::now())
					.await?
					.xpect_none();
				OK
			})
			.await
			.unwrap();
	}

	/// An address is tried with a blank delivery, whose secret is in a header.
	#[beet::test]
	async fn answers_the_trial() {
		transport(&MockRaisely::default())
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let secret = minted(&hook).await?;
				for (secret, is_taken) in
					[(secret.as_str(), true), ("no", false), ("", false)]
				{
					let (parts, _) = Request::post("https://us.example.com")
						.with_header_raw(
							"authorization",
							&format!("Bearer {secret}"),
						)
						.into_parts();
					hook.deliver(&parts, &Bytes::new(), Timestamp::now())
						.await?
						.is_some()
						.xpect_eq(is_taken);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// What is both delivered and polled is told once, and what no list holds
	/// is told by its delivery.
	#[beet::test]
	async fn tells_a_delivery_and_its_row_once() {
		let mock = MockRaisely::default();
		let campaign = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let feed = scene.feed("payments").await?;
				feed.pass().await?;
				let hook = scene.hook().await?;
				let secret = minted(&hook).await?;
				let deliver = async |event, donation: &Json| {
					let (parts, body) =
						MockRaisely::delivery(event, donation, &secret)
							.into_parts();
					let body = body.into_bytes().await?;
					hook.deliver(&parts, &body, Timestamp::now()).await
				};
				let read = |uuid: &str| {
					campaign.campaign().find(uuid).unwrap().clone()
				};

				let uuid = campaign.campaign().donate(now());
				deliver("donation.created", &read(&uuid))
					.await?
					.xpect_some();
				feed.pass().await?.landed.xpect_eq(1);
				// another campaign's, and another kind of record's
				deliver(
					"donation.created",
					&read(&MockCampaign::uuid(ELSEWHERE)),
				)
				.await?;
				deliver("subscription.created", &read(&uuid)).await?;
				// one of the organisation's, which is of no one record
				deliver(
					"user.accessTokenExchanged",
					&json!({
						"userUuid": "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
						"exchangeKind": "public_api",
					}),
				)
				.await?
				.xpect_some();
				feed.pass().await?.landed.xpect_eq(1);

				let struck = read(&MockCampaign::uuid(OFFLINE));
				campaign
					.campaign()
					.donations
					.retain(|held| held["uuid"] != struck["uuid"]);
				deliver("donation.deleted", &struck).await?;
				feed.pass().await?.landed.xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// A webhook made here is the only one at its address however often it is
	/// registered, and is of its campaign alone.
	#[beet::test]
	async fn registers_a_webhook() {
		let mock = MockRaisely::default();
		let campaign = mock.clone();
		transport(&mock)
			.run(&scene(r#"watch=["payments"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let url =
					Url::parse("https://us.example.com/changes/hook/raisely")?;
				let other = Url::parse("https://eu.example.com/hook")?;
				for url in [&other, &url, &url] {
					hook.hook
						.register(url.clone(), hook.minted.clone())
						.await?
						.xpect_none();
				}
				let webhooks = campaign.campaign().webhooks.clone();
				webhooks.len().xpect_eq(2);
				webhooks[1]["campaignUuid"].xpect_eq(json!(CAMPAIGN));
				webhooks[1]["secret"].xpect_eq(json!(minted(&hook).await?));
				// a disputed bank debit is told too
				webhooks[1]["events"]
					.as_array()
					.unwrap()
					.contains(&json!("donation.achDisputed"))
					.xpect_true();
				hook.hook.unregister(url).await?;
				let left = campaign.campaign().webhooks.clone();
				left.len().xpect_eq(1);
				left[0]["url"].xpect_eq(json!("https://eu.example.com/hook"));
				OK
			})
			.await
			.unwrap();
	}

	/// One added by hand is proven by the secret it was given.
	#[beet::test]
	async fn takes_a_secret_of_its_own() {
		let mock = MockRaisely::default();
		let uuid = mock.campaign().donate(now());
		let donation = mock.campaign().find(&uuid).unwrap().clone();
		let markup = format!(
			r#"<RaiselyAccount bx:ref="run" name="run" campaign="{CAMPAIGN}"
				secret="raisely" hook_secret="raisely-hook"/>
			<Raisely account=$entity:run watch=["payments"]/>"#
		);
		transport(&mock)
			.with_secret("raisely-hook", "chosen by hand")
			.run(&markup, async move |scene| {
				let hook = scene.hook().await?;
				let minted = minted(&hook).await?;
				for (secret, is_taken) in
					[("chosen by hand", true), (minted.as_str(), false)]
				{
					let (parts, body) = MockRaisely::delivery(
						"donation.created",
						&donation,
						secret,
					)
					.into_parts();
					let body = body.into_bytes().await?;
					hook.deliver(&parts, &body, Timestamp::now())
						.await?
						.is_some()
						.xpect_eq(is_taken);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// A donation whole, without the token that signs its donor in.
	#[beet::test]
	async fn shows_a_donation() {
		let markup = format!(
			"<Router>{}</Router>",
			scene(r#"verbs=["raisely/donation"]"#)
		);
		transport(&MockRaisely::default())
			.run(&markup, async move |scene| {
				let router = scene
					.world()
					.with_state::<Query<Entity, With<Router>>, _>(|routers| {
						routers.iter().next()
					})
					.await
					.unwrap();
				let world = scene.world().clone();
				let ask = async |uuid: String| {
					world
						.entity(router)
						.exchange(Request::get(format!(
							"raisely/donation/{uuid}"
						)))
						.await
						.into_result()
						.await?
						.text()
						.await
				};
				let text = ask(MockCampaign::uuid(TICKETS)).await?;
				text.contains(MockTransport::CREDENTIAL).xpect_false();
				let gift = serde_json::from_str::<RaiselyGift>(&text)?;
				gift.is_anonymous.xpect_true();
				gift.message.xpect_eq(Some("Go Wren!".into()));
				gift.profile
					.unwrap()
					.name
					.xpect_eq(Some("Wren runs".into()));
				gift.private["crm"].xpect_eq(json!("12"));
				(gift.items[0].kind.as_str(), gift.items[0].quantity)
					.xpect_eq(("TICKET", 2));
				gift.items[1].amount.xpect_eq(aud(1_000));

				let text = ask(MockCampaign::uuid(PART_REFUNDED)).await?;
				serde_json::from_str::<RaiselyGift>(&text)?
					.allocations
					.iter()
					.map(|part| (part.amount, part.refunded))
					.collect::<Vec<_>>()
					.xpect_eq(vec![
						(aud(3_000), aud(2_000)),
						(aud(2_000), aud(0)),
					]);

				let text = ask(MockCampaign::uuid(OFFLINE)).await?;
				let gift = serde_json::from_str::<RaiselyGift>(&text)?;
				gift.is_offline.xpect_true();
				gift.received
					.unwrap()
					.millis()
					.xpect_less_than(gift.payment.created.millis());
				ask(MockCampaign::uuid(9_999))
					.await?
					.trim()
					.xpect_eq("null");
				OK
			})
			.await
			.unwrap();
	}

	/// A campaign is named by its uuid, which its donations say, and never by
	/// the path that also finds it.
	#[beet::test]
	async fn checks_a_campaign() {
		for (campaign, is_good) in [(CAMPAIGN, true), ("run-for-a-cure", false)]
		{
			let markup = format!(
				r#"<RaiselyAccount bx:ref="run" name="run"
					campaign="{campaign}" secret="raisely"/>
				<Raisely account=$entity:run verbs=["payments"]/>"#
			);
			transport(&MockRaisely::default())
				.run(&markup, async move |scene| {
					let account = scene
						.world()
						.with_state::<Query<&VendorAccount>, _>(|query| {
							query.iter().next().cloned()
						})
						.await
						.unwrap();
					match (account.check().await, is_good) {
						(Ok(identity), true) => {
							identity.id.xpect_eq(Some(CAMPAIGN.into()));
						}
						(Err(err), false) => {
							err.to_string().xpect_contains(CAMPAIGN);
						}
						_ => panic!("`{campaign}` was not as it should be"),
					}
					OK
				})
				.await
				.unwrap();
		}
	}
}
