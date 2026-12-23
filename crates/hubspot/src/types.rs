//! What the API sends, by its
//! [reference](https://developers.hubspot.com/docs/api-reference/latest/overview).
//! A field every record has is required, so a reply that is not one is an error
//! and never an empty record.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// A time, or null.
fn nullable_time<'de, D: serde::Deserializer<'de>>(
	deserializer: D,
) -> core::result::Result<Option<Timestamp>, D::Error> {
	Option::<SmolStr>::deserialize(deserializer)?
		.map(|text| {
			Timestamp::parse_iso8601(&text)
				.or_else(|| Timestamp::parse_rfc3339(&text))
				.ok_or_else(|| serde::de::Error::custom("a time is no time"))
		})
		.transpose()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAccount {
	pub portal_id: u64,
	#[serde(default)]
	pub portal_name: Option<SmolStr>,
}

/// Every listing, a page of it where it has pages.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub results: Vec<T>,
	#[serde(default)]
	paging: Option<WirePaging>,
}

#[derive(Deserialize)]
struct WirePaging {
	#[serde(default)]
	next: Option<WireNext>,
}

#[derive(Deserialize)]
struct WireNext {
	after: SmolStr,
}

impl<T> WirePage<T> {
	/// Where the next page goes on, `None` at the last.
	pub fn next(&self) -> Option<PageCursor> {
		let next = self.paging.as_ref()?.next.as_ref()?;
		PageCursor::new(next.after.clone()).xsome()
	}
}

// ---- contacts ----

/// A contact, with those of its properties that were asked for.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireContact {
	pub id: SmolStr,
	/// Each a string, whatever its type, or null.
	pub properties: BTreeMap<SmolStr, Option<SmolStr>>,
	pub archived: bool,
	#[serde(deserialize_with = "nullable_time")]
	pub updated_at: Option<Timestamp>,
}

/// What an account keeps of each contact, one property of it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProperty {
	pub name: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	/// "true for default object properties built into HubSpot".
	#[serde(default)]
	pub hubspot_defined: bool,
}

// ---- subscriptions ----

/// A subscription type.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDefinition {
	pub id: SmolStr,
	pub name: SmolStr,
	pub is_active: bool,
}

/// What one address said of one subscription type.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireStatus {
	pub subscription_id: u64,
	pub status: SmolStr,
	#[serde(default)]
	pub business_unit_id: Option<u64>,
	#[serde(deserialize_with = "nullable_time")]
	pub timestamp: Option<Timestamp>,
	/// What writing it did.
	#[serde(default)]
	pub set_status_success_reason: Option<SmolStr>,
}

/// What one address said of everything an account, or one brand of it, sends.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireWideStatus {
	pub status: SmolStr,
	pub wide_status_type: SmolStr,
	#[serde(default)]
	pub business_unit_id: Option<u64>,
	#[serde(deserialize_with = "nullable_time")]
	pub timestamp: Option<Timestamp>,
}

impl WireStatus {
	pub const SUBSCRIBED: &'static str = "SUBSCRIBED";
	pub const UNSUBSCRIBED: &'static str = "UNSUBSCRIBED";
	/// Somebody who had unsubscribed is subscribed again.
	pub const RESUBSCRIBED: &'static str = "RESUBSCRIBE_OCCURRED";
}

impl WireWideStatus {
	/// Whether it keeps this subscription type from being sent.
	pub fn is_out(&self, status: &WireStatus) -> bool {
		self.status == WireStatus::UNSUBSCRIBED
			&& (self.wide_status_type != "BUSINESS_UNIT_WIDE"
				|| self.business_unit_id == status.business_unit_id)
	}
}

// ---- marketing emails ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireEmail {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
	pub state: SmolStr,
	/// "the email is scheduled for".
	#[serde(default, deserialize_with = "nullable_time")]
	publish_date: Option<Timestamp>,
	#[serde(default, deserialize_with = "nullable_time")]
	published_at: Option<Timestamp>,
	#[serde(default)]
	pub stats: Option<WireStatistics>,
}

#[derive(Deserialize)]
pub(crate) struct WireStatistics {
	pub counters: HashMap<SmolStr, u64>,
}

impl WireEmail {
	/// By its [states](https://developers.hubspot.com/docs/api-reference/latest/marketing/marketing-emails/emails/get-email),
	/// two of which are one or the other by the time. One a workflow, a form or
	/// a feed sends again and again is never `Sent`.
	pub fn state(&self, now: Timestamp) -> CampaignState {
		match self.state.as_str() {
			state if state.contains("DRAFT") => CampaignState::Draft,
			"SCHEDULED" | "SCHEDULED_AB" => CampaignState::Scheduled,
			"PRE_PROCESSING" | "PROCESSING" => CampaignState::Sending,
			"PUBLISHED"
			| "PUBLISHED_AB"
			| "PUBLISHED_AB_VARIANT"
			| "LOSER_AB_VARIANT" => CampaignState::Sent,
			state @ ("PUBLISHED_OR_SCHEDULED" | "SCHEDULED_OR_PUBLISHED") => {
				match self.publish_date.or(self.published_at) {
					Some(time) if time > now => CampaignState::Scheduled,
					Some(_) => CampaignState::Sent,
					None => CampaignState::Unknown(state.into()),
				}
			}
			state => CampaignState::Unknown(state.into()),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_an_email_state() {
		let state = |state: &str, published: &str| {
			serde_json::from_str::<WireEmail>(&format!(
				r#"{{ "id": "1", "state": "{state}", "publishDate": {published} }}"#
			))
			.unwrap()
			.state(Timestamp::parse_iso8601("2026-07-01T00:00:00Z").unwrap())
		};
		let either = "PUBLISHED_OR_SCHEDULED";
		state(either, r#""2026-07-02T00:00:00Z""#)
			.xpect_eq(CampaignState::Scheduled);
		state(either, r#""2026-06-30T00:00:00Z""#)
			.xpect_eq(CampaignState::Sent);
		state(either, "null").xpect_eq(CampaignState::Unknown(either.into()));
		state("AUTOMATED_DRAFT", "null").xpect_eq(CampaignState::Draft);
		state("AUTOMATED", "null")
			.xpect_eq(CampaignState::Unknown("AUTOMATED".into()));
	}

	/// One brand's opt out is of its own subscription types.
	#[beet::test]
	fn keeps_brands_apart() {
		let status = serde_json::from_str::<WireStatus>(
			r#"{ "subscriptionId": 1, "status": "SUBSCRIBED",
				"businessUnitId": 41857, "timestamp": null }"#,
		)
		.unwrap();
		let is_out = |kind: &str, brand: u64| {
			serde_json::from_str::<WireWideStatus>(&format!(
				r#"{{ "status": "UNSUBSCRIBED", "wideStatusType": "{kind}",
				"businessUnitId": {brand}, "timestamp": null }}"#
			))
			.unwrap()
			.is_out(&status)
		};
		is_out("PORTAL_WIDE", 0).xpect_true();
		is_out("BUSINESS_UNIT_WIDE", 41857).xpect_true();
		is_out("BUSINESS_UNIT_WIDE", 0).xpect_false();
	}
}
