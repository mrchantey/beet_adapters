//! [`MockCampaignMonitor`], a client of an account at Campaign Monitor, and the
//! suites run over it.
//!
//! Written from [its reference](https://www.campaignmonitor.com/api/v3-3/),
//! each page cited where it is followed, and the replies of
//! [its own wrapper's tests](https://github.com/campaignmonitor/createsend-ruby/tree/master/test/fixtures).
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const CLIENT: &str = "4a397ccaaa55eb4e6aa1221e1e2d7122";
/// Its lists, the second asking to confirm.
const NEWS: &str = "a58ee1d3039b8bec838e6d1482a8a965";
const EVENTS: &str = "99bc35084a5739127a8ab81eae5bd305";
/// More than fit one page, of those active and of those suppressed.
const MANY: usize = 1_005;
/// More than fit two.
const SENT: usize = 2_005;
const DRAFTS: usize = 6;

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockCampaignMonitor(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// As a list answers one, `ListID` naming it.
	subscribers: Vec<Json>,
	/// In no list, most of them.
	suppressed: Vec<Json>,
	drafts: Vec<Json>,
	scheduled: Vec<Json>,
	/// The newest first.
	sent: Vec<Json>,
	/// The id of each campaign sent, for each time it was.
	sends: Vec<String>,
	/// As a list answers one, `ListID` naming it.
	webhooks: Vec<Json>,
	/// What each address added allowed to be tracked.
	tracking: Vec<(String, String)>,
	/// How many ids have been made.
	made: usize,
}

/// A status and a body.
type MockAnswer = (StatusCode, Option<Json>);

fn ok(body: Json) -> MockAnswer { (StatusCode::OK, Some(body)) }

/// By [errors](https://www.campaignmonitor.com/api/v3-3/getting-started/).
fn refused(status: StatusCode, code: i64, message: &str) -> MockAnswer {
	(status, Some(json!({ "Code": code, "Message": message })))
}

fn not_found() -> MockAnswer {
	refused(
		StatusCode::NOT_FOUND,
		404,
		"We couldn't find the resource you're looking for.",
	)
}

fn invalid(code: i64, message: &str) -> MockAnswer {
	refused(StatusCode::BAD_REQUEST, code, message)
}

/// An id of anything the account has not got is a `401`, by
/// [errors](https://www.campaignmonitor.com/api/v3-3/getting-started/), which
/// gives the number of a client's alone: this one stands in for the rest.
fn unknown_id() -> MockAnswer {
	refused(StatusCode::UNAUTHORIZED, 101, "Invalid ID")
}

/// `time` by the wall clock of the client, which is in Sydney.
fn wall_clock(time: Timestamp) -> String {
	ZonedTime::new(time, TimeZoneId::parse("Australia/Sydney").unwrap())
		.format_local()
		.unwrap()
		.replace('T', " ")
}

