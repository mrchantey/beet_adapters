//! [`MockKlaviyo`], an account at Klaviyo, and the suites run over it.
//!
//! Written from Klaviyo's [OpenAPI schema](https://github.com/klaviyo/openapi),
//! named below as the schema, and the pages of its
//! [documentation](https://developers.klaviyo.com/en/reference/api_overview)
//! cited where each is followed.
use crate::client::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// Its lists, the second asking to confirm.
const NEWS: &str = "Y6nRLr";
const EVENTS: &str = "WEmgye";
/// The first of ten more, so there are two pages of lists.
const SEGMENT: &str = "YsMa4H";
/// How many of each make three pages of a hundred.
const MANY: usize = 205;
/// How many of the campaigns are drafts, the newest of them.
const DRAFTS: usize = 60;
const FIRST_SENT: &str = "c0061";

/// A clone is the same account.
#[derive(Clone, Default)]
struct MockKlaviyo(Arc<Mutex<MockAccount>>);

struct MockAccount {
	/// As the schema has one, its subscriptions among its attributes.
	profiles: Vec<Json>,
	members: Vec<MockMember>,
	/// The newest first.
	campaigns: Vec<MockCampaign>,
	/// The id of each campaign sent, for each time it was.
	sent: Vec<String>,
	/// Every address mailed to confirm, for each time it was.
	confirmations: Vec<String>,
	/// How many ids have been made.
	made: usize,
}

struct MockMember {
	list: String,
	profile: String,
	joined: Timestamp,
}

struct MockCampaign {
	id: String,
	name: String,
	/// One for each message.
	statuses: Vec<&'static str>,
	created: Timestamp,
	/// Of its send job, where one was made.
	job: Option<&'static str>,
}

/// A status and a body.
type MockAnswer = (StatusCode, Option<Json>);

/// A time as the schema's examples write one, finer than Beet keeps.
fn wire_time(time: Timestamp) -> String {
	time.format_iso8601().replace('Z', "945+00:00")
}

fn hours_ago(hours: usize) -> Timestamp {
	Timestamp::now() - Duration::from_secs(hours as u64 * 60 * 60)
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
	value[key].as_str().unwrap_or_default()
}

/// By
/// [its errors](https://developers.klaviyo.com/en/docs/rate_limits_and_error_handling).
fn refused(
	status: StatusCode,
	code: &str,
	detail: &str,
	pointer: &str,
) -> MockAnswer {
	let error = json!({
		"id": "67ed6dbf-1653-499b-a11d-30310aa01ff7",
		"status": status.as_u16(),
		"code": code,
		"title": "Refused.",
		"detail": detail,
		"source": { "pointer": pointer },
	});
	(status, Some(json!({ "errors": [error] })))
}

fn invalid(detail: &str) -> MockAnswer {
	refused(StatusCode::BAD_REQUEST, "invalid", detail, "/data/")
}

fn not_found() -> MockAnswer {
	refused(
		StatusCode::NOT_FOUND,
		"not_found",
		"A resource with that id does not exist.",
		"/data/id",
	)
}

fn ok(data: Json) -> MockAnswer {
	(StatusCode::OK, Some(json!({ "data": data })))
}

/// One condition of a [filter](https://developers.klaviyo.com/en/docs/filtering_).
struct MockFilter {
	operator: String,
	field: String,
	values: Vec<String>,
}

impl MockFilter {
	/// Each condition of `filter`, those beside each other all to be met.
	fn read(filter: &str) -> Vec<Self> {
		let mut conditions = Vec::new();
		let mut chars = filter.chars().peekable();
		while chars.peek().is_some() {
			let mut take = |end: char| {
				let mut held = String::new();
				for char in chars.by_ref() {
					if char == end {
						break;
					}
					held.push(char);
				}
				held
			};
			let operator = take('(').trim_start_matches(',').to_string();
			let field = take(',');
			// values, quoted or bare, to the bracket that ends them
			let mut values = Vec::new();
			let mut bare = String::new();
			while let Some(char) = chars.next() {
				match char {
					'"' => {
						let mut value = String::new();
						while let Some(char) = chars.next() {
							match char {
								'\\' => value.extend(chars.next()),
								'"' => break,
								_ => value.push(char),
							}
						}
						values.push(value);
					}
					')' => break,
					'[' | ']' | ',' => {}
					char => bare.push(char),
				}
			}
			if !bare.is_empty() {
				values.push(bare);
			}
			conditions.push(Self {
				operator,
				field,
				values,
			});
		}
		conditions
	}

	/// Whether any of `held` meets it, a text with regard to case.
	fn is_met(&self, held: &[String]) -> bool {
		let time = |text: &str| Timestamp::parse_rfc3339(text).unwrap();
		held.iter().any(|held| match self.operator.as_str() {
			"equals" | "any" => self.values.contains(held),
			// a vendor's own time is finer than ours, so equal is after
			"greater-than" | "greater-or-equal" => {
				time(held) >= time(&self.values[0])
			}
			other => panic!("no filter is documented as `{other}`"),
		})
	}
}

