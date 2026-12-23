//! What the Marketing API sends, by
//! [its schema](https://api.mailchimp.com/schema/openapi/OpenAPI.json?expand).
//! A field every record has is required, so a reply that is not one is an error
//! and never an empty record.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// Where a listing goes on, by how many came before.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Offset(pub u64);

impl Offset {
	/// How many are asked for at once.
	pub const PAGE: u64 = 100;

	/// Where `page` says to go on, the start for `None`.
	pub fn read(page: Option<&PageCursor>) -> Result<Self> {
		let Some(page) = page else {
			return Self::default().xok();
		};
		match page.as_str().parse() {
			Ok(passed) => Self(passed).xok(),
			Err(_) => {
				bevybail!("`{}` is no page of Mailchimp's", page.as_str())
			}
		}
	}

	/// The page of `request` from here, each field of `fields` and no other.
	pub fn ask(self, request: Request, fields: &str) -> Request {
		request
			.with_param("count", &Self::PAGE.to_string())
			.with_param("offset", &self.0.to_string())
			.with_param("fields", &format!("{fields},total_items"))
	}

	/// The page after one of `held` items, of `total` there are.
	pub fn next(self, held: usize, total: u64) -> Option<Self> {
		let passed = self.0 + held as u64;
		(held > 0 && passed < total).then_some(Self(passed))
	}

	pub fn cursor(self) -> PageCursor { PageCursor::new(self.0.to_string()) }
}

/// An audience, by `GET /lists`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireList {
	pub id: SmolStr,
	pub name: SmolStr,
	pub double_optin: bool,
}

#[derive(Deserialize)]
struct WireLists {
	lists: Vec<WireList>,
	total_items: u64,
}

impl WireList {
	/// Every audience of the account, which has few.
	pub async fn all(api: &ApiClient) -> Result<Vec<Self>> {
		const FIELDS: &str = "lists.id,lists.name,lists.double_optin";
		let mut found = Vec::new();
		let mut offset = Offset::default();
		loop {
			let request = offset.ask(Request::get("lists"), FIELDS);
			let page = api
				.send("list audiences", request, Resend::Safe)
				.await?
				.json::<WireLists>()?;
			let next = offset.next(page.lists.len(), page.total_items);
			found.extend(page.lists);
			match next {
				Some(next) => offset = next,
				None => return found.xok(),
			}
		}
	}
}

/// Somebody an audience knows, by `GET /lists/{list_id}/members`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMember {
	pub contact_id: SmolStr,
	/// Absent for one known by a phone alone.
	#[serde(default)]
	pub email_address: Option<SmolStr>,
	pub status: SmolStr,
	#[serde(default)]
	pub merge_fields: Option<BTreeMap<SmolStr, Value>>,
	#[serde(with = "timestamp_iso8601")]
	pub last_changed: Timestamp,
}

impl WireMember {
	pub const SUBSCRIBED: &'static str = "subscribed";
	pub const UNSUBSCRIBED: &'static str = "unsubscribed";
	pub const PENDING: &'static str = "pending";
	/// Known to the audience and never having agreed to be mailed.
	pub const TRANSACTIONAL: &'static str = "transactional";
	pub const ARCHIVED: &'static str = "archived";
	/// The fields above, as a member read alone names them.
	pub const FIELDS: [&'static str; 5] = [
		"contact_id",
		"email_address",
		"status",
		"merge_fields",
		"last_changed",
	];

	pub fn state(&self) -> SubscriptionState {
		match self.status.as_str() {
			Self::TRANSACTIONAL => SubscriptionState::NotSubscribed,
			Self::PENDING => SubscriptionState::Pending,
			Self::SUBSCRIBED => SubscriptionState::Subscribed,
			Self::UNSUBSCRIBED => SubscriptionState::Unsubscribed,
			"cleaned" => SubscriptionState::Undeliverable,
			Self::ARCHIVED => SubscriptionState::Removed,
			other => SubscriptionState::Unknown(other.into()),
		}
	}
}

