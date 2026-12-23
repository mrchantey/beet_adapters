//! What the API sends, by
//! [its schema](https://github.com/klaviyo/openapi). A field every record has
//! is required, so a reply that is not one is an error and never an empty
//! record.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// A time that may be null, which a missing one is not.
fn nullable_time<'de, D: serde::Deserializer<'de>>(
	deserializer: D,
) -> core::result::Result<Option<Timestamp>, D::Error> {
	Option::<SmolStr>::deserialize(deserializer)?
		.map(|text| {
			Timestamp::parse_rfc3339(&text).ok_or_else(|| {
				serde::de::Error::custom("a time is no RFC 3339 timestamp")
			})
		})
		.transpose()
}

/// One resource.
#[derive(Deserialize)]
pub(crate) struct WireDocument<T, I = Json> {
	pub data: T,
	#[serde(default = "Vec::new")]
	pub included: Vec<I>,
}

/// A page of resources, and what is related to them.
#[derive(Deserialize)]
pub(crate) struct WirePage<T, I = Json> {
	pub data: Vec<T>,
	#[serde(default = "Vec::new")]
	pub included: Vec<I>,
	#[serde(default)]
	links: Option<WireLinks>,
}

#[derive(Deserialize)]
struct WireLinks {
	#[serde(default)]
	next: Option<String>,
}

impl<T, I> WirePage<T, I> {
	/// Where the next page goes on, by
	/// [its pagination](https://developers.klaviyo.com/en/docs/pagination_).
	/// Its cursor alone is taken from the link, which names a host too.
	pub fn next(&self) -> Result<Option<SmolStr>> {
		let Some(next) =
			self.links.as_ref().and_then(|links| links.next.as_ref())
		else {
			return None.xok();
		};
		match Url::parse(next)?.params().get("page[cursor]") {
			Some(cursor) => SmolStr::new(cursor).xsome().xok(),
			None => bevybail!("the next page names no cursor"),
		}
	}
}

/// The account, by `GET /accounts`.
#[derive(Deserialize)]
pub(crate) struct WireAccount {
	pub id: SmolStr,
	pub attributes: WireAccountAttributes,
}

#[derive(Deserialize)]
pub(crate) struct WireAccountAttributes {
	pub contact_information: WireContactInformation,
}

#[derive(Deserialize)]
pub(crate) struct WireContactInformation {
	pub organization_name: SmolStr,
}

/// A list, by `GET /lists`, or a segment, by `GET /segments/{id}`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireList {
	pub id: SmolStr,
	pub attributes: WireListAttributes,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireListAttributes {
	pub name: Option<SmolStr>,
	/// Never of a segment.
	#[serde(default)]
	pub opt_in_process: Option<SmolStr>,
}

impl WireList {
	/// Every list of the account, ten to a page.
	pub async fn all(api: &ApiClient) -> Result<Vec<Self>> {
		let mut found = Vec::new();
		let mut cursor = None::<SmolStr>;
		loop {
			let request = Request::get("lists").with_param("sort", "id");
			let request = match &cursor {
				Some(cursor) => request.with_param("page[cursor]", cursor),
				None => request,
			};
			let page = api
				.send("list audiences", request, Resend::Safe)
				.await?
				.json::<WirePage<Self>>()?;
			cursor = page.next()?;
			found.extend(page.data);
			if cursor.is_none() {
				return found.xok();
			}
		}
	}

	/// Whether it mails a new subscriber to confirm, `None` where it does not
	/// say.
	pub fn double_opt_in(&self) -> Option<bool> {
		match self.attributes.opt_in_process.as_deref()? {
			"double_opt_in" => Some(true),
			"single_opt_in" => Some(false),
			_ => None,
		}
	}
}