fn hours_ago(hours: usize) -> String {
	wall_clock(Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60))
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut this = Self {
			subscribers: default(),
			suppressed: default(),
			drafts: default(),
			scheduled: default(),
			sent: default(),
			sends: default(),
			webhooks: default(),
			tracking: default(),
			made: 0,
		};
		// 1. somebody in each state, the rest active
		for index in 1..=MANY + 4 {
			let state = match index {
				2 => "Unsubscribed",
				3 => "Bounced",
				4 => "Unconfirmed",
				5 => "Deleted",
				_ => "Active",
			};
			let email = format!("Person+{index}@Example.com");
			this.add_subscriber(NEWS, &email, state, hours_ago(index + 1));
		}
		let guest = "Guest@Example.com";
		this.add_subscriber(EVENTS, guest, "Active", hours_ago(9));
		// 2. suppressed, those named being the last there are
		this.suppressed = (1..=MANY)
			.map(|index| (format!("blocked{index}@example.com"), "Suppressed"))
			.chain(
				[
					("bounced@example.com", "Bounced"),
					("left@example.com", "Unsubscribed"),
					("spam@example.com", "Marked as Spam"),
					// resubscribed to the one list, and active in it
					("person+1@example.com", "Unsubscribed"),
				]
				.map(|(email, reason)| (email.to_string(), reason)),
			)
			.enumerate()
			.map(|(index, (email, reason))| {
				json!({
					"SuppressionReason": reason,
					"EmailAddress": email,
					"Date": hours_ago(index),
					"State": "Suppressed",
				})
			})
			.collect();
		// 3. campaigns, the older first where no order is promised
		let unsent = |prefix: &str, index: usize| {
			json!({
				"CampaignID": format!("{prefix}{index}"),
				"Name": format!("{prefix} {index}"),
				"Subject": "News",
				"FromName": "Example Studio",
				"DateCreated": hours_ago(100 - index),
				"Tags": [],
			})
		};
		this.drafts =
			(1..=DRAFTS).map(|index| unsent("draft", index)).collect();
		this.scheduled = (1..=2)
			.map(|index| {
				let mut campaign = unsent("scheduled", index);
				campaign["DateScheduled"] = json!("2036-05-25 10:40:00");
				campaign
			})
			.collect();
		this.sent = (1..=SENT)
			.map(|index| {
				json!({
					"CampaignID": format!("sent{index}"),
					"Name": format!("sent {index}"),
					"Subject": "News",
					"SentDate": hours_ago(index),
					"TotalRecipients": 1_000,
					"Tags": [],
				})
			})
			.collect();
		this
	}
}

impl MockAccount {
	fn id(&mut self, prefix: &str) -> String {
		self.made += 1;
		format!("{prefix}{:06}", self.made)
	}

	fn add_subscriber(
		&mut self,
		list: &str,
		email: &str,
		state: &str,
		date: String,
	) {
		self.subscribers.push(json!({
			"ListID": list,
			"EmailAddress": email,
			"Name": "",
			"ListJoinedDate": date,
			"Date": date,
			"State": state,
			"CustomFields": [],
			"ReadsEmailWith": "",
			"ConsentToTrack": "",
		}));
	}

	fn find(&self, list: &str, email: &str) -> Option<usize> {
		self.subscribers.iter().position(|held| {
			text(held, "ListID") == list
				&& text(held, "EmailAddress").eq_ignore_ascii_case(email)
		})
	}

	fn is_suppressed(&self, email: &str) -> bool {
		self.suppressed
			.iter()
			.any(|held| text(held, "EmailAddress").eq_ignore_ascii_case(email))
	}

	/// By
	/// [paging](https://www.campaignmonitor.com/api/v3-3/lists/#active-subscribers),
	/// `items` being in ascending order.
	fn page(
		mut items: Vec<Json>,
		is_descending: bool,
		params: &RequestParams,
	) -> MockAnswer {
		let number = |name: &str, default: usize| {
			params
				.get(name)
				.map_or(Some(default), |text| text.parse().ok())
		};
		let Some(size @ 10..=1_000) = number("pagesize", 1_000) else {
			return invalid(801, "Invalid PageSize");
		};
		let Some(page @ 1..) = number("page", 1) else {
			return invalid(800, "Invalid Page");
		};
		if is_descending {
			items.reverse();
		}
		let total = items.len();
		let results = items
			.into_iter()
			.skip((page - 1) * size)
			.take(size)
			.collect::<Vec<_>>();
		ok(json!({
			"PageNumber": page,
			"PageSize": size,
			"RecordsOnThisPage": results.len(),
			"TotalNumberOfRecords": total,
			// a list of none has a page of none
			"NumberOfPages": total.div_ceil(size).max(1),
			"Results": results,
		}))
	}

	fn is_descending(params: &RequestParams, default: bool) -> bool {
		params
			.get("orderdirection")
			.map_or(default, |order| order.eq_ignore_ascii_case("desc"))
	}

