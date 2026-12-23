//! What the API sends, by [its reference](https://www.campaignmonitor.com/api/v3-3/).
//! A field every record has is required, so a reply that is not one is an error
//! and never an empty record.
use crate::zone::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Of `GET /clients`.
#[derive(Deserialize)]
pub(crate) struct WireClient {
	#[serde(rename = "ClientID")]
	pub id: SmolStr,
	#[serde(rename = "Name")]
	pub name: SmolStr,
}

/// `GET /clients/{clientid}`, which holds a key of the client's own too, never
/// read here.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireClientDetails {
	pub basic_details: WireBasicDetails,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireBasicDetails {
	pub time_zone: SmolStr,
}

/// Of `GET /clients/{clientid}/lists`.
#[derive(Deserialize)]
pub(crate) struct WireList {
	#[serde(rename = "ListID")]
	pub id: SmolStr,
	#[serde(rename = "Name")]
	pub name: SmolStr,
}

/// `GET /lists/{listid}`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireListDetails {
	pub title: SmolStr,
	pub confirmed_opt_in: bool,
}

/// `GET /lists/{listid}/stats`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireListStats {
	pub total_active_subscribers: u64,
}

/// `GET /segments/{segmentid}`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSegment {
	pub active_subscribers: u64,
}

/// A page of anything, by `page` and `pagesize`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WirePage<T> {
	pub results: Vec<T>,
	pub page_number: u64,
	pub number_of_pages: u64,
}

impl<T> WirePage<T> {
	/// The most there may be of one.
	pub const SIZE: &'static str = "1000";

	/// The number of the page after this one.
	pub fn next(&self) -> Option<u64> {
		(self.page_number < self.number_of_pages)
			.then_some(self.page_number + 1)
	}
}

/// Somebody a list knows, by `GET /subscribers/{listid}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSubscriber {
	pub email_address: SmolStr,
	pub state: SmolStr,
	/// When they came to be so, by the client's wall clock.
	pub date: SmolStr,
	/// `Yes`, `No` or empty, told only where asked for.
	#[serde(default)]
	pub consent_to_track: Option<SmolStr>,
}

impl WireSubscriber {
	/// Where a list keeps those in each state, those who may be mailed first,
	/// so one who leaves as they are read is told of again and last.
	pub const LISTINGS: [&'static str; 5] = [
		"active",
		"unconfirmed",
		"unsubscribed",
		"bounced",
		"deleted",
	];

	pub fn state(&self) -> SubscriptionState {
		match self.state.as_str() {
			"Active" => SubscriptionState::Subscribed,
			"Unconfirmed" => SubscriptionState::Pending,
			"Unsubscribed" => SubscriptionState::Unsubscribed,
			"Bounced" => SubscriptionState::Undeliverable,
			"Deleted" => SubscriptionState::Removed,
			other => SubscriptionState::Unknown(other.into()),
		}
	}

	/// The time left out where nobody knows the client's zone.
	pub fn read(self, zone: Option<&ClientZone>) -> Result<Subscription> {
		Subscription {
			state: self.state(),
			changed: zone.map(|zone| zone.time(&self.date)).transpose()?,
			email: self.email_address,
		}
		.xok()
	}
}

/// Of `GET /clients/{clientid}/listsforemail`.
#[derive(Deserialize)]
pub(crate) struct WireEmailList {
	#[serde(rename = "ListID")]
	pub id: SmolStr,
}

/// Of `GET /clients/{clientid}/suppressionlist`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSuppression {
	pub email_address: SmolStr,
	pub suppression_reason: SmolStr,
	pub date: SmolStr,
}

impl WireSuppression {
	/// By [why it is there](https://help.campaignmonitor.com/articles/Knowledge/suppression-list).
	pub fn state(&self) -> SubscriptionState {
		match self.suppression_reason.as_str() {
			"Unsubscribed" => SubscriptionState::Unsubscribed,
			"Bounced" => SubscriptionState::Undeliverable,
			// `Marked as Spam`, `Suppressed` by hand, or `Reason Unavailable`
			_ => SubscriptionState::Suppressed,
		}
	}
}

/// A campaign, by whichever of three listings holds it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCampaign {
	#[serde(rename = "CampaignID")]
	pub id: SmolStr,
	#[serde(rename = "Name")]
	pub name: SmolStr,
	/// Of a draft and of one scheduled.
	#[serde(rename = "DateCreated", default)]
	pub created: Option<SmolStr>,
}

impl WireCampaign {
	pub fn read(self, state: CampaignState) -> Result<Campaign> {
		Campaign {
			id: CampaignId::parse(&self.id)?,
			name: self.name,
			state,
		}
		.xok()
	}
}

/// How a campaign did, by `GET /campaigns/{campaignid}/summary`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSummary {
	pub name: SmolStr,
	recipients: u64,
	unique_opened: u64,
	clicks: u64,
	unsubscribed: u64,
	bounced: u64,
}

impl WireSummary {
	pub fn read(self) -> CampaignReport {
		CampaignReport {
			recipients: self.recipients,
			unique_opens: self.unique_opened,
			clicks: self.clicks,
			unsubscribed: self.unsubscribed,
			bounced: self.bounced,
		}
	}
}

/// Whom a campaign is to, by `GET /campaigns/{campaignid}/listsandsegments`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireRecipients {
	pub lists: Vec<WireList>,
	pub segments: Vec<WireRecipientSegment>,
}

#[derive(Deserialize)]
pub(crate) struct WireRecipientSegment {
	#[serde(rename = "SegmentID")]
	pub id: SmolStr,
	#[serde(rename = "Title")]
	pub title: SmolStr,
}

/// Of `GET /lists/{listid}/webhooks`.
#[derive(Deserialize)]
pub(crate) struct WireWebhook {
	#[serde(rename = "WebhookID")]
	pub id: SmolStr,
	#[serde(rename = "Url")]
	pub url: SmolStr,
}
