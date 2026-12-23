//! [`MockMailchimp`], an account at Mailchimp, and the suites run over it.
//!
//! Written from Mailchimp's
//! [OpenAPI schema](https://api.mailchimp.com/schema/openapi/OpenAPI.json?expand),
//! named below as the schema, and the pages of its
//! [documentation](https://mailchimp.com/developer/marketing/api-concepts/api-structure/)
//! cited where each is followed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// Its audiences, the second asking to confirm.
const NEWS: &str = "a6b5da1054";
const EVENTS: &str = "57afe96172";
/// How many of each make three pages of a hundred.
const MANY: usize = 205;
/// How many of the campaigns are drafts, the newest of them.
const DRAFTS: usize = 60;
const FIRST_SENT: &str = "c0061";

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockMailchimp(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// As the schema has one, `list_id` naming its audience.
	members: Vec<Json>,
	/// The newest first.
	campaigns: Vec<Json>,
	/// The id of each campaign sent, for each time it was.
	sent: Vec<String>,
	webhooks: Vec<Json>,
	/// How many ids have been made.
	made: usize,
}

/// A status and a body.
type MockAnswer = (StatusCode, Option<Json>);

/// A time as the schema's examples write one, in whole seconds.
fn wire_time(time: Timestamp) -> String {
	time.format_iso8601_secs().replace('Z', "+00:00")
}

fn hours_ago(hours: usize) -> String {
	wire_time(Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60))
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

/// By [errors](https://mailchimp.com/developer/marketing/api-concepts/errors/).
fn problem(status: StatusCode, title: &str, detail: &str) -> MockAnswer {
	let problem = json!({
		"type": "/marketing/api-concepts/errors",
		"title": title,
		"status": status.as_u16(),
		"detail": detail,
		"instance": "3b4dcb40-0b6b-4820-bfaa-41267b3826ea",
	});
	(status, Some(problem))
}

fn not_found() -> MockAnswer {
	problem(
		StatusCode::NOT_FOUND,
		"Resource Not Found",
		"The requested resource could not be found.",
	)
}

fn refused(detail: &str) -> MockAnswer {
	problem(StatusCode::BAD_REQUEST, "Bad Request", detail)
}

