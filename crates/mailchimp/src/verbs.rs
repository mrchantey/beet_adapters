//! What Mailchimp does beside its contracts: a campaign sent.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Send a campaign written in Mailchimp to everyone it is addressed to, which
/// nothing takes back. One sending or sent already is answered as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailchimpSendCampaign(
	/// The campaign's id.
	#[param(path)]
	campaign: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let campaign = ProductMount::own_of::<MailchimpClient>(&cx.caller)
		.await?
		.send_campaign(&CampaignId::parse(&campaign)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &campaign)
}

impl MailchimpSendCampaign {
	/// Which campaign a call would send, to how many of which audience, for
	/// whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let campaign =
			CampaignId::parse(&Verb::argument(&cx.input, "campaign")?)?;
		let held = ProductMount::own_of::<MailchimpClient>(&cx.caller)
			.await?
			.campaign("read campaign", &campaign)
			.await?;
		let WireRecipients {
			list_name,
			recipient_count,
		} = held.recipients.clone();
		let audience = match list_name {
			Some(name) => format!("the audience `{name}`"),
			None => "an audience Mailchimp does not name".into(),
		};
		let count = match recipient_count {
			Some(count) => format!("{count} people"),
			None => "a number of people Mailchimp does not say".into(),
		};
		format!("`{}`, to {count} of {audience}", held.read()?.name).xok()
	}
}

impl MailchimpClient {
	pub(crate) async fn send_campaign(
		&self,
		campaign: &CampaignId,
	) -> Result<Campaign> {
		let action = "send campaign";
		// 1. never a second time
		let held = self.campaign(action, campaign).await?.read()?;
		if matches!(held.state, CampaignState::Sending | CampaignState::Sent) {
			return held.xok();
		}
		// 2. once
		let url = Url::parse("campaigns")?
			.push(campaign.as_str())
			.push("actions")
			.push("send");
		self.api
			.send(action, Request::post(url), Resend::Once {
				look: "look for it under Campaigns, sending or sent",
			})
			.await?;
		// 3. as it stands now, a campaign of a feed keeping to its schedule
		match self.campaign(action, campaign).await {
			Ok(sent) => sent.read(),
			// it was sent, whatever became of this read
			Err(_) => Campaign {
				state: CampaignState::Sending,
				..held
			}
			.xok(),
		}
	}
}