/// A person, by `GET /profiles`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireProfile {
	pub id: SmolStr,
	pub attributes: WireProfileAttributes,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireProfileAttributes {
	/// Null for one known by a phone alone.
	pub email: Option<SmolStr>,
	#[serde(default)]
	pub phone_number: Option<SmolStr>,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
	#[serde(default)]
	pub organization: Option<SmolStr>,
	#[serde(default)]
	pub properties: Option<BTreeMap<SmolStr, Value>>,
	#[serde(default, deserialize_with = "nullable_time")]
	pub updated: Option<Timestamp>,
	/// When it joined the list it was read through.
	#[serde(default, deserialize_with = "nullable_time")]
	pub joined_group_at: Option<Timestamp>,
	/// Only where asked for.
	#[serde(default)]
	pub subscriptions: Option<WireSubscriptions>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireSubscriptions {
	pub email: Option<WireEmailSubscriptions>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEmailSubscriptions {
	pub marketing: Option<WireEmailMarketing>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEmailMarketing {
	pub consent: SmolStr,
	#[serde(default, deserialize_with = "nullable_time")]
	pub last_updated: Option<Timestamp>,
	/// Of the whole account.
	#[serde(default)]
	pub suppression: Option<Vec<WireSuppression>>,
	/// Of one list each.
	#[serde(default)]
	pub list_suppressions: Option<Vec<WireSuppression>>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireSuppression {
	/// Absent for one of the whole account.
	#[serde(default)]
	pub list_id: Option<SmolStr>,
	pub reason: SmolStr,
	#[serde(with = "timestamp_iso8601")]
	pub timestamp: Timestamp,
}

impl WireSuppression {
	fn state(&self) -> SubscriptionState {
		match self.reason.as_str() {
			"UNSUBSCRIBE" => SubscriptionState::Unsubscribed,
			"HARD_BOUNCE" | "INVALID_EMAIL" => SubscriptionState::Undeliverable,
			"SPAM_COMPLAINT" | "USER_SUPPRESSED" => {
				SubscriptionState::Suppressed
			}
			_ => SubscriptionState::Unknown(self.reason.clone()),
		}
	}
}

impl WireProfile {
	fn marketing(&self) -> Option<&WireEmailMarketing> {
		self.attributes
			.subscriptions
			.as_ref()
			.and_then(|held| held.email.as_ref()?.marketing.as_ref())
	}

	/// The last thing keeping mail from it, of the whole account.
	pub fn suppressed(&self) -> Option<&WireSuppression> {
		self.marketing()?
			.suppression
			.iter()
			.flatten()
			.max_by_key(|held| held.timestamp)
	}

	/// The last thing keeping one list's mail from it.
	pub fn suppressed_from(&self, list: &str) -> Option<&WireSuppression> {
		self.marketing()?
			.list_suppressions
			.iter()
			.flatten()
			.filter(|held| held.list_id.as_deref() == Some(list))
			.max_by_key(|held| held.timestamp)
	}

	/// Whether it may be mailed as one of `list`, and since when that is so.
	///
	/// Consent is the account's and never a list's, so one who gave it and is
	/// not on the list has not subscribed to it.
	pub fn state(
		&self,
		list: &str,
		is_member: bool,
	) -> (SubscriptionState, Option<Timestamp>) {
		let suppressed =
			self.suppressed().or_else(|| self.suppressed_from(list));
		if let Some(held) = suppressed {
			return (held.state(), Some(held.timestamp));
		}
		let Some(marketing) = self.marketing() else {
			// it was asked for, and is no agreement where it is not told
			return (SubscriptionState::Unknown("untold".into()), None);
		};
		let state = match marketing.consent.as_str() {
			"UNSUBSCRIBED" => SubscriptionState::Unsubscribed,
			"SUBSCRIBED" if is_member => SubscriptionState::Subscribed,
			"SUBSCRIBED" | "NEVER_SUBSCRIBED" => {
				SubscriptionState::NotSubscribed
			}
			_ => SubscriptionState::Unknown(marketing.consent.clone()),
		};
		(state, marketing.last_updated)
	}
}

/// A campaign, by `GET /campaigns`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCampaign {
	pub id: SmolStr,
	pub attributes: WireCampaignAttributes,
	#[serde(default)]
	pub relationships: WireCampaignRelationships,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCampaignAttributes {
	pub definition: WireCampaignDefinition,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCampaignDefinition {
	#[serde(default)]
	pub name: Option<SmolStr>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub(crate) struct WireCampaignRelationships {
	campaign_messages: WireRelated,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
struct WireRelated {
	data: Vec<WireRelatedId>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireRelatedId {
	id: SmolStr,
}

/// A message or an audience of a campaign, which a request for one includes.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(crate) enum WireCampaignPart {
	CampaignMessage {
		id: SmolStr,
		attributes: WireMessageAttributes,
	},
	CampaignAudience {
		attributes: WireAudienceAttributes,
	},
	#[serde(other)]
	Other,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMessageAttributes {
	definition: WireMessageDefinition,
}

#[derive(Debug, Clone, Deserialize)]
struct WireMessageDefinition {
	status: Option<SmolStr>,
	#[serde(default)]
	send_options: Option<WireSendOptions>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireSendOptions {
	#[serde(default, deserialize_with = "nullable_time")]
	send_time: Option<Timestamp>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAudienceAttributes {
	pub definition: WireAudienceDefinition,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAudienceDefinition {
	/// Lists and segments alike.
	#[serde(default)]
	pub included: Option<Vec<SmolStr>>,
}

impl WireCampaign {
	fn messages<'a>(
		&'a self,
		parts: &'a [WireCampaignPart],
	) -> impl Iterator<Item = &'a WireMessageDefinition> {
		parts.iter().filter_map(|part| match part {
			WireCampaignPart::CampaignMessage { id, attributes }
				if self
					.relationships
					.campaign_messages
					.data
					.iter()
					.any(|message| message.id == *id) =>
			{
				Some(&attributes.definition)
			}
			_ => None,
		})
	}

	/// The first of its messages to go out.
	pub fn send_time(&self, parts: &[WireCampaignPart]) -> Option<Timestamp> {
		self.messages(parts)
			.filter_map(|message| message.send_options.as_ref()?.send_time)
			.min()
	}

	/// A campaign has no state but its messages', of which any may be on its
	/// way as another waits.
	fn state(&self, parts: &[WireCampaignPart]) -> CampaignState {
		const KNOWN: [&str; 5] =
			["draft", "scheduled", "sending", "sent", "cancelled"];
		let held = self
			.messages(parts)
			.map(|message| message.status.as_deref().unwrap_or("untold"))
			.collect::<Vec<_>>();
		if let Some(other) = held.iter().find(|held| !KNOWN.contains(held)) {
			return CampaignState::Unknown((*other).into());
		}
		let is_any = |status: &str| held.contains(&status);
		if is_any("sending") || is_any("sent") && is_any("scheduled") {
			CampaignState::Sending
		} else if is_any("sent") {
			CampaignState::Sent
		} else if is_any("scheduled") {
			CampaignState::Scheduled
		} else if is_any("cancelled") {
			CampaignState::Canceled
		} else {
			CampaignState::Draft
		}
	}

	pub fn read(&self, parts: &[WireCampaignPart]) -> Result<Campaign> {
		Campaign {
			id: CampaignId::parse(&self.id)?,
			name: self
				.attributes
				.definition
				.name
				.clone()
				.filter(|name| !name.is_empty())
				.unwrap_or_else(|| self.id.clone()),
			state: self.state(parts),
		}
		.xok()
	}
}

/// A metric, by `GET /metrics`.
#[derive(Deserialize)]
pub(crate) struct WireMetric {
	pub id: SmolStr,
}

/// How a campaign did, by `POST /campaign-values-reports`.
#[derive(Deserialize)]
pub(crate) struct WireReport {
	attributes: WireReportAttributes,
}

#[derive(Deserialize)]
struct WireReportAttributes {
	results: Vec<WireReportResult>,
}

/// Of one message on one channel.
#[derive(Deserialize)]
struct WireReportResult {
	statistics: WireStatistics,
}

/// Each null on a channel that has none, ie the opens of a text.
#[derive(Deserialize)]
struct WireStatistics {
	recipients: Option<f64>,
	opens_unique: Option<f64>,
	clicks: Option<f64>,
	unsubscribe_uniques: Option<f64>,
	bounced: Option<f64>,
}

impl WireReport {
	/// The statistics above.
	pub const STATISTICS: [&'static str; 5] = [
		"recipients",
		"opens_unique",
		"clicks",
		"unsubscribe_uniques",
		"bounced",
	];

	/// Every message together.
	pub fn read(self) -> CampaignReport {
		let sum = |of: fn(&WireStatistics) -> Option<f64>| {
			self.attributes
				.results
				.iter()
				.filter_map(|result| of(&result.statistics))
				.sum::<f64>() as u64
		};
		CampaignReport {
			recipients: sum(|held| held.recipients),
			unique_opens: sum(|held| held.opens_unique),
			clicks: sum(|held| held.clicks),
			unsubscribed: sum(|held| held.unsubscribe_uniques),
			bounced: sum(|held| held.bounced),
		}
	}
}

/// How far a job Klaviyo does in its own time has come.
#[derive(Deserialize)]
pub(crate) struct WireJob {
	pub attributes: WireJobAttributes,
}

#[derive(Deserialize)]
pub(crate) struct WireJobAttributes {
	pub status: SmolStr,
}

/// How many a campaign would reach, by
/// `GET /campaign-recipient-estimations/{id}`.
#[derive(Deserialize)]
pub(crate) struct WireEstimation {
	pub attributes: WireEstimationAttributes,
}

#[derive(Deserialize)]
pub(crate) struct WireEstimationAttributes {
	pub estimated_recipient_count: u64,
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn profile(marketing: Json) -> WireProfile {
		serde_json::from_value(json!({
			"id": "p1",
			"attributes": {
				"email": "ada@example.com",
				"subscriptions": { "email": { "marketing": marketing } },
			},
		}))
		.unwrap()
	}

	/// What was asked last of the whole account comes before what one list was,
	/// and either before a consent.
	#[beet::test]
	fn puts_a_refusal_first() {
		let time = "2026-02-21T20:07:38.123456+00:00";
		let held = |consent: &str, whole: Json, listed: Json| {
			profile(json!({
				"consent": consent, "last_updated": null,
				"suppression": whole, "list_suppressions": listed,
			}))
		};
		let listed = json!([
			{ "list_id": "L1", "reason": "UNSUBSCRIBE", "timestamp": time },
		]);
		let bounced = json!([{ "reason": "HARD_BOUNCE", "timestamp": time }]);
		for (profile, is_member, state) in [
			(
				held("SUBSCRIBED", json!([]), listed.clone()),
				true,
				SubscriptionState::Unsubscribed,
			),
			(
				held("SUBSCRIBED", bounced, listed.clone()),
				true,
				SubscriptionState::Undeliverable,
			),
			(
				held("SUBSCRIBED", json!([]), json!([])),
				true,
				SubscriptionState::Subscribed,
			),
			(
				held("SUBSCRIBED", json!([]), json!([])),
				false,
				SubscriptionState::NotSubscribed,
			),
			(
				held("UNSUBSCRIBED", json!([]), json!(null)),
				false,
				SubscriptionState::Unsubscribed,
			),
		] {
			profile.state("L1", is_member).0.xpect_eq(state);
		}
		// another list's refusal is not this one's
		held("SUBSCRIBED", json!([]), listed)
			.state("L2", true)
			.0
			.xpect_eq(SubscriptionState::Subscribed);
	}

	/// What the schema lets be null is read, and never as a yes.
	#[beet::test]
	fn reads_what_may_be_null() {
		for subscriptions in [
			json!({ "email": null }),
			json!({ "email": { "marketing": null } }),
		] {
			serde_json::from_value::<WireProfile>(json!({
				"id": "p1",
				"attributes": {
					"email": "ada@example.com",
					"subscriptions": subscriptions,
				},
			}))
			.unwrap()
			.state("L1", true)
			.0
			.xpect_eq(SubscriptionState::Unknown("untold".into()));
		}
		serde_json::from_value::<WireList>(
			json!({ "id": "L1", "attributes": { "name": null } }),
		)
		.unwrap()
		.attributes
		.name
		.xpect_none();
		serde_json::from_value::<WireAudienceDefinition>(
			json!({ "included": null }),
		)
		.unwrap()
		.included
		.xpect_none();
		serde_json::from_value::<WireCampaignPart>(json!({
			"type": "campaign-message", "id": "m1",
			"attributes": { "definition": { "status": null } },
		}))
		.unwrap();
	}

	/// A campaign partly gone out is on its way.
	#[beet::test]
	fn folds_the_messages_of_a_campaign() {
		let state = |statuses: &[&str]| {
			let ids = (0..statuses.len())
				.map(
					|index| json!({ "type": "campaign-message", "id": format!("m{index}") }),
				)
				.collect::<Vec<_>>();
			let campaign = serde_json::from_value::<WireCampaign>(json!({
				"id": "c1",
				"attributes": { "definition": { "name": "News" } },
				"relationships": { "campaign-messages": { "data": ids } },
			}))
			.unwrap();
			let parts = statuses
				.iter()
				.enumerate()
				.map(|(index, status)| {
					serde_json::from_value(json!({
						"type": "campaign-message", "id": format!("m{index}"),
						"attributes": { "definition": { "status": status } },
					}))
					.unwrap()
				})
				.collect::<Vec<_>>();
			campaign.state(&parts)
		};
		state(&["draft"]).xpect_eq(CampaignState::Draft);
		state(&["sent", "scheduled"]).xpect_eq(CampaignState::Sending);
		state(&["sent", "cancelled"]).xpect_eq(CampaignState::Sent);
		state(&["draft", "scheduled"]).xpect_eq(CampaignState::Scheduled);
		state(&["cancelled"]).xpect_eq(CampaignState::Canceled);
		state(&["sent", "paused"])
			.xpect_eq(CampaignState::Unknown("paused".into()));
	}

	/// A page goes on by its cursor alone, whatever host its link names.
	#[beet::test]
	fn goes_on_by_a_cursor() {
		let next = |next: Json| {
			serde_json::from_value::<WirePage<WireMetric>>(
				json!({ "data": [], "links": { "next": next } }),
			)
			.unwrap()
			.next()
		};
		next(json!(null)).unwrap().xpect_none();
		next(json!(
			"https://a.klaviyo.com/api/profiles/?page%5Bcursor%5D=bmV4dDo6aWQ6Ok43dW1iVw"
		))
		.unwrap()
		.xpect_eq(Some("bmV4dDo6aWQ6Ok43dW1iVw".into()));
		next(json!("https://a.klaviyo.com/api/profiles/")).xpect_err();
	}
}