	/// A list's subscribers in one state.
	fn listing(
		&self,
		list: &str,
		state: &str,
		params: &RequestParams,
	) -> MockAnswer {
		let since = params.get("date").unwrap_or_default();
		let mut held = self
			.subscribers
			.iter()
			.filter(|held| {
				text(held, "ListID") == list && text(held, "State") == state
			})
			.filter(|held| {
				let day = &text(held, "Date")[..10];
				match state {
					_ if since.is_empty() => true,
					// "after the date value specified"
					"Active" => day > since,
					// "on or after the date value specified"
					_ => day >= since,
				}
			})
			.cloned()
			.collect::<Vec<_>>();
		held.sort_by(|left, right| text(left, "Date").cmp(text(right, "Date")));
		Self::page(held, Self::is_descending(params, false), params)
	}

	/// By
	/// [adding a subscriber](https://www.campaignmonitor.com/api/v3-3/subscribers/#adding-a-subscriber).
	fn add(&mut self, list: &str, body: &Json) -> MockAnswer {
		let email = text(body, "EmailAddress").to_string();
		if !email.contains('@') {
			return invalid(1, "Invalid Email Address");
		}
		let tracking = text(body, "ConsentToTrack").to_string();
		if tracking.is_empty() {
			return invalid(214, "Please provide a consent to track value");
		}
		if body["Resubscribe"] != json!(true) {
			let state = self
				.find(list, &email)
				.map(|index| text(&self.subscribers[index], "State"));
			match state {
				None | Some("Active") if self.is_suppressed(&email) => {
					return invalid(204, "In Suppression List");
				}
				Some("Deleted") => return invalid(205, "Is Deleted"),
				Some("Unsubscribed") => {
					return invalid(206, "Is Unsubscribed");
				}
				Some("Bounced") => return invalid(207, "Is Bounced"),
				Some("Unconfirmed") => return invalid(208, "Is Unconfirmed"),
				_ => {}
			}
		}
		if self.find(list, &email).is_none() {
			let state = match list == EVENTS {
				true => "Unconfirmed",
				false => "Active",
			};
			self.add_subscriber(
				list,
				&email,
				state,
				wall_clock(Timestamp::now()),
			);
		}
		// one answer for every list of the client
		if tracking != "Unchanged" {
			for held in self.subscribers.iter_mut().filter(|held| {
				text(held, "EmailAddress").eq_ignore_ascii_case(&email)
			}) {
				held["ConsentToTrack"] = json!(tracking);
			}
		}
		self.tracking.push((email.clone(), tracking));
		(StatusCode::CREATED, Some(json!(email)))
	}

	fn subscribers(
		&mut self,
		method: HttpMethod,
		list: &str,
		action: Option<&str>,
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let not_in_list = || invalid(203, "Subscriber Not In List");
		match (method, action) {
			(HttpMethod::Get, None) => {
				let email = params.get("email").unwrap_or_default();
				let Some(index) = self.find(list, email) else {
					return not_in_list();
				};
				let mut held = self.subscribers[index].clone();
				// told only where asked for
				if params.get("includetrackingpreference") != Some("true")
					&& let Some(held) = held.as_object_mut()
				{
					held.remove("ConsentToTrack");
				}
				ok(held)
			}
			(HttpMethod::Post, None) => self.add(list, &body),
			(HttpMethod::Post, Some("unsubscribe")) => {
				let Some(index) = self.find(list, text(&body, "EmailAddress"))
				else {
					return not_in_list();
				};
				// "the status of an Active Subscriber"
				if text(&self.subscribers[index], "State") == "Active" {
					self.set_state(index, "Unsubscribed");
				}
				(StatusCode::OK, None)
			}
			_ => not_found(),
		}
	}