/// A page of an audience's members.
#[derive(Deserialize)]
pub(crate) struct WireMembers {
	pub members: Vec<WireMember>,
	pub total_items: u64,
}

/// A field an audience defines for its members, by
/// `GET /lists/{list_id}/merge-fields`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMergeField {
	pub tag: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireMergeFields {
	pub merge_fields: Vec<WireMergeField>,
	pub total_items: u64,
}

/// A campaign, by `GET /campaigns`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCampaign {
	pub id: SmolStr,
	pub status: SmolStr,
	#[serde(default)]
	pub settings: WireCampaignSettings,
	#[serde(default)]
	pub recipients: WireRecipients,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireCampaignSettings {
	/// What its author calls it.
	pub title: Option<SmolStr>,
	pub subject_line: Option<SmolStr>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireRecipients {
	pub list_name: Option<SmolStr>,
	pub recipient_count: Option<u64>,
}

#[derive(Deserialize)]
pub(crate) struct WireCampaigns {
	pub campaigns: Vec<WireCampaign>,
	pub total_items: u64,
}

impl WireCampaign {
	/// Its fields, as a campaign read alone names them.
	pub const FIELDS: [&'static str; 6] = [
		"id",
		"status",
		"settings.title",
		"settings.subject_line",
		"recipients.list_name",
		"recipients.recipient_count",
	];

	pub fn read(self) -> Result<Campaign> {
		let WireCampaignSettings {
			title,
			subject_line,
		} = self.settings;
		Campaign {
			name: [title, subject_line]
				.into_iter()
				.flatten()
				.find(|name| !name.is_empty())
				.unwrap_or_else(|| self.id.clone()),
			id: CampaignId::parse(&self.id)?,
			state: match self.status.as_str() {
				"save" => CampaignState::Draft,
				"schedule" => CampaignState::Scheduled,
				"sending" => CampaignState::Sending,
				"sent" => CampaignState::Sent,
				"canceled" => CampaignState::Canceled,
				_ => CampaignState::Unknown(self.status),
			},
		}
		.xok()
	}
}

/// How a campaign did, by `GET /reports/{campaign_id}`.
#[derive(Deserialize)]
pub(crate) struct WireReport {
	emails_sent: u64,
	unsubscribed: u64,
	opens: WireOpens,
	clicks: WireClicks,
	bounces: WireBounces,
}

#[derive(Deserialize)]
struct WireOpens {
	unique_opens: u64,
}

#[derive(Deserialize)]
struct WireClicks {
	clicks_total: u64,
}

#[derive(Deserialize)]
struct WireBounces {
	hard_bounces: u64,
	soft_bounces: u64,
	syntax_errors: u64,
}

impl WireReport {
	pub fn read(self) -> CampaignReport {
		let WireBounces {
			hard_bounces,
			soft_bounces,
			syntax_errors,
		} = self.bounces;
		CampaignReport {
			recipients: self.emails_sent,
			unique_opens: self.opens.unique_opens,
			clicks: self.clicks.clicks_total,
			unsubscribed: self.unsubscribed,
			bounced: hard_bounces + soft_bounces + syntax_errors,
		}
	}
}

/// A webhook of an audience, by `GET /lists/{list_id}/webhooks`.
#[derive(Deserialize)]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	pub url: SmolStr,
	/// Told once, as it is made.
	#[serde(default)]
	pub signing_secret: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireWebhooks {
	pub webhooks: Vec<WireWebhook>,
}

impl MailchimpClient {
	/// `fields`, each beneath `parent`.
	pub(crate) fn fields_of(parent: &str, fields: &[&str]) -> String {
		fields
			.iter()
			.map(|field| format!("{parent}.{field}"))
			.collect::<Vec<_>>()
			.join(",")
	}
}