/// `value` with the fields a request asked for and no other, by
/// [partial responses](https://mailchimp.com/developer/marketing/api-concepts/methods-and-parameters/).
fn only(value: &Json, fields: &[&str]) -> Json {
	if fields.contains(&"") {
		return value.clone();
	}
	match value {
		Json::Array(items) => {
			items.iter().map(|item| only(item, fields)).collect()
		}
		Json::Object(object) => object
			.iter()
			.filter_map(|(key, value)| {
				let beneath = fields
					.iter()
					.filter_map(|field| {
						let (first, rest) =
							field.split_once('.').unwrap_or((field, ""));
						(first == key).then_some(rest)
					})
					.collect::<Vec<_>>();
				(!beneath.is_empty())
					.then(|| (key.clone(), only(value, &beneath)))
			})
			.collect(),
		other => other.clone(),
	}
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut this = Self {
			members: default(),
			campaigns: default(),
			sent: default(),
			webhooks: default(),
			made: 0,
		};
		// 1. somebody in each status, the rest subscribed, and one archived
		for index in 1..=MANY + 1 {
			let status = match index {
				2 => "unsubscribed",
				3 => "cleaned",
				4 => "pending",
				5 => "transactional",
				index if index > MANY => "archived",
				_ => "subscribed",
			};
			let email = format!("Person{index}@Example.com");
			this.add_member(NEWS, &email, status, hours_ago(index));
		}
		this.add_member(
			EVENTS,
			"guest@example.com",
			"subscribed",
			hours_ago(9),
		);
		// 2. drafts, then those sent
		this.campaigns = (1..=MANY)
			.map(|index| {
				let is_draft = index <= DRAFTS;
				json!({
					"id": format!("c{index:04}"),
					"create_time": hours_ago(index),
					"status": match is_draft {
						true => "save",
						false => "sent",
					},
					"settings": match index % 2 {
						0 => json!({ "title": format!("Issue {index}"), "subject_line": "News" }),
						_ => json!({ "title": "", "subject_line": format!("News {index}") }),
					},
					"recipients": {
						"list_id": NEWS,
						"list_name": "News",
						"recipient_count": 201,
					},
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

	fn add_member(
		&mut self,
		list: &str,
		email: &str,
		status: &str,
		changed: String,
	) -> Json {
		// every field the audience defines, one with nothing in it as no text
		let fields = Self::merge_fields(list)
			.into_iter()
			.map(|(tag, _)| (tag.to_string(), json!("")))
			.collect::<serde_json::Map<_, _>>();
		let member = json!({
			// a hash of the address, which nothing here reads
			"id": self.id("hash"),
			"contact_id": self.id("contact"),
			"email_address": email,
			"status": status,
			"merge_fields": fields,
			"timestamp_signup": "",
			"last_changed": changed,
			"list_id": list,
		});
		self.members.push(member.clone());
		member
	}

	fn lists() -> Json {
		json!([
			{ "id": NEWS, "name": "News", "double_optin": false },
			{ "id": EVENTS, "name": "Events", "double_optin": true },
		])
	}

	/// The first four being those
	/// [a new audience has](https://mailchimp.com/developer/marketing/docs/merge-fields/).
	fn merge_fields(list: &str) -> Vec<(&'static str, &'static str)> {
		let mut fields = vec![
			("FNAME", "text"),
			("LNAME", "text"),
			("ADDRESS", "address"),
			("PHONE", "phone"),
		];
		if list == NEWS {
			fields.extend([("VISITS", "number"), ("DESK", "text")]);
		}
		fields
	}

	/// By `{subscriber_hash}`, which takes a hash, an address or a contact's
	/// id.
	fn find(&self, list: &str, key: &str) -> Option<usize> {
		self.members.iter().position(|member| {
			text(member, "list_id") == list
				&& (text(member, "id") == key
					|| text(member, "contact_id") == key
					|| text(member, "email_address").eq_ignore_ascii_case(key))
		})
	}

	/// The page of `items` a request asks for, ten where it does not say.
	fn page(key: &str, items: Vec<Json>, params: &RequestParams) -> Json {
		let number = |name: &str| {
			params.get(name).and_then(|text| text.parse::<usize>().ok())
		};
		let count = number("count").unwrap_or(10).min(1_000);
		let offset = number("offset").unwrap_or_default();
		json!({
			"total_items": items.len(),
			key: items.into_iter().skip(offset).take(count).collect::<Vec<_>>(),
		})
	}

	fn list_members(&self, list: &str, params: &RequestParams) -> MockAnswer {
		let time = |text: &str| Timestamp::parse_rfc3339(text).unwrap();
		// "after the set timeframe"
		let since = params.get("since_last_changed").map(time);
		let mut members = self
			.members
			.iter()
			.filter(|member| text(member, "list_id") == list)
			.filter(|member| {
				since.is_none_or(|since| {
					time(text(member, "last_changed")) > since
				})
			})
			.cloned()
			.collect::<Vec<_>>();
		if params.get("sort_field") == Some("last_changed") {
			members.sort_by_key(|member| time(text(member, "last_changed")));
			if params.get("sort_dir") == Some("DESC") {
				members.reverse();
			}
		}
		(StatusCode::OK, Some(Self::page("members", members, params)))
	}

	/// Write what a body says over the member at `index`.
	fn write_member(&mut self, index: usize, body: &Json) -> MockAnswer {
		let list = text(&self.members[index], "list_id").to_string();
		let defined = Self::merge_fields(&list);
		let member = &mut self.members[index];
		for key in ["email_address", "status", "timestamp_signup"] {
			if let Some(value) = body.get(key) {
				member[key] = value.clone();
			}
		}
		let fields = body["merge_fields"].as_object().cloned();
		for (tag, value) in fields.unwrap_or_default() {
			// one it does not define has nowhere to be kept
			let Some((_, kind)) = defined.iter().find(|(held, _)| *held == tag)
			else {
				continue;
			};
			member["merge_fields"][&tag] = match (kind, value.as_str()) {
				(&"text", Some(text)) => {
					json!(text.chars().take(255).collect::<String>())
				}
				_ => value,
			};
		}
		member["last_changed"] = json!(wire_time(Timestamp::now()));
		(StatusCode::OK, Some(member.clone()))
	}

	fn is_status(body: &Json) -> bool {
		[
			"subscribed",
			"unsubscribed",
			"cleaned",
			"pending",
			"transactional",
		]
		.contains(&text(body, "status"))
	}

	/// By
	/// [members](https://mailchimp.com/developer/marketing/api/list-members/).
	fn members(
		&mut self,
		method: HttpMethod,
		list: &str,
		key: Option<&str>,
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match (method, key) {
			(HttpMethod::Get, None) => self.list_members(list, params),
			(HttpMethod::Post, None) => {
				let email = text(&body, "email_address").to_string();
				if email.is_empty() || !Self::is_status(&body) {
					return refused("email_address and status are required");
				}
				if self.find(list, &email).is_some() {
					return problem(
						StatusCode::BAD_REQUEST,
						"Member Exists",
						"This contact is already a list member.",
					);
				}
				self.add_member(list, &email, "", String::new());
				self.write_member(self.members.len() - 1, &body)
			}
			(method, Some(key)) => {
				let Some(index) = self.find(list, key) else {
					return not_found();
				};
				if method == HttpMethod::Get {
					return (StatusCode::OK, Some(self.members[index].clone()));
				}
				let is_taken = body["email_address"]
					.as_str()
					.and_then(|email| self.find(list, email))
					.is_some_and(|held| held != index);
				if is_taken {
					return refused("another contact has this address");
				}
				if body.get("status").is_some() && !Self::is_status(&body) {
					return refused("status is none of those allowed");
				}
				self.write_member(index, &body)
			}
			_ => not_found(),
		}
	}

	/// By
	/// [webhooks](https://mailchimp.com/developer/marketing/api/list-webhooks/).
	fn webhooks(
		&mut self,
		method: HttpMethod,
		list: &str,
		key: Option<&str>,
		body: Json,
	) -> MockAnswer {
		match (method, key) {
			(HttpMethod::Get, None) => {
				let held = self
					.webhooks
					.iter()
					.filter(|webhook| text(webhook, "list_id") == list)
					.map(|webhook| {
						let mut webhook = webhook.clone();
						// "returned exactly once at creation"
						webhook
							.as_object_mut()
							.unwrap()
							.remove("signing_secret");
						webhook
					})
					.collect::<Vec<_>>();
				(StatusCode::OK, Some(json!({ "webhooks": held })))
			}
			(HttpMethod::Post, None) => {
				let mut webhook = body;
				webhook["list_id"] = json!(list);
				webhook["id"] = json!(self.id("webhook"));
				webhook["signing_enabled"] = json!(true);
				webhook["signing_secret"] = json!(self.id("signing"));
				self.webhooks.push(webhook.clone());
				(StatusCode::OK, Some(webhook))
			}
			(HttpMethod::Delete, Some(id)) => {
				let before = self.webhooks.len();
				self.webhooks.retain(|webhook| {
					text(webhook, "list_id") != list
						|| text(webhook, "id") != id
				});
				match self.webhooks.len() < before {
					true => (StatusCode::NO_CONTENT, None),
					false => not_found(),
				}
			}
			_ => not_found(),
		}
	}

	/// By [campaigns](https://mailchimp.com/developer/marketing/api/campaigns/).
	fn campaigns(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
	) -> MockAnswer {
		let [id, action @ ..] = path else {
			let mut held = self.campaigns.clone();
			// oldest first unless asked
			if params.get("sort_dir") != Some("DESC") {
				held.reverse();
			}
			return (
				StatusCode::OK,
				Some(Self::page("campaigns", held, params)),
			);
		};
		let Some(campaign) = self
			.campaigns
			.iter_mut()
			.find(|campaign| text(campaign, "id") == *id)
		else {
			return not_found();
		};
		match (method, action) {
			(HttpMethod::Get, []) => (StatusCode::OK, Some(campaign.clone())),
			(HttpMethod::Post, ["actions", "send"]) => {
				if text(campaign, "status") != "save" {
					return problem(
						StatusCode::BAD_REQUEST,
						"Invalid Action",
						"The action requested was not valid for this resource.",
					);
				}
				campaign["status"] = json!("sending");
				self.sent.push(id.to_string());
				(StatusCode::NO_CONTENT, None)
			}
			_ => not_found(),
		}
	}

	/// By [reports](https://mailchimp.com/developer/marketing/api/reports/),
	/// the numbers from the schema's example.
	fn report(&self, id: &str) -> MockAnswer {
		let is_sent = self.campaigns.iter().any(|campaign| {
			text(campaign, "id") == id && text(campaign, "status") == "sent"
		});
		if !is_sent {
			return not_found();
		}
		let report = json!({
			"id": id,
			"emails_sent": 200,
			"unsubscribed": 2,
			"bounces": { "hard_bounces": 1, "soft_bounces": 2, "syntax_errors": 3 },
			"opens": { "opens_total": 186, "unique_opens": 100 },
			"clicks": { "clicks_total": 42, "unique_clicks": 40 },
		});
		(StatusCode::OK, Some(report))
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		match path {
			// by [the root](https://mailchimp.com/developer/marketing/api/root/)
			[] => {
				let root = json!({
					"account_id": "8d3a3db4d97663a9074efcc16",
					"account_name": "Example Studio",
					"role": "owner",
				});
				(StatusCode::OK, Some(root))
			}
			["campaigns", path @ ..] => self.campaigns(method, path, params),
			["reports", id] => self.report(id),
			["lists"] => {
				let lists = Self::lists().as_array().unwrap().clone();
				(StatusCode::OK, Some(Self::page("lists", lists, params)))
			}
			["lists", list, path @ ..] => {
				let Some(held) = Self::lists()
					.as_array()
					.unwrap()
					.iter()
					.find(|held| text(held, "id") == *list)
					.cloned()
				else {
					return not_found();
				};
				let key = path.get(1).copied();
				match path.first() {
					None => (StatusCode::OK, Some(held)),
					Some(&"members") => {
						self.members(method, list, key, params, body)
					}
					Some(&"webhooks") => self.webhooks(method, list, key, body),
					Some(&"merge-fields") => {
						let fields = Self::merge_fields(list)
							.into_iter()
							.map(
								|(tag, kind)| json!({ "tag": tag, "type": kind }),
							)
							.collect();
						let page = Self::page("merge_fields", fields, params);
						(StatusCode::OK, Some(page))
					}
					_ => not_found(),
				}
			}
			_ => not_found(),
		}
	}
}

impl MockMailchimp {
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

impl VendorMock for MockMailchimp {
	fn install(&self, app: &mut App) { app.add_plugins(MailchimpPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = match body.into_bytes().await? {
				body if body.is_empty() => Json::Null,
				body => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				// the version
				.skip(1)
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let params = parts.url().params();
			let (status, body) =
				this.account().answer(*parts.method(), &path, params, body);
			let body = match (status, params.get("fields"), body) {
				(StatusCode::OK, Some(fields), Some(body)) => {
					only(&body, &fields.split(',').collect::<Vec<_>>()).xsome()
				}
				(_, _, body) => body,
			};
			Self::response((status, body)).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => problem(
				StatusCode::UNAUTHORIZED,
				"API Key Invalid",
				"Your API key may be invalid, or you've attempted to access \
				 the wrong datacenter.",
			),
			// a key has no scopes, and its user may have no access
			MockRefusal::RefusedScope | MockRefusal::Forbidden => problem(
				StatusCode::FORBIDDEN,
				"Forbidden",
				"You don't have permission to access the requested resource.",
			),
			// it says no time to wait
			MockRefusal::Throttled { .. } => problem(
				StatusCode::TOO_MANY_REQUESTS,
				"TooManyRequests",
				"You have exceeded the limit of 10 simultaneous connections.",
			),
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => problem(
				StatusCode::INTERNAL_SERVER_ERROR,
				"InternalServerError",
				"A deep internal error has occurred during the processing of \
				 your request.",
			),
			// no quota is documented, and a page is a number, which never
			// lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::response(answer).xsome()
	}

	/// A resource of either feed is a member.
	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		let now = wire_time(Timestamp::now());
		match event {
			MockEvent::Arrives { .. } => {
				let email = format!("{}@example.com", account.id("newcomer"));
				account.add_member(NEWS, &email, "subscribed", now);
			}
			MockEvent::Changes { .. } => {
				account.members[0]["last_changed"] = json!(now);
			}
			MockEvent::Vanishes { .. } => {
				account.members[1]["status"] = json!("archived");
				account.members[1]["last_changed"] = json!(now);
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<MailchimpAccount bx:ref="mailchimp" name="studio" secret="mailchimp"/>
			<Mailchimp account=$entity:mailchimp {product}/>"#
		)
	}

	fn audience(id: &str) -> AudienceId { AudienceId::parse(id).unwrap() }

	/// Everyone the first audience starts with.
	fn subscriptions(
		mock: &MockMailchimp,
	) -> Vec<(SmolStr, SubscriptionState)> {
		mock.account()
			.members
			.iter()
			.filter(|member| text(member, "list_id") == NEWS)
			.map(|member| {
				let state = match text(member, "status") {
					"unsubscribed" => SubscriptionState::Unsubscribed,
					"cleaned" => SubscriptionState::Undeliverable,
					"pending" => SubscriptionState::Pending,
					"transactional" => SubscriptionState::NotSubscribed,
					"archived" => SubscriptionState::Removed,
					_ => SubscriptionState::Subscribed,
				};
				(text(member, "email_address").into(), state)
			})
			.collect()
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_newsletters() {
		let mock = MockMailchimp::default();
		let campaigns = (1..=MANY)
			.map(|index| Campaign {
				id: CampaignId::parse(&format!("c{index:04}")).unwrap(),
				name: match index % 2 {
					0 => format!("Issue {index}"),
					_ => format!("News {index}"),
				}
				.into(),
				state: match index <= DRAFTS {
					true => CampaignState::Draft,
					false => CampaignState::Sent,
				},
			})
			.collect();
		let ids = NewsletterMockIds {
			audiences: vec![audience(NEWS), audience(EVENTS)],
			audience: audience(NEWS),
			confirmed: Some(audience(EVENTS)),
			missing: audience("0000000000"),
			subscriptions: subscriptions(&mock),
			campaigns,
			report: Some((
				CampaignId::parse(FIRST_SENT).unwrap(),
				CampaignReport {
					recipients: 200,
					unique_opens: 100,
					clicks: 42,
					unsubscribed: 2,
					bounced: 6,
				},
			)),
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
	async fn keeps_contacts() {
		let mock = MockMailchimp::default();
		let mut contacts = mock
			.account()
			.members
			.iter()
			.filter(|member| text(member, "list_id") == NEWS)
			.map(|member| ContactId::parse(text(member, "contact_id")).unwrap())
			.collect::<Vec<_>>();
		let ids = ContactMockIds {
			archived: contacts.pop(),
			contact: contacts[0].clone(),
			contacts,
			email: "Person1@Example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("+61 2 5550 1234".into()),
				custom_fields: [
					("DESK".into(), Value::from("by the window")),
					("VISITS".into(), Value::parse_json("3").unwrap()),
				]
				.into(),
				..default()
			},
		};
		let scene = scene(r#"audience="News" verbs=["contacts"]"#);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// Of one audience, and of every one.
	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for (resource, audience) in [
			("subscriptions", r#"audience="a6b5da1054""#),
			("subscriptions", ""),
			("contacts", r#"audience="News""#),
		] {
			let scene = scene(&format!(r#"{audience} watch=["{resource}"]"#));
			MockTransport::new(MockMailchimp::default())
				.run(&scene, async move |scene| {
					let feed = scene.feed(resource).await?;
					ChangeChecks::new(&scene.mock).feed(&feed).await
				})
				.await
				.unwrap();
		}
	}

	/// A contact who agreed to no mail is subscribed as they are, and nobody
	/// who left is, though asked for past the contract.
	#[beet::test]
	async fn subscribes_a_contact() {
		MockTransport::new(MockMailchimp::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				let evidence = || ConsentEvidence {
					source: "ticked the box".into(),
					agreed: Timestamp::now(),
				};
				news.subscribe(
					audience(NEWS),
					"person5@example.com",
					evidence(),
				)
				.await?
				.xpect_eq(SubscribeOutcome::Accepted);
				news.subscription(audience(NEWS), "person5@example.com".into())
					.await?
					.state
					.xpect_eq(SubscriptionState::Subscribed);
				// who left between the read and the write
				let client = client(&scene).await?;
				client
					.add_subscriber(
						audience(NEWS),
						"person2@example.com".into(),
						evidence(),
					)
					.await
					.unwrap_err()
					.downcast_ref::<NewsletterError>()
					.cloned()
					.xpect_eq(Some(NewsletterError::Withheld {
						state: SubscriptionState::Unsubscribed,
					}));
				// a contact's id is no address
				news.subscription(audience(NEWS), "contact000002".into())
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no email address");
				OK
			})
			.await
			.unwrap();
	}

	async fn client(scene: &MockScene) -> Result<MailchimpClient> {
		scene
			.world()
			.with_state::<Query<&MailchimpClient>, _>(|query| {
				query.iter().next().cloned()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no client"))
	}

	/// What Mailchimp would drop or cut unsaid is refused, and nothing written.
	#[beet::test]
	async fn refuses_what_is_not_kept() {
		let scene = scene(r#"audience="News" verbs=["contacts"]"#);
		MockTransport::new(MockMailchimp::default())
			.run(&scene, async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let details = |tag: &str, value: String| ContactDetails {
					email: Some("wren@example.com".into()),
					custom_fields: [(tag.into(), Value::from(value))].into(),
					..default()
				};
				for (details, said) in [
					(details("NOWHERE", "x".into()), "no merge field"),
					(details("FNAME", "x".into()), "own field"),
					(details("DESK", "x".repeat(256)), "255 bytes"),
				] {
					contacts
						.create(details, CallToken::mint())
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(said);
				}
				contacts
					.find_by_email("wren@example.com".into())
					.await?
					.len()
					.xpect_eq(0);
				// an address held by another
				let taken = Some(ContactError::Taken {
					field: "email".into(),
				});
				let details = ContactDetails {
					email: Some("person1@example.com".into()),
					..default()
				};
				contacts
					.create(details, CallToken::mint())
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.cloned()
					.xpect_eq(taken.clone());
				let held = contacts
					.find_by_email("person6@example.com".into())
					.await?
					.remove(0);
				contacts
					.update(held.id, ContactUpdate {
						email: FieldUpdate::Set("person1@example.com".into()),
						..default()
					})
					.await
					.unwrap_err()
					.downcast_ref::<ContactError>()
					.cloned()
					.xpect_eq(taken);
				OK
			})
			.await
			.unwrap();
	}

	/// A campaign is sent once, however its replies are lost.
	#[beet::test(timeout_ms = 60_000)]
	async fn sends_a_campaign_once() {
		let mock = MockMailchimp::default();
		let account = mock.clone();
		let scene = scene(r#"verbs=["mailchimp/send-campaign"]"#);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let client = client(&scene).await?;
				let campaign = |act: usize| {
					CampaignId::parse(&format!("c{:04}", act + 1)).unwrap()
				};
				let checks = ContractChecks::new(&scene.mock);
				checks
					.act(
						"send campaign",
						false,
						|act, _| {
							let client = client.clone();
							Box::pin(async move {
								client.send_campaign(&campaign(act)).await
							})
						},
						|act| {
							let sent = account.account().sent.clone();
							Box::pin(async move {
								sent.iter()
									.filter(|id| *id == campaign(act).as_str())
									.count()
									.xok()
							})
						},
					)
					.await?;
				// one sent long ago is answered as it is
				let sent = client
					.send_campaign(&CampaignId::parse(FIRST_SENT)?)
					.await?;
				sent.state.xpect_eq(CampaignState::Sent);
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever is asked sees which campaign, to how many of whom.
	#[beet::test]
	async fn shows_what_it_would_send() {
		let scene = scene(r#"verbs=["mailchimp/send-campaign"]"#);
		MockTransport::new(MockMailchimp::default())
			.run(&scene, async move |scene| {
				let tag = scene
					.world()
					.with_state::<Query<Entity, With<MailchimpClient>>, _>(
						|query| query.iter().next(),
					)
					.await
					.unwrap();
				scene
					.world()
					.entity(tag)
					.call_detached(
						MailchimpSendCampaign::describe.into_action(),
						Request::post("send?campaign=c0002"),
					)
					.await?
					.xpect_eq(
						"`Issue 2`, to 201 people of the audience `News`",
					);
				OK
			})
			.await
			.unwrap();
	}

	/// A delivery by the schema's example, signed as
	/// [its guide](https://mailchimp.com/developer/marketing/guides/sync-audience-data-webhooks/)
	/// has it.
	fn delivery(mock: &MockMailchimp, list: &str, secs: i64) -> Request {
		let key = mock
			.account()
			.webhooks
			.iter()
			.rfind(|webhook| text(webhook, "list_id") == list)
			.map(|webhook| text(webhook, "signing_secret").to_string())
			.unwrap();
		let body = format!(
			"type=subscribe&fired_at=2009-03-26+21%3A35%3A57\
			 &data%5Bid%5D=8a25ff1d98&data%5Blist_id%5D={list}\
			 &data%5Bemail%5D=api%40mailchimp.com"
		);
		let mac = HmacSha256::sign(
			key.as_bytes(),
			format!("{secs}.{body}").as_bytes(),
		);
		let signature = format!("t={secs},v1={}", digest_ext::to_hex(&mac));
		Request::post("https://example.com/changes/hook/mailchimp")
			.with_header_raw("x-mailchimp-signature", &signature)
			.with_body(body)
	}

	/// Each audience's webhook is proven by its own key, and only those at the
	/// address given are ended.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockMailchimp::default();
		mock.account().webhooks.push(json!({
			"id": "another", "list_id": NEWS,
			"url": "https://another.example.com/changes/hook/mailchimp",
		}));
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"watch=["subscriptions"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let url =
					Url::parse("https://example.com/changes/hook/mailchimp")?;
				// 1. asked twice there is still one of each
				for _ in 0..2 {
					hook.hook
						.register(url.clone(), hook.minted.clone())
						.await?;
				}
				account.account().webhooks.len().xpect_eq(3);
				// 2. each proven by its own
				let now = Timestamp::now().millis() / 1_000;
				for list in [NEWS, EVENTS] {
					ChangeChecks::new(&scene.mock)
						.hook(&hook, MockDeliveries {
							good: delivery(&account, list, now),
							old: Some(delivery(&account, list, now - 3_600)),
						})
						.await?;
				}
				// 3. and ended
				hook.hook.unregister(url).await?;
				let left = account.account().webhooks.clone();
				left.len().xpect_eq(1);
				text(&left[0], "id").xpect_eq("another");
				OK
			})
			.await
			.unwrap();
	}

	/// A tag naming an audience takes no other's.
	#[beet::test]
	async fn takes_no_other_audiences() {
		let mock = MockMailchimp::default();
		let account = mock.clone();
		let scene = scene(r#"audience="Events" watch=["subscriptions"]"#);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let hook = scene.hook().await?;
				let url =
					Url::parse("https://example.com/changes/hook/mailchimp")?;
				hook.hook.register(url, hook.minted.clone()).await?;
				let lists = account
					.account()
					.webhooks
					.iter()
					.map(|webhook| text(webhook, "list_id").to_string())
					.collect::<Vec<_>>();
				lists.xpect_eq(vec![EVENTS.to_string()]);
				let read = async |list: &str| {
					let body =
						format!("type=subscribe&data%5Blist_id%5D={list}");
					let parts =
						Request::post("https://example.com").into_parts().0;
					hook.hook.read(parts, body.into()).await
				};
				matches!(read(EVENTS).await?, HookDelivery::Wake).xpect_true();
				matches!(
					read(NEWS).await?,
					HookDelivery::Changes(changes) if changes.is_empty()
				)
				.xpect_true();
				OK
			})
			.await
			.unwrap();
	}
}