	fn set_state(&mut self, index: usize, state: &str) {
		let held = &mut self.subscribers[index];
		held["State"] = json!(state);
		held["Date"] = json!(wall_clock(Timestamp::now()));
	}

	/// By [clients](https://www.campaignmonitor.com/api/v3-3/clients/).
	fn clients(&self, path: &[&str], params: &RequestParams) -> MockAnswer {
		match path {
			[] => ok(json!({
				"ApiKey": "639d8cc27198202f5fe6037a8b17a29a59984b86d3289bc9",
				"BasicDetails": {
					"ClientID": CLIENT,
					"CompanyName": "Client One",
					"Country": "Australia",
					"TimeZone": "(GMT+10:00) Canberra, Melbourne, Sydney",
				},
			})),
			["lists"] => ok(json!([
				{ "ListID": NEWS, "Name": "News" },
				{ "ListID": EVENTS, "Name": "Events" },
			])),
			["listsforemail"] => {
				let email = params.get("email").unwrap_or_default();
				let lists = self
					.subscribers
					.iter()
					.filter(|held| {
						text(held, "EmailAddress").eq_ignore_ascii_case(email)
					})
					.map(|held| {
						json!({
							"ListID": held["ListID"],
							"ListName": "News",
							"SubscriberState": held["State"],
							"DateSubscriberAdded": held["ListJoinedDate"],
						})
					})
					.collect();
				ok(lists)
			}
			["suppressionlist"] => {
				let mut held = self.suppressed.clone();
				let field = match params.get("orderfield") {
					Some("date") => "Date",
					_ => "EmailAddress",
				};
				held.sort_by(|left, right| {
					text(left, field).cmp(text(right, field))
				});
				Self::page(held, Self::is_descending(params, false), params)
			}
			["drafts"] => ok(self.drafts.clone().into()),
			["scheduled"] => ok(self.scheduled.clone().into()),
			["campaigns"] => {
				let mut held = self.sent.clone();
				held.reverse();
				Self::page(held, Self::is_descending(params, true), params)
			}
			_ => not_found(),
		}
	}

	/// By [campaigns](https://www.campaignmonitor.com/api/v3-3/campaigns/).
	fn campaigns(&mut self, id: &str, action: &str, body: &Json) -> MockAnswer {
		let position = |held: &[Json]| {
			held.iter()
				.position(|campaign| text(campaign, "CampaignID") == id)
		};
		match action {
			"summary" => match position(&self.sent) {
				Some(index) => ok(json!({
					"Name": self.sent[index]["Name"],
					"Recipients": 1_000,
					"TotalOpened": 345,
					"Clicks": 132,
					"Unsubscribed": 43,
					"Bounced": 15,
					"UniqueOpened": 298,
					"SpamComplaints": 23,
				})),
				None => unknown_id(),
			},
			"listsandsegments"
				if position(&self.drafts).is_none()
					&& position(&self.scheduled).is_none()
					&& position(&self.sent).is_none() =>
			{
				unknown_id()
			}
			"listsandsegments" => ok(json!({
				"Lists": [{ "ListID": NEWS, "Name": "News" }],
				"Segments": [{
					"ListID": EVENTS, "SegmentID": "c3c3", "Title": "Nearby",
				}],
			})),
			"send" => {
				if position(&self.sent).is_some() {
					return invalid(331, "Campaign has already been sent");
				}
				if text(body, "ConfirmationEmail").is_empty() {
					return invalid(338, "Confirm Email Required");
				}
				if text(body, "SendDate") != "Immediately" {
					return invalid(5, "Invalid Date");
				}
				let Some(index) = position(&self.drafts) else {
					return unknown_id();
				};
				let campaign = self.drafts.remove(index);
				self.sent.insert(0, campaign);
				self.sends.push(id.to_string());
				(StatusCode::OK, None)
			}
			_ => not_found(),
		}
	}