impl Default for MockAccount {
	fn default() -> Self {
		let mut this = Self {
			profiles: default(),
			members: default(),
			campaigns: default(),
			sent: default(),
			confirmations: default(),
			made: 0,
		};
		// 1. somebody in each state, the rest subscribed
		for index in 1..=MANY {
			let id = this.add_profile(
				&format!("person{index}@example.com"),
				hours_ago(index),
			);
			let since = wire_time(hours_ago(index));
			let suppression = |reason: &str| json!([{ "reason": reason, "timestamp": since }]);
			let mut consent = "SUBSCRIBED";
			let marketing = this.marketing(&id);
			match index {
				2 => {
					consent = "UNSUBSCRIBED";
					marketing["suppression"] = suppression("UNSUBSCRIBE");
				}
				3 => marketing["suppression"] = suppression("HARD_BOUNCE"),
				4 => marketing["suppression"] = suppression("USER_SUPPRESSED"),
				5 => consent = "NEVER_SUBSCRIBED",
				6 => {
					marketing["list_suppressions"] = json!([{
						"list_id": NEWS, "reason": "UNSUBSCRIBE",
						"timestamp": since,
					}]);
				}
				_ => {}
			}
			marketing["consent"] = json!(consent);
			if index != 6 {
				this.join(NEWS, &id, hours_ago(index));
			}
		}
		// 2. drafts, then those sent
		this.campaigns = (1..=MANY)
			.map(|index| MockCampaign {
				id: format!("c{index:04}"),
				name: match index % 2 {
					0 => format!("Issue {index}"),
					_ => String::new(),
				},
				statuses: match index <= DRAFTS {
					true => vec!["draft"],
					false => vec!["sent"; index % 3 + 1],
				},
				created: hours_ago(index),
				job: None,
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

	/// Klaviyo hashes an address in lower case, which is how it is kept here.
	fn add_profile(&mut self, email: &str, changed: Timestamp) -> String {
		let id = self.id("01GDDKASAP8TKDDA2G");
		self.profiles.push(json!({
			"type": "profile",
			"id": id,
			"attributes": {
				"email": email.to_lowercase(),
				"phone_number": null,
				"external_id": null,
				"first_name": null,
				"last_name": null,
				"organization": null,
				"created": wire_time(changed),
				"updated": wire_time(changed),
				"last_event_date": null,
				"properties": {},
				"subscriptions": { "email": { "marketing": {
					"can_receive_email_marketing": true,
					"consent": "NEVER_SUBSCRIBED",
					"consent_timestamp": null,
					"last_updated": null,
					"suppression": [],
					"list_suppressions": [],
				} } },
			},
		}));
		id
	}

	fn profile(&mut self, id: &str) -> Option<&mut Json> {
		self.profiles
			.iter_mut()
			.find(|profile| text(profile, "id") == id)
	}

	fn marketing(&mut self, id: &str) -> &mut Json {
		&mut self.profile(id).unwrap()["attributes"]["subscriptions"]["email"]["marketing"]
	}

	/// The id of whoever has an identifier.
	fn holder(&self, field: &str, held: &str) -> Option<String> {
		self.profiles
			.iter()
			.find(|profile| {
				text(&profile["attributes"], field).eq_ignore_ascii_case(held)
			})
			.map(|profile| text(profile, "id").to_string())
	}

	fn is_member(&self, list: &str, id: &str) -> bool {
		self.members
			.iter()
			.any(|member| member.list == list && member.profile == id)
	}

	fn join(&mut self, list: &str, id: &str, joined: Timestamp) {
		self.members.push(MockMember {
			list: list.into(),
			profile: id.into(),
			joined,
		});
	}

	/// Ten to a page and no more.
	fn lists() -> Vec<Json> {
		let list = |id: String, name: String, process: &str| {
			json!({
				"type": "list", "id": id,
				"attributes": { "name": name, "opt_in_process": process },
			})
		};
		[
			list(NEWS.into(), "News".into(), "single_opt_in"),
			list(EVENTS.into(), "Events".into(), "double_opt_in"),
		]
		.into_iter()
		.chain((1..=10).map(|index| {
			list(
				format!("Lst{index}"),
				format!("List {index}"),
				"single_opt_in",
			)
		}))
		.collect()
	}

	fn is_list(id: &str) -> bool {
		Self::lists().iter().any(|list| text(list, "id") == id)
	}

	/// By [its pagination](https://developers.klaviyo.com/en/docs/pagination_).
	fn page(
		path: &str,
		items: Vec<Json>,
		params: &RequestParams,
		most: usize,
		usual: usize,
	) -> Result<Json, MockAnswer> {
		let size = params
			.get("page[size]")
			.map(|size| size.parse::<usize>().unwrap())
			.unwrap_or(usual);
		if size == 0 || size > most {
			return Err(invalid("Page size is out of range."));
		}
		let offset = match params.get("page[cursor]") {
			Some(cursor) => cursor
				.strip_prefix("bmV4dDo6=")
				.and_then(|offset| offset.parse::<usize>().ok())
				.ok_or_else(|| invalid("Invalid page cursor."))?,
			None => 0,
		};
		let next = (offset + size < items.len()).then(|| {
			format!(
				"https://a.klaviyo.com/api/{path}?page%5Bcursor%5D=bmV4dDo6%3D{}",
				offset + size
			)
		});
		json!({
			"data": items.into_iter().skip(offset).take(size).collect::<Vec<_>>(),
			"links": {
				"self": format!("https://a.klaviyo.com/api/{path}"),
				"next": next,
				"prev": null,
			},
		})
		.xok()
	}

	/// What `field` of a filter or a sort names of a profile.
	fn values(profile: &Json, field: &str) -> Vec<String> {
		if field == "id" {
			return vec![text(profile, "id").into()];
		}
		let mut held = vec![&profile["attributes"]];
		for key in field.split('.') {
			held = held
				.into_iter()
				.flat_map(|value| match &value[key] {
					Json::Array(items) => items.iter().collect::<Vec<_>>(),
					value => vec![value],
				})
				.collect();
		}
		held.into_iter()
			.filter_map(|value| value.as_str().map(String::from))
			.collect()
	}

	/// By [`get_profiles`](https://developers.klaviyo.com/en/reference/get_profiles)
	/// and [`get_profiles_for_list`](https://developers.klaviyo.com/en/reference/get_profiles_for_list),
	/// each filtering and sorting by its own fields alone.
	fn list_profiles(
		&self,
		list: Option<&str>,
		params: &RequestParams,
	) -> MockAnswer {
		const LEFT: &str =
			"subscriptions.email.marketing.list_suppressions.timestamp";
		const BLOCKED: &str =
			"subscriptions.email.marketing.suppression.timestamp";
		const WHOSE: &str =
			"subscriptions.email.marketing.list_suppressions.list_id";
		let (filters, sorts): (&[(&str, &str)], &[&str]) = match list {
			Some(_) => (
				&[
					("any", "email"),
					("equals", "email"),
					("greater-or-equal", "joined_group_at"),
				],
				&["joined_group_at"],
			),
			None => (
				&[
					("any", "email"),
					("equals", "email"),
					("greater-than", "updated"),
					("equals", WHOSE),
					("greater-or-equal", LEFT),
					("greater-or-equal", BLOCKED),
				],
				&["id", "updated", LEFT, BLOCKED],
			),
		};
		// 1. those there are
		let mut held = match list {
			None => self.profiles.clone(),
			Some(list) => self
				.members
				.iter()
				.filter(|member| member.list == list)
				.map(|member| {
					let mut profile = self
						.profiles
						.iter()
						.find(|profile| text(profile, "id") == member.profile)
						.unwrap()
						.clone();
					profile["attributes"]["joined_group_at"] =
						json!(wire_time(member.joined));
					profile
				})
				.collect(),
		};
		// 2. filtered
		let conditions =
			MockFilter::read(params.get("filter").unwrap_or_default());
		for condition in &conditions {
			if !filters
				.contains(&(&condition.operator, condition.field.as_str()))
			{
				return invalid("That field is not filterable.");
			}
			held.retain(|profile| {
				condition.is_met(&Self::values(profile, &condition.field))
			});
		}
		// "You must specify a `list_id` to filter on any list suppression"
		let names = |field: &str| {
			conditions.iter().any(|condition| condition.field == field)
		};
		if names(LEFT) && !names(WHOSE) {
			return invalid("A list_id is required.");
		}
		// 3. sorted
		if let Some(sort) = params.get("sort") {
			if !sorts.contains(&sort) {
				return invalid("That field is not sortable.");
			}
			held.sort_by_key(|profile| Self::values(profile, sort));
		}
		// 4. and with no more than was asked for
		if params.get("additional-fields[profile]") != Some("subscriptions") {
			held = held.into_iter().map(Self::plain).collect();
		}
		match Self::page("profiles", held, params, 100, 20) {
			Ok(page) => (StatusCode::OK, Some(page)),
			Err(answer) => answer,
		}
	}

	/// A profile without what must be asked for.
	fn plain(mut profile: Json) -> Json {
		profile["attributes"]
			.as_object_mut()
			.unwrap()
			.remove("subscriptions");
		profile
	}

	/// Write a body over the profile it names, or a new one, by
	/// [`update_profile`](https://developers.klaviyo.com/en/reference/update_profile).
	fn write_profile(&mut self, id: Option<&str>, data: &Json) -> MockAnswer {
		if text(data, "type") != "profile" {
			return invalid("The type is not profile.");
		}
		if let Some(id) = id
			&& text(data, "id") != id
		{
			return invalid("The id is not the one of the path.");
		}
		let attributes = data["attributes"].as_object().unwrap();
		// 1. "a profile already exists with one of the identifiers provided"
		for field in ["email", "phone_number"] {
			let held = attributes.get(field).and_then(Json::as_str);
			if field == "email" && held.is_some_and(|held| !held.contains('@'))
			{
				return refused(
					StatusCode::BAD_REQUEST,
					"invalid",
					"Invalid email address",
					"/data/attributes/email",
				);
			}
			let holder = held.and_then(|held| self.holder(field, held));
			if holder.is_some() && holder.as_deref() != id {
				return refused(
					StatusCode::CONFLICT,
					"duplicate_profile",
					"A profile already exists with one of these identifiers.",
					"/data/attributes",
				);
			}
		}
		// 2. a new one
		let status = match id {
			Some(_) => StatusCode::OK,
			None => StatusCode::CREATED,
		};
		let id = match id {
			Some(id) => id.to_string(),
			None => self.add_profile("", Timestamp::now()),
		};
		let Some(profile) = self.profile(&id) else {
			return not_found();
		};
		// 3. a field left out is kept, and one that is null cleared
		for (field, value) in attributes {
			match (field.as_str(), value) {
				("properties", Json::Object(properties)) => {
					for (key, value) in properties {
						profile["attributes"]["properties"][key] =
							value.clone();
					}
				}
				("email", Json::String(email)) => {
					profile["attributes"]["email"] =
						json!(email.to_lowercase());
				}
				_ => profile["attributes"][field] = value.clone(),
			}
		}
		if let Some(keys) = data["meta"]["patch_properties"]["unset"].as_array()
		{
			for key in keys {
				profile["attributes"]["properties"]
					.as_object_mut()
					.unwrap()
					.remove(key.as_str().unwrap());
			}
		}
		if text(&profile["attributes"], "email").is_empty() {
			profile["attributes"]["email"] = Json::Null;
		}
		profile["attributes"]["updated"] = json!(wire_time(Timestamp::now()));
		let profile = Self::plain(profile.clone());
		(status, Some(json!({ "data": profile })))
	}

	/// By
	/// [subscribing](https://developers.klaviyo.com/en/reference/bulk_subscribe_profiles)
	/// and
	/// [unsubscribing](https://developers.klaviyo.com/en/reference/bulk_unsubscribe_profiles),
	/// each done at once here, and in Klaviyo's own time there.
	fn change_consent(&mut self, data: &Json, consent: &str) -> MockAnswer {
		let list = text(&data["relationships"]["list"]["data"], "id");
		if !Self::is_list(list) {
			return invalid("The list ID does not exist in the account.");
		}
		let now = Timestamp::now();
		let profiles = &data["attributes"]["profiles"]["data"];
		for profile in profiles.as_array().unwrap() {
			let attributes = &profile["attributes"];
			let marketing = &attributes["subscriptions"]["email"]["marketing"];
			if text(marketing, "consent") != consent {
				return invalid("The consent is not the job's.");
			}
			let email = text(attributes, "email");
			let is_asked = consent == "SUBSCRIBED" && list == EVENTS;
			if is_asked {
				// nothing is said of them until they confirm
				self.confirmations.push(email.into());
				continue;
			}
			let id = self
				.holder("email", email)
				.unwrap_or_else(|| self.add_profile(email, now));
			let is_member = self.is_member(list, &id);
			let marketing = self.marketing(&id);
			marketing["last_updated"] = json!(wire_time(now));
			if consent == "SUBSCRIBED" {
				// "will remove any `UNSUBSCRIBE`, `SPAM_REPORT` or
				// `USER_SUPPRESSED` suppressions", so a bounce stays. A
				// profile calls the second `SPAM_COMPLAINT`.
				marketing["consent"] = json!(consent);
				for kind in ["suppression", "list_suppressions"] {
					if let Some(held) = marketing[kind].as_array_mut() {
						held.retain(|held| {
							!matches!(
								text(held, "reason"),
								"UNSUBSCRIBE"
									| "SPAM_REPORT" | "SPAM_COMPLAINT"
									| "USER_SUPPRESSED"
							)
						});
					}
				}
				if !is_member {
					self.join(list, &id, now);
				}
				continue;
			}
			let held = json!({
				"reason": "UNSUBSCRIBE", "timestamp": wire_time(now),
				"list_id": list,
			});
			if is_member {
				marketing["list_suppressions"]
					.as_array_mut()
					.unwrap()
					.push(held);
				self.members.retain(|member| {
					member.list != list || member.profile != id
				});
			} else {
				// "will be globally unsubscribed"
				marketing["consent"] = json!(consent);
				marketing["suppression"] = json!([held]);
			}
		}
		(StatusCode::ACCEPTED, None)
	}

	/// By [`get_campaigns`](https://developers.klaviyo.com/en/reference/get_campaigns),
	/// its state being each message's.
	fn campaign(campaign: &MockCampaign) -> (Json, Vec<Json>) {
		let message = |index: usize| format!("{}m{index}", campaign.id);
		let related = (0..campaign.statuses.len())
			.map(
				|index| json!({ "type": "campaign-message", "id": message(index) }),
			)
			.collect::<Vec<_>>();
		let held = json!({
			"type": "campaign",
			"id": campaign.id,
			"attributes": {
				"created_at": wire_time(campaign.created),
				"updated_at": wire_time(campaign.created),
				"definition": { "name": campaign.name, "archived": false },
			},
			"relationships": { "campaign-messages": { "data": related } },
		});
		let messages = campaign
			.statuses
			.iter()
			.enumerate()
			.map(|(index, status)| {
				let send_time =
					(*status == "sent").then(|| wire_time(campaign.created));
				json!({
					"type": "campaign-message", "id": message(index),
					"attributes": { "definition": {
						"status": status,
						"send_options": { "send_time": send_time },
					} },
				})
			})
			.collect();
		(held, messages)
	}

	fn campaigns(&self, params: &RequestParams) -> MockAnswer {
		let mut held = self
			.campaigns
			.iter()
			.map(|campaign| Self::campaign(campaign).0)
			.collect::<Vec<_>>();
		match params.get("sort") {
			Some("-created_at") => {}
			Some("created_at") | None => held.reverse(),
			_ => return invalid("That field is not sortable."),
		}
		let mut page = match Self::page("campaigns", held, params, 100, 100) {
			Ok(page) => page,
			Err(answer) => return answer,
		};
		if params.get("include") == Some("campaign-messages") {
			let ids = page["data"]
				.as_array()
				.unwrap()
				.iter()
				.map(|campaign| text(campaign, "id"))
				.collect::<Vec<_>>();
			let included = self
				.campaigns
				.iter()
				.filter(|campaign| ids.contains(&campaign.id.as_str()))
				.flat_map(|campaign| Self::campaign(campaign).1)
				.collect::<Vec<_>>();
			page["included"] = json!(included);
		}
		(StatusCode::OK, Some(page))
	}

	/// By [`query_campaign_values`](https://developers.klaviyo.com/en/reference/query_campaign_values),
	/// a line for each message.
	fn report(&self, data: &Json) -> MockAnswer {
		let asked = &data["attributes"];
		if text(asked, "conversion_metric_id") != "RESQ6t" {
			return invalid("conversion_metric_id is not a metric.");
		}
		// "Max length: 1 year"
		let time =
			|key| Timestamp::parse_rfc3339(text(&asked["timeframe"], key));
		let (Some(start), Some(end)) = (time("start"), time("end")) else {
			return invalid("timeframe is required.");
		};
		let year = 365 * 24 * 60 * 60 * 1_000;
		if end <= start || end.millis() - start.millis() > year {
			return invalid("timeframe is longer than a year.");
		}
		let conditions = MockFilter::read(text(asked, "filter"));
		let results = self
			.campaigns
			.iter()
			.filter(|campaign| {
				conditions.iter().all(|condition| {
					condition.field == "campaign_id"
						&& condition.is_met(&[campaign.id.clone()])
				}) && campaign.created >= start
					&& campaign.created <= end
			})
			.flat_map(|campaign| {
				campaign.statuses.iter().enumerate().map(|(index, _)| {
					let held = [
						("recipients", json!(100)),
						("opens_unique", json!(50.0)),
						// null on a channel that has none
						("clicks", [json!(21), Json::Null][index % 2].clone()),
						("unsubscribe_uniques", json!(1)),
						("bounced", json!(3)),
					];
					let statistics = held
						.into_iter()
						.filter(|(key, _)| {
							asked["statistics"]
								.as_array()
								.unwrap()
								.contains(&json!(key))
						})
						.map(|(key, value)| (key.to_string(), value))
						.collect::<serde_json::Map<_, _>>();
					json!({
						"groupings": {
							"campaign_id": campaign.id,
							"campaign_message_id":
								format!("{}m{index}", campaign.id),
							"send_channel": "email",
						},
						"statistics": statistics,
					})
				})
			})
			.collect::<Vec<_>>();
		ok(json!({
			"type": "campaign-values-report",
			"attributes": { "results": results },
		}))
	}

	/// By [`send_campaign`](https://developers.klaviyo.com/en/reference/send_campaign),
	/// the campaign a draft still until the job is taken up.
	fn send(&mut self, data: &Json) -> MockAnswer {
		let id = text(data, "id").to_string();
		let Some(campaign) =
			self.campaigns.iter_mut().find(|held| held.id == id)
		else {
			return not_found();
		};
		if text(data, "type") != "campaign-send-job"
			|| campaign.statuses != ["draft"]
		{
			return invalid("The campaign cannot be sent.");
		}
		campaign.job = Some("queued");
		self.sent.push(id.clone());
		let job = Self::job("campaign-send-job", &id, "queued");
		(StatusCode::ACCEPTED, Some(json!({ "data": job })))
	}

	fn job(kind: &str, id: &str, status: &str) -> Json {
		json!({ "type": kind, "id": id, "attributes": { "status": status } })
	}

	fn answer(
		&mut self,
		method: HttpMethod,
		path: &[&str],
		params: &RequestParams,
		body: Json,
	) -> MockAnswer {
		let data = &body["data"];
		let campaign = |this: &Self, id: &str| {
			this.campaigns
				.iter()
				.find(|held| held.id == id)
				.map(|campaign| (Self::campaign(campaign), campaign.job))
		};
		match (method, path) {
			// by [`get_accounts`](https://developers.klaviyo.com/en/reference/get_accounts)
			(HttpMethod::Get, ["accounts"]) => ok(json!([{
				"type": "account", "id": "AbC123",
				"attributes": { "contact_information": {
					"organization_name": "Example Studio",
				} },
			}])),
			(HttpMethod::Get, ["lists"]) => {
				match Self::page("lists", Self::lists(), params, 10, 10) {
					Ok(page) => (StatusCode::OK, Some(page)),
					Err(answer) => answer,
				}
			}
			(HttpMethod::Get, ["lists", id]) => Self::lists()
				.into_iter()
				.find(|list| text(list, "id") == *id)
				.map_or_else(not_found, ok),
			(HttpMethod::Get, ["lists", id, "profiles"]) => {
				match Self::is_list(id) {
					true => self.list_profiles(Some(id), params),
					false => not_found(),
				}
			}
			(HttpMethod::Get, ["segments", SEGMENT]) => ok(json!({
				"type": "segment", "id": SEGMENT,
				"attributes": { "name": "Regulars" },
			})),
			(HttpMethod::Get, ["profiles"]) => self.list_profiles(None, params),
			(HttpMethod::Get, ["profiles", id]) => self
				.profile(id)
				.cloned()
				.map(Self::plain)
				.map_or_else(not_found, ok),
			(HttpMethod::Post, ["profiles"]) => self.write_profile(None, data),
			(HttpMethod::Patch, ["profiles", id]) => {
				self.write_profile(Some(id), data)
			}
			(HttpMethod::Post, ["profile-subscription-bulk-create-jobs"]) => {
				self.change_consent(data, "SUBSCRIBED")
			}
			(HttpMethod::Post, ["profile-subscription-bulk-delete-jobs"]) => {
				self.change_consent(data, "UNSUBSCRIBED")
			}
			(HttpMethod::Get, ["campaigns"]) => self.campaigns(params),
			(HttpMethod::Get, ["campaigns", id]) => {
				let Some(((held, mut included), _)) = campaign(self, id) else {
					return not_found();
				};
				if params.get("include").is_some_and(|include| {
					include.contains("campaign-audiences")
				}) {
					included.push(json!({
						"type": "campaign-audience", "id": "a1",
						"attributes": { "definition": {
							"included": [NEWS, SEGMENT, "gone"],
							"excluded": [],
						} },
					}));
				}
				let body = json!({ "data": held, "included": included });
				(StatusCode::OK, Some(body))
			}
			(HttpMethod::Get, ["metrics"]) => ok(json!([
				{ "type": "metric", "id": "RESQ6t", "attributes": { "name": "Placed Order" } },
			])),
			(HttpMethod::Post, ["campaign-values-reports"]) => {
				self.report(data)
			}
			(HttpMethod::Post, ["campaign-send-jobs"]) => self.send(data),
			(HttpMethod::Get, ["campaign-send-jobs", id]) => {
				match campaign(self, id).and_then(|(_, job)| job) {
					Some(job) => ok(Self::job("campaign-send-job", id, job)),
					None => not_found(),
				}
			}
			(HttpMethod::Post, ["campaign-recipient-estimation-jobs"]) => {
				let job = Self::job(
					"campaign-recipient-estimation-job",
					text(data, "id"),
					"queued",
				);
				(StatusCode::ACCEPTED, Some(json!({ "data": job })))
			}
			(HttpMethod::Get, ["campaign-recipient-estimation-jobs", id]) => {
				ok(Self::job(
					"campaign-recipient-estimation-job",
					id,
					"complete",
				))
			}
			(HttpMethod::Get, ["campaign-recipient-estimations", id]) => {
				ok(json!({
					"type": "campaign-recipient-estimation", "id": id,
					"attributes": { "estimated_recipient_count": 201 },
				}))
			}
			_ => not_found(),
		}
	}
}

impl MockKlaviyo {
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

impl VendorMock for MockKlaviyo {
	fn install(&self, app: &mut App) { app.add_plugins(KlaviyoPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			// every request names its
			// [revision](https://developers.klaviyo.com/en/docs/api_versioning_and_deprecation_policy),
			// and every body its kind
			let header =
				|name: &str| parts.headers.first_raw(name).unwrap_or_default();
			if header("revision") != "2026-10-15" {
				return Self::response(invalid("A revision is required."))
					.xok();
			}
			if !body.is_empty()
				&& header("content-type") != KlaviyoClient::JSON_API
			{
				return Self::response(refused(
					StatusCode::new(415),
					"unsupported_media_type",
					"Unsupported media type.",
					"/data/",
				))
				.xok();
			}
			let body = match body.is_empty() {
				true => Json::Null,
				false => serde_json::from_slice(&body)?,
			};
			let path = parts
				.path()
				.iter()
				// `api`
				.skip(1)
				.map(SmolStr::as_str)
				.filter(|segment| !segment.is_empty())
				.collect::<Vec<_>>();
			let answer = this.account().answer(
				*parts.method(),
				&path,
				parts.url().params(),
				body,
			);
			Self::response(answer).xok()
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		let answer = match refusal {
			MockRefusal::LapsedToken => refused(
				StatusCode::UNAUTHORIZED,
				"not_authenticated",
				"Authentication credentials were not provided.",
				"/data/",
			),
			MockRefusal::RefusedScope | MockRefusal::Forbidden => refused(
				StatusCode::FORBIDDEN,
				"permission_denied",
				"You do not have permission to perform this action.",
				"/data/",
			),
			MockRefusal::Throttled { wait } => {
				return Self::response(refused(
					StatusCode::TOO_MANY_REQUESTS,
					"throttled",
					"Request was throttled.",
					"/data/",
				))
				.with_header("retry-after", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::NotFound => not_found(),
			MockRefusal::Unavailable => refused(
				StatusCode::SERVICE_UNAVAILABLE,
				"service_unavailable",
				"The service is unavailable.",
				"/data/",
			),
			// no quota is told apart from a rate, and no cursor is said to
			// lapse
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		Self::response(answer).xsome()
	}

	/// Somebody subscribes, which a feed of either resource tells.
	fn happen(&self, event: MockEvent) {
		let mut account = self.account();
		let now = Timestamp::now();
		match event {
			MockEvent::Arrives { .. } => {
				let email = format!("{}@example.com", account.id("newcomer"));
				let id = account.add_profile(&email, now);
				account.marketing(&id)["consent"] = json!("SUBSCRIBED");
				account.join(NEWS, &id, now);
			}
			MockEvent::Changes { .. } => {
				account.profiles[0]["attributes"]["updated"] =
					json!(wire_time(now));
			}
			// a profile deleted is told of by nothing
			MockEvent::Vanishes { .. } => {
				let gone = account.profiles.remove(0);
				let id = text(&gone, "id").to_string();
				account.members.retain(|member| member.profile != id);
			}
		}
	}
}

mod test {
	use super::*;

	/// The account, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<KlaviyoAccount bx:ref="klaviyo" name="studio" secret="klaviyo"/>
			<Klaviyo account=$entity:klaviyo {product}/>"#
		)
	}

	fn audience(id: &str) -> AudienceId { AudienceId::parse(id).unwrap() }

	fn evidence() -> ConsentEvidence {
		ConsentEvidence {
			source: "ticked the box".into(),
			agreed: Timestamp::now(),
		}
	}

	async fn client(scene: &MockScene) -> Result<KlaviyoClient> {
		scene
			.world()
			.with_state::<Query<&KlaviyoClient>, _>(|query| {
				query.iter().next().cloned()
			})
			.await
			.ok_or_else(|| bevyhow!("the scene has no client"))
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_newsletters() {
		let campaigns = (1..=MANY)
			.map(|index| {
				let id = format!("c{index:04}");
				Campaign {
					id: CampaignId::parse(&id).unwrap(),
					name: match index % 2 {
						0 => format!("Issue {index}"),
						// one with no name of its own
						_ => id,
					}
					.into(),
					state: match index <= DRAFTS {
						true => CampaignState::Draft,
						false => CampaignState::Sent,
					},
				}
			})
			.collect();
		let ids = NewsletterMockIds {
			audiences: MockAccount::lists()
				.iter()
				.map(|list| audience(text(list, "id")))
				.collect(),
			audience: audience(NEWS),
			// one asked to confirm reads as never seen, which
			// `asks_to_confirm` checks
			confirmed: None,
			missing: audience("ZZZZZZ"),
			subscriptions: (1..=MANY)
				.map(|index| {
					let state = match index {
						2 | 6 => SubscriptionState::Unsubscribed,
						3 => SubscriptionState::Undeliverable,
						4 => SubscriptionState::Suppressed,
						5 => SubscriptionState::NotSubscribed,
						_ => SubscriptionState::Subscribed,
					};
					(format!("person{index}@example.com").into(), state)
				})
				.collect(),
			campaigns,
			// of two messages, one on a channel with no clicks
			report: Some((
				CampaignId::parse(FIRST_SENT).unwrap(),
				CampaignReport {
					recipients: 200,
					unique_opens: 100,
					clicks: 21,
					unsubscribed: 2,
					bounced: 6,
				},
			)),
		};
		MockTransport::new(MockKlaviyo::default())
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				NewsletterClient::run(news, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_contacts() {
		let mock = MockKlaviyo::default();
		let contacts = mock
			.account()
			.profiles
			.iter()
			.map(|profile| ContactId::parse(text(profile, "id")).unwrap())
			.collect::<Vec<_>>();
		let ids = ContactMockIds {
			archived: None,
			contact: contacts[0].clone(),
			contacts,
			email: "person1@example.com".into(),
			details: ContactDetails {
				given_name: Some("Given".into()),
				family_name: Some("Family".into()),
				email: Some("given@example.com".into()),
				phone: Some("+15005550006".into()),
				company_name: Some("Example Corporation".into()),
				custom_fields: [
					("pseudonym".into(), Value::from("Dr. Octopus")),
					("visits".into(), Value::parse_json("3").unwrap()),
				]
				.into(),
				..default()
			},
		};
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				ContactBook::run(contacts, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	/// Of the lists named, and of every one.
	#[beet::test(timeout_ms = 60_000)]
	async fn feeds_its_changes() {
		for (resource, audiences) in [
			("subscriptions", r#"audiences=["Y6nRLr", "WEmgye"]"#),
			("subscriptions", ""),
			("contacts", ""),
		] {
			let scene = scene(&format!(r#"{audiences} watch=["{resource}"]"#));
			MockTransport::new(MockKlaviyo::default())
				.run(&scene, async move |scene| {
					let feed = scene.feed(resource).await?;
					ChangeChecks::new(&scene.mock).feed(&feed).await
				})
				.await
				.unwrap();
		}
	}

	/// Whoever leaves a list, and whoever the account stops mailing, is a
	/// change to the list they were on and no other.
	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_who_left() {
		let mock = MockKlaviyo::default();
		let account = mock.clone();
		let scene = scene(r#"verbs=["newsletter"] watch=["subscriptions"]"#);
		MockTransport::new(mock)
			.run(&scene, async move |scene| {
				let feed = scene.feed("subscriptions").await?;
				feed.pass().await?.landed.xpect_eq(0);
				// 1. one who leaves
				scene
					.handle::<NewsletterClient>()
					.await?
					.unsubscribe(audience(NEWS), "person10@example.com".into())
					.await?;
				feed.pass().await?.landed.xpect_eq(1);
				// 2. one on the list whose mail comes back, and one on none
				{
					let mut account = account.account();
					let held = json!([{
						"reason": "HARD_BOUNCE",
						"timestamp": wire_time(Timestamp::now()),
					}]);
					let stranger = account
						.add_profile("stranger@example.com", hours_ago(1));
					let member = account
						.holder("email", "person11@example.com")
						.unwrap();
					for id in [stranger, member] {
						account.marketing(&id)["suppression"] = held.clone();
					}
				}
				feed.pass().await?.landed.xpect_eq(2);
				OK
			})
			.await
			.unwrap();
	}

	/// A list that asks to confirm mails one confirmation, whatever becomes of
	/// the reply, and nobody is subscribed until they answer it.
	#[beet::test(timeout_ms = 30_000)]
	async fn asks_to_confirm() {
		let mock = MockKlaviyo::default();
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				news.audiences()
					.await?
					.iter()
					.find(|held| held.id == audience(EVENTS))
					.and_then(|held| held.double_opt_in)
					.xpect_eq(Some(true));
				let email = "wren@example.com";
				news.subscribe(audience(EVENTS), email, evidence())
					.await?
					.xpect_eq(SubscribeOutcome::Accepted);
				news.subscription(audience(EVENTS), email.into())
					.await?
					.state
					.xpect_eq(SubscriptionState::NotSubscribed);
				account.account().confirmations.len().xpect_eq(1);
				// each asked once more, any one of its replies spoiled
				ContractChecks::new(&scene.mock)
					.settles(
						"subscribe",
						|_| Box::pin(async { OK }),
						|act| {
							let news = news.clone();
							Box::pin(async move {
								let email = format!("robin{act}@example.com");
								news.subscribe(
									audience(EVENTS),
									&email,
									evidence(),
								)
								.await
							})
						},
						|act| {
							let email = format!("robin{act}@example.com");
							let is_asked = account
								.account()
								.confirmations
								.contains(&email);
							Box::pin(async move { is_asked.xok() })
						},
					)
					.await?;
				let asked = account.account().confirmations.clone();
				let once = asked.iter().collect::<HashSet<_>>();
				once.len().xpect_eq(asked.len());
				OK
			})
			.await
			.unwrap();
	}

	/// Klaviyo would unsubscribe one who is not on the list from every list,
	/// so nothing is sent of them.
	#[beet::test]
	async fn unsubscribes_from_one_list() {
		let mock = MockKlaviyo::default();
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				let email = || SmolStr::new("person9@example.com");
				let state = async |list: &str| -> Result<SubscriptionState> {
					news.subscription(audience(list), email())
						.await?
						.state
						.xok()
				};
				// 1. never on it
				news.unsubscribe(audience("Lst1"), email()).await?;
				state(NEWS).await?.xpect_eq(SubscriptionState::Subscribed);
				// 2. on two, and leaving one, asked for twice
				news.subscribe(audience("Lst1"), &email(), evidence())
					.await?;
				for _ in 0..2 {
					news.unsubscribe(audience("Lst1"), email()).await?;
				}
				state("Lst1")
					.await?
					.xpect_eq(SubscriptionState::Unsubscribed);
				state(NEWS).await?.xpect_eq(SubscriptionState::Subscribed);
				// 3. and out of the account is out of every list
				let id = account.account().holder("email", &email()).unwrap();
				account.account().marketing(&id)["consent"] =
					json!("UNSUBSCRIBED");
				state("Lst2")
					.await?
					.xpect_eq(SubscriptionState::Unsubscribed);
				OK
			})
			.await
			.unwrap();
	}

	/// The business can lift a block, and whoever asked to leave meanwhile has
	/// left.
	#[beet::test]
	async fn unsubscribes_who_is_blocked() {
		let mock = MockKlaviyo::default();
		let account = mock.clone();
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["newsletter"]"#), async move |scene| {
				let news = scene.handle::<NewsletterClient>().await?;
				// blocked by the business, and one whose mail came back
				for email in ["person4@example.com", "person3@example.com"] {
					news.unsubscribe(audience(NEWS), email.into()).await?;
					let account = account.account();
					let id = account.holder("email", email).unwrap();
					account.is_member(NEWS, &id).xpect_eq(false);
				}
				OK
			})
			.await
			.unwrap();
	}

	/// Which identifier another holds, and what must be there.
	#[beet::test]
	async fn refuses_what_is_taken() {
		MockTransport::new(MockKlaviyo::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let details =
					|email: Option<&str>, phone: Option<&str>| ContactDetails {
						given_name: Some("Wren".into()),
						email: email.map(SmolStr::new),
						phone: phone.map(SmolStr::new),
						..default()
					};
				let refused = |answer: Result<Contact>| {
					answer
						.unwrap_err()
						.downcast_ref::<ContactError>()
						.cloned()
						.unwrap()
				};
				let taken = |field: &str| ContactError::Taken {
					field: field.into(),
				};
				let phone = Some("+15005550007");
				// 1. known by a phone alone
				let held = contacts
					.create(details(None, phone), CallToken::mint())
					.await?;
				held.details.email.clone().xpect_none();
				// 2. as another is
				for (details, error) in [
					(
						details(Some("Person1@example.com"), None),
						taken("email"),
					),
					(details(Some("wren@example.com"), phone), taken("phone")),
					(details(None, Some(" ")), ContactError::Missing {
						field: "email".into(),
					}),
				] {
					let answer =
						contacts.create(details, CallToken::mint()).await;
					refused(answer).xpect_eq(error);
				}
				let update = ContactUpdate {
					email: FieldUpdate::Set("person1@example.com".into()),
					..default()
				};
				refused(contacts.update(held.id, update).await)
					.xpect_eq(taken("email"));
				OK
			})
			.await
			.unwrap();
	}

	/// A property of the account's own is set and taken away, the rest kept.
	#[beet::test]
	async fn clears_a_custom_field() {
		MockTransport::new(MockKlaviyo::default())
			.run(&scene(r#"verbs=["contacts"]"#), async move |scene| {
				let contacts = scene.handle::<ContactBook>().await?;
				let held = contacts
					.create(
						ContactDetails {
							email: Some("wren@example.com".into()),
							custom_fields: ["desk", "floor"]
								.map(|key| (key.into(), Value::from("1")))
								.into(),
							..default()
						},
						CallToken::mint(),
					)
					.await?;
				contacts
					.update(held.id, ContactUpdate {
						custom_fields: [
							("desk".into(), FieldUpdate::Clear),
							("wing".into(), FieldUpdate::Set("east".into())),
						]
						.into(),
						..default()
					})
					.await?
					.details
					.custom_fields
					.into_keys()
					.collect::<Vec<_>>()
					.xpect_eq(vec!["floor", "wing"]);
				OK
			})
			.await
			.unwrap();
	}

	/// A campaign is sent once, however its replies are lost and though it
	/// reads as a draft for a while.
	#[beet::test(timeout_ms = 60_000)]
	async fn sends_a_campaign_once() {
		let mock = MockKlaviyo::default();
		let account = mock.clone();
		let scene = scene(r#"verbs=["klaviyo/send-campaign"]"#);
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
				// one asked for, and one sent long ago, is answered as it is
				let last = CampaignId::parse("c0060")?;
				for _ in 0..2 {
					let sending = client.send_campaign(&last).await?;
					sending.state.xpect_eq(CampaignState::Sending);
				}
				account
					.account()
					.sent
					.iter()
					.filter(|id| *id == last.as_str())
					.count()
					.xpect_eq(1);
				client
					.send_campaign(&CampaignId::parse(FIRST_SENT)?)
					.await?
					.state
					.xpect_eq(CampaignState::Sent);
				// one canceled is no draft
				account.account().campaigns[0].statuses = vec!["cancelled"];
				client
					.send_campaign(&CampaignId::parse("c0001")?)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("only a draft");
				OK
			})
			.await
			.unwrap();
	}

	/// Whoever is asked sees which campaign, to how many of whom.
	#[beet::test]
	async fn shows_what_it_would_send() {
		let scene = scene(r#"verbs=["klaviyo/send-campaign"]"#);
		MockTransport::new(MockKlaviyo::default())
			.run(&scene, async move |scene| {
				let tag = scene
					.world()
					.with_state::<Query<Entity, With<KlaviyoClient>>, _>(
						|query| query.iter().next(),
					)
					.await
					.unwrap();
				scene
					.world()
					.entity(tag)
					.call_detached(
						KlaviyoSendCampaign::describe.into_action(),
						Request::post("send?campaign=c0002"),
					)
					.await?
					.xpect_eq(
						"`Issue 2`, to about 201 people of `News`, `Regulars`, \
						 `gone`",
					);
				OK
			})
			.await
			.unwrap();
	}
}
