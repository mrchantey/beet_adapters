//! What Campaign Monitor does beside its contract: a campaign sent.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Send a draft written in Campaign Monitor to everyone it is addressed to, now,
/// which nothing takes back and may be charged for. One scheduled or sent
/// already is answered as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CampaignMonitorSendCampaign(
	/// The campaign's id.
	#[param(path)]
	campaign: SmolStr,
	/// The address told once it is sent, or up to five with commas between.
	#[param]
	confirm: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let campaign = ProductMount::own_of::<CampaignMonitorClient>(&cx.caller)
		.await?
		.send_campaign(&CampaignId::parse(&campaign)?, &confirm)
		.await?;
	MediaBytes::serialize(MediaType::Json, &campaign)
}

impl CampaignMonitorSendCampaign {
	/// Which campaign a call would send, to how many of whom, for whoever is
	/// asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let campaign =
			CampaignId::parse(&Verb::argument(&cx.input, "campaign")?)?;
		let client =
			ProductMount::own_of::<CampaignMonitorClient>(&cx.caller).await?;
		let name = client.campaign("read campaign", &campaign).await?.name;
		let (groups, count) = client.recipients(&campaign).await?;
		match groups.is_empty() {
			true => format!("`{name}`, which is addressed to nobody"),
			// somebody may be in two of them
			false => {
				format!("`{name}`, to at most {count} people of {groups}")
			}
		}
		.xok()
	}
}

impl CampaignMonitorClient {
	/// The lists and segments a campaign is addressed to, and how many are in
	/// them.
	async fn recipients(&self, campaign: &CampaignId) -> Result<(String, u64)> {
		let action = "count recipients";
		let url =
			Self::path("campaigns", &[campaign.as_str(), "listsandsegments"])?;
		let WireRecipients { lists, segments } =
			self.read(action, Request::get(url)).await?.json()?;
		let mut names = Vec::new();
		let mut count = 0;
		for list in lists {
			let url = Self::path("lists", &[&list.id, "stats"])?;
			count += self
				.read(action, Request::get(url))
				.await?
				.json::<WireListStats>()?
				.total_active_subscribers;
			names.push(format!("`{}`", list.name));
		}
		for segment in segments {
			let url = Self::path("segments", &[&segment.id])?;
			count += self
				.read(action, Request::get(url))
				.await?
				.json::<WireSegment>()?
				.active_subscribers;
			names.push(format!("`{}`", segment.title));
		}
		(names.join(", "), count).xok()
	}

	pub(crate) async fn send_campaign(
		&self,
		campaign: &CampaignId,
		confirm: &str,
	) -> Result<Campaign> {
		let action = "send campaign";
		// 1. never a second time
		let held = self.campaign(action, campaign).await?;
		if held.state != CampaignState::Draft {
			return held.xok();
		}
		// 2. once
		let url = Self::path("campaigns", &[campaign.as_str(), "send"])?;
		let request = Request::post(url).with_json_body(&json!({
			"ConfirmationEmail": confirm,
			"SendDate": "Immediately",
		}))?;
		self.api
			.send(action, request, Resend::Once {
				look: "look for it among those sent",
			})
			.await?;
		// 3. as it stands now
		match self.campaign(action, campaign).await {
			Ok(sent) if sent.state != CampaignState::Draft => sent,
			// it was sent, whatever became of this read
			_ => Campaign {
				state: CampaignState::Sending,
				..held
			},
		}
		.xok()
	}
}