	/// By [lists](https://www.campaignmonitor.com/api/v3-3/lists/).
	fn lists(
		&mut self,
		method: HttpMethod,
		list: &str,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match (method, path) {
			(HttpMethod::Get, []) => ok(json!({
				"ConfirmedOptIn": list == EVENTS,
				"Title": match list == EVENTS {
					true => "Events",
					false => "News",
				},
				"UnsubscribePage": "",
				"UnsubscribeSetting": "AllClientLists",
				"ListID": list,
				"ConfirmationSuccessPage": "",
			})),
			(HttpMethod::Get, ["stats"]) => {
				ok(json!({ "TotalActiveSubscribers": 6 }))
			}
			(HttpMethod::Get, ["webhooks"]) => ok(self
				.webhooks
				.iter()
				.filter(|webhook| text(webhook, "ListID") == list)
				.cloned()
				.collect()),
			(HttpMethod::Post, ["webhooks"]) => {
				let id = self.id("webhook");
				let events = body["Events"].as_array().cloned();
				let is_known = events.is_some_and(|events| {
					events.iter().all(|event| {
						["Subscribe", "Deactivate", "Update"]
							.contains(&event.as_str().unwrap_or_default())
					})
				});
				if !is_known {
					return invalid(603, "Invalid Webhook Event");
				}
				self.webhooks.push(json!({
					"ListID": list,
					"WebhookID": id,
					"Events": body["Events"],
					"Url": body["Url"],
					"Status": "Active",
					"PayloadFormat": "Json",
				}));
				(StatusCode::CREATED, Some(json!(id)))
			}
			(HttpMethod::Delete, ["webhooks", id]) => {
				let held = self.webhooks.len();
				self.webhooks
					.retain(|webhook| text(webhook, "WebhookID") != *id);
				match self.webhooks.len() < held {
					true => (StatusCode::OK, None),
					false => unknown_id(),
				}
			}
			(HttpMethod::Get, [state]) => {
				let state = match *state {
					"active" => "Active",
					"unconfirmed" => "Unconfirmed",
					"unsubscribed" => "Unsubscribed",
					"bounced" => "Bounced",
					"deleted" => "Deleted",
					_ => return not_found(),
				};
				self.listing(list, state, params)
			}
			_ => not_found(),
		}
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match path {
			["clients"] => {
				ok(json!([{ "ClientID": CLIENT, "Name": "Client One" }]))
			}
			["clients", CLIENT, path @ ..] => self.clients(path, params),
			["clients", ..] => {
				refused(StatusCode::UNAUTHORIZED, 102, "Invalid ClientID")
			}
			["campaigns", id, action] => self.campaigns(id, action, &body),
			["segments", "c3c3"] => ok(json!({
				"ActiveSubscribers": 3, "RuleGroups": [], "ListID": EVENTS,
				"SegmentID": "c3c3", "Title": "Nearby",
			})),
			["lists", list @ (NEWS | EVENTS), path @ ..] => {
				self.lists(method, list, path, params, body)
			}
			["subscribers", list @ (NEWS | EVENTS), path @ ..] => self
				.subscribers(method, list, path.first().copied(), params, body),
			["lists" | "subscribers" | "segments", ..] => unknown_id(),
			_ => not_found(),
		}
	}
}

impl MockCampaignMonitor {
	fn account(&self) -> MutexGuard<'_, MockAccount> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn response((status, body): MockAnswer) -> Response {
		match body {
			Some(body) => Response::from_status_body(
				status,
				body.to_string(),
				MediaType::Json,
			),
			None => Response::from_status(status),
		}
	}
}

impl VendorMock for MockCampaignMonitor {
	fn install(&self, app: &mut App) { app.add_plugins(CampaignMonitorPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path =
				parts.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
			// "append .json or .xml", the default being XML
			let answer = match path.split_last() {
				Some((last, ["api", "v3.3", before @ ..]))
					if let Some(last) = last.strip_suffix(".json") =>
				{
					let path = [before, &[last]].concat();
					let params = parts.url().params();
					this.account().answer(*parts.method(), &path, params, body)
				}
				_ => not_found(),
			};
			Self::response(answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => {
				refused(StatusCode::UNAUTHORIZED, 100, "Invalid API Key")
			}
			// a key has no scopes
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				refused(StatusCode::FORBIDDEN, 403, "Forbidden")
			}
			MockRefusal::Throttled { wait } => {
				let mut response = Self::response(refused(
					StatusCode::TOO_MANY_REQUESTS,
					429,
					"Rate limit exceeded",
				));
				response
					.parts
					.headers
					.set_raw("X-RateLimit-Reset", &wait.as_secs().to_string());
				return response.xsome();
			}
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => refused(
				StatusCode::INTERNAL_SERVER_ERROR,
				500,
				"Sorry, we've run into a problem.",
			),
			// no quota is documented, and a page is a number, which never
			// lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::response(answer).xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		match event {
			MockEvent::Arrives { .. } => {
				let email = format!("{}@example.com", account.id("newcomer"));
				let now = wall_clock(Timestamp::now());
				account.add_subscriber(NEWS, &email, "Active", now);
			}
			MockEvent::Changes { .. } => account.set_state(0, "Unsubscribed"),
			MockEvent::Vanishes { .. } => account.set_state(0, "Deleted"),
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<CampaignMonitorAccount bx:ref="campaign_monitor" name="studio" secret="campaign_monitor"/>
			<CampaignMonitor account=$entity:campaign_monitor {product}/>"#
		)
	}

	fn audience(id: &str) -> AudienceId { AudienceId::parse(id).unwrap() }
	fn campaign(id: &str) -> CampaignId { CampaignId::parse(id).unwrap() }

	fn evidence() -> ConsentEvidence {
		ConsentEvidence {
			source: "ticked the box".into(),
			agreed: Timestamp::now(),
		}
	}

	async fn client(scene: &MockScene) -> Result<CampaignMonitorClient> {
		scene
			.world()
			.with_state::<Query<&CampaignMonitorClient>, _>(|query| {
				query.iter().next().cloned()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no client"))
	}

	fn withheld<T: core::fmt::Debug>(answer: Result<T>) -> SubscriptionState {
		match answer.unwrap_err().downcast_ref::<NewsletterError>() {
			Some(NewsletterError::Withheld { state }) => state.clone(),
			other => panic!("{other:?} withholds nobody"),
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_newsletters() {
		let mock = MockCampaignMonitor::default();
		let subscriptions = mock
			.account()
			.subscribers
			.iter()
			.filter(|held| text(held, "ListID") == NEWS)
			.map(|held| {
				let state = match text(held, "State") {
					"Unconfirmed" => SubscriptionState::Pending,
					"Unsubscribed" => SubscriptionState::Unsubscribed,
					"Bounced" => SubscriptionState::Undeliverable,
					"Deleted" => SubscriptionState::Removed,
					_ => SubscriptionState::Subscribed,
				};
				(text(held, "EmailAddress").into(), state)
			})
			.collect();
		let named =
			|prefix: &str, index: usize, state: CampaignState| Campaign {
				id: campaign(&format!("{prefix}{index}")),
				name: format!("{prefix} {index}").into(),
				state,
			};
		let campaigns = (1..=2)
			.rev()
			.map(|index| named("scheduled", index, CampaignState::Scheduled))
			.chain(
				(1..=DRAFTS)
					.rev()
					.map(|index| named("draft", index, CampaignState::Draft)),
			)
			.chain(
				(1..=SENT)
					.map(|index| named("sent", index, CampaignState::Sent)),
			)
			.collect();
		let ids = NewsletterMockIds {
			audiences: vec![audience(NEWS), audience(EVENTS)],
			audience: audience(NEWS),
			confirmed: Some(audience(EVENTS)),
			missing: audience("00000000000000000000000000000000"),
			subscriptions,
			campaigns,
			report: Some((campaign("sent7"), CampaignReport {
				recipients: 1_000,
				unique_opens: 298,
				clicks: 132,
				unsubscribed: 43,
				bounced: 15,
			})),
		};
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				NewsletterClient::run(news, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		let mock = MockCampaignMonitor::default();
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"watch=["subscriptions"]"#), async move |scene| {
				let feed = scene.feed("subscriptions").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await?;
				// somebody who leaves is a change like any other
				let before = feed.state().await?.landed;
				account.happen(MockEvent::Changes {
					resource: "subscriptions".into(),
				});
				feed.pass().await?.landed.xpect_eq(before + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// Somebody no list holds is kept out by the client's own list, however far
	/// down it, and one active in a list is not.
	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_out_the_suppressed() {
		MockTransport::new(MockCampaignMonitor::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				for (email, state) in [
					("Spam@example.com", SubscriptionState::Suppressed),
					("blocked1@example.com", SubscriptionState::Suppressed),
					("bounced@example.com", SubscriptionState::Undeliverable),
					("left@example.com", SubscriptionState::Unsubscribed),
				] {
					let held =
						news.subscription(audience(NEWS), email.into()).await?;
					held.state.xpect_eq(state.clone());
					held.changed.xpect_some();
					withheld(
						news.subscribe(audience(NEWS), email, evidence()).await,
					)
					.xpect_eq(state);
				}
				news.subscription(
					audience(NEWS),
					"person+1@example.com".into(),
				)
				.await?
				.state
				.xpect_eq(SubscriptionState::Subscribed);
				OK
			})
			.await
			.unwrap();
	}

	/// Who left between the read and the write is refused by the vendor.
	#[beet::test]
	async fn reads_a_refusal_to_add() {
		MockTransport::new(MockCampaignMonitor::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let client = client(&scene).await?;
				let add = |email: &str| {
					client.add_subscriber(
						audience(NEWS),
						email.into(),
						evidence(),
					)
				};
				for (email, state) in [
					("person+2@example.com", SubscriptionState::Unsubscribed),
					("person+3@example.com", SubscriptionState::Undeliverable),
					("person+5@example.com", SubscriptionState::Removed),
					("spam@example.com", SubscriptionState::Suppressed),
				] {
					withheld(add(email).await).xpect_eq(state);
				}
				// one asked to confirm already
				add("person+4@example.com").await
			})
			.await
			.unwrap();
	}

	/// Agreeing to mail is not agreeing to be tracked, and what somebody said
	/// of it before is left as it was.
	#[beet::test]
	async fn claims_no_consent_to_track() {
		let mock = MockCampaignMonitor::default();
		{
			// one the client holds an answer of, and one it holds none of
			let mut account = mock.account();
			let index = account.find(EVENTS, "guest@example.com").unwrap();
			account.subscribers[index]["ConsentToTrack"] = json!("Yes");
			account.add_subscriber(
				EVENTS,
				"quiet@example.com",
				"Active",
				hours_ago(9),
			);
		}
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				for email in [
					"wren@example.com",
					"guest@example.com",
					"quiet@example.com",
				] {
					news.subscribe(audience(NEWS), email, evidence()).await?;
				}
				account.account().tracking.clone().xpect_eq(vec![
					("wren@example.com".to_string(), "No".to_string()),
					("guest@example.com".to_string(), "Unchanged".to_string()),
					("quiet@example.com".to_string(), "No".to_string()),
				]);
				OK
			})
			.await
			.unwrap();
	}

	/// Unsubscribing is documented of the active alone, so one still to confirm
	/// is never said to be out while they are not.
	#[beet::test]
	async fn says_who_it_could_not_unsubscribe() {
		MockTransport::new(MockCampaignMonitor::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				news.unsubscribe(audience(NEWS), "person+4@example.com".into())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("asked to confirm");
				OK
			})
			.await
			.unwrap();
	}

	/// A campaign is sent once, however its replies are lost.
	#[beet::test(timeout_ms = 60_000)]
	async fn sends_a_campaign_once() {
		let mock = MockCampaignMonitor::default();
		// one for each time it is asked
		mock.account().drafts = (0..40)
			.map(|act| {
				json!({
					"CampaignID": format!("act{act}"),
					"Name": format!("Act {act}"),
					"DateCreated": hours_ago(act),
				})
			})
			.collect();
		let account = mock.clone();
		let scene = scene(r#"verbs=["campaign_monitor/send-campaign"]"#);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let client = client(&scene).await?;
				let act = |act: usize| campaign(&format!("act{act}"));
				ContractChecks::new(&scene.mock)
					.act(
						"send campaign",
						false,
						|number, _| {
							let client = client.clone();
							Box::pin(async move {
								client
									.send_campaign(
										&act(number),
										"desk@example.com",
									)
									.await
							})
						},
						|number| {
							let sends = account.account().sends.clone();
							Box::pin(async move {
								sends
									.iter()
									.filter(|id| *id == act(number).as_str())
									.count()
									.xok()
							})
						},
					)
					.await?;
				// one not a draft is answered as it is
				for (id, state) in [
					("sent7", CampaignState::Sent),
					("scheduled1", CampaignState::Scheduled),
				] {
					client
						.send_campaign(&campaign(id), "desk@example.com")
						.await?
						.state
						.xpect_eq(state);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever is asked sees which campaign, to how many of whom.
	#[beet::test]
	async fn shows_what_it_would_send() {
		let scene = scene(r#"verbs=["campaign_monitor/send-campaign"]"#);
		MockTransport::new(MockCampaignMonitor::default())
			.run(&scene, async move |scene| {
				let tag = scene
					.world()
					.with_state::<Query<Entity, With<CampaignMonitorClient>>, _>(
						|query| query.iter().next(),
					)
					.await
					.unwrap();
				scene
					.world()
					.entity(tag)
					.call_detached(
						CampaignMonitorSendCampaign::describe.into_action(),
						Request::post("send?campaign=draft2"),
					)
					.await?
					.xpect_eq(
						"`draft 2`, to at most 9 people of `News`, `Nearby`",
					);
				OK
			})
			.await
			.unwrap();
	}

	/// Each list has one webhook however often it is asked, and only those at
	/// the address given are ended.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockCampaignMonitor::default();
		mock.account().webhooks.push(json!({
			"ListID": NEWS, "WebhookID": "another", "Events": ["Subscribe"],
			"Url": "https://another.example.com/changes/hook/campaign_monitor",
			"Status": "Active", "PayloadFormat": "Xml",
		}));
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"watch=["subscriptions"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let url = Url::parse(
					"https://example.com/changes/hook/campaign_monitor",
				)?;
				for _ in 0..2 {
					hook.hook
						.register(url.clone(), hook.minted.clone())
						.await?;
				}
				account.account().webhooks.len().xpect_eq(3);
				// as [the guide](https://www.campaignmonitor.com/api/v3-3/webhooks/) has it
				let good = Request::post(url.to_string()).with_body(
					json!({
						"Events": [{
							"CustomFields": [],
							"Date": "2010-12-14 11:32:00",
							"EmailAddress": "newcomer@example.com",
							"Name": "Test Subscriber",
							"SignupIPAddress": "53.78.123.243",
							"Type": "Subscribe",
						}],
						"ListID": NEWS,
					})
					.to_string(),
				);
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries { good, old: None })
					.await?;
				hook.hook.unregister(url).await?;
				let left = account.account().webhooks.clone();
				left.len().xpect_eq(1);
				text(&left[0], "WebhookID").xpect_eq("another");
				OK
			})
			.await
			.unwrap();
	}
}
