//! What Klaviyo does beside its contracts: a campaign sent.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// Send a campaign written in Klaviyo to everyone it is addressed to, as its
/// own schedule says, which nothing takes back. One scheduled, sending or sent
/// already is answered as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn KlaviyoSendCampaign(
	/// The campaign's id.
	#[param(path)]
	campaign: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let campaign = ProductMount::own_of::<KlaviyoClient>(&cx.caller)
		.await?
		.send_campaign(&CampaignId::parse(&campaign)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &campaign)
}

impl KlaviyoSendCampaign {
	/// Which campaign a call would send, to how many of whom, for whoever is
	/// asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let campaign =
			CampaignId::parse(&Verb::argument(&cx.input, "campaign")?)?;
		let client = ProductMount::own_of::<KlaviyoClient>(&cx.caller).await?;
		let action = "read campaign";
		// 1. what, and to whom
		let held = client
			.campaign(action, &campaign, "campaign-messages,campaign-audiences")
			.await?;
		let name = held.data.read(&held.included)?.name;
		let mut groups = Vec::<String>::new();
		for part in &held.included {
			let WireCampaignPart::CampaignAudience { attributes } = part else {
				continue;
			};
			for id in attributes.definition.included.iter().flatten() {
				let group = client.group_name(action, id).await?;
				let group = format!("`{}`", group.as_ref().unwrap_or(id));
				if !groups.contains(&group) {
					groups.push(group);
				}
			}
		}
		let groups = match groups.is_empty() {
			true => "an audience Klaviyo does not name".into(),
			false => groups.join(", "),
		};
		// 2. how many
		let count = match client.recipients(&campaign).await? {
			Some(count) => format!("about {count} people"),
			None => "a number of people Klaviyo does not say".into(),
		};
		format!("`{name}`, to {count} of {groups}").xok()
	}
}

impl KlaviyoClient {
	/// What a list or a segment is called, `None` where it is gone or has no
	/// name.
	async fn group_name(
		&self,
		action: &'static str,
		id: &str,
	) -> Result<Option<SmolStr>> {
		for collection in ["lists", "segments"] {
			let request = Request::get(Self::path(collection, &[id])?);
			let answer = self.api.send(action, request, Resend::Safe).await;
			if let Some(response) = Self::found(answer)? {
				return response
					.json::<WireDocument<WireList>>()?
					.data
					.attributes
					.name
					.xok();
			}
		}
		None.xok()
	}

	/// How many a campaign would reach, counted now, `None` where the count is
	/// not to be had.
	async fn recipients(&self, campaign: &CampaignId) -> Result<Option<u64>> {
		const TRIES: usize = 5;
		let action = "count recipients";
		let ask = async |collection: &str| {
			let request =
				Request::get(Self::path(collection, &[campaign.as_str()])?);
			Self::found(self.api.send(action, request, Resend::Safe).await)
		};
		// 1. counted again, since the last count may be of long ago
		let job = json!({
			"type": "campaign-recipient-estimation-job",
			"id": campaign.as_str(),
		});
		let request = Self::document(
			Request::post("campaign-recipient-estimation-jobs"),
			&job,
		)?;
		self.api.send(action, request, Resend::Safe).await?;
		for _ in 0..TRIES {
			let is_done =
				match ask("campaign-recipient-estimation-jobs").await? {
					Some(job) => {
						let job = job.json::<WireDocument<WireJob>>()?;
						job.data.attributes.status == "complete"
					}
					None => false,
				};
			if is_done {
				// 2. and read
				return ask("campaign-recipient-estimations")
					.await?
					.map(|count| count.json::<WireDocument<WireEstimation>>())
					.transpose()?
					.map(|count| {
						count.data.attributes.estimated_recipient_count
					})
					.xok();
			}
			time_ext::sleep_secs(1).await;
		}
		None.xok()
	}

	/// Whether a send was asked for already, which a campaign does not show
	/// until it is taken up.
	async fn is_send_asked(
		&self,
		action: &'static str,
		campaign: &CampaignId,
	) -> Result<bool> {
		let request = Request::get(Self::path("campaign-send-jobs", &[
			campaign.as_str(),
		])?);
		let answer = self.api.send(action, request, Resend::Safe).await;
		match Self::found(answer)? {
			Some(job) => {
				let job = job.json::<WireDocument<WireJob>>()?;
				// one canceled may have gone back to a draft
				(job.data.attributes.status != "cancelled").xok()
			}
			None => false.xok(),
		}
	}

	pub(crate) async fn send_campaign(
		&self,
		campaign: &CampaignId,
	) -> Result<Campaign> {
		let action = "send campaign";
		let read = async || -> Result<Campaign> {
			let held =
				self.campaign(action, campaign, "campaign-messages").await?;
			held.data.read(&held.included)
		};
		// 1. never a second time
		let held = read().await?;
		match &held.state {
			CampaignState::Draft => {}
			CampaignState::Scheduled
			| CampaignState::Sending
			| CampaignState::Sent => return held.xok(),
			state => {
				return Err(Self::invalid(
					action,
					format!("only a draft can be sent, and it is {state:?}"),
				));
			}
		}
		let sending = Campaign {
			state: CampaignState::Sending,
			..held
		};
		if self.is_send_asked(action, campaign).await? {
			return sending.xok();
		}
		// 2. once
		let job = json!({
			"type": "campaign-send-job",
			"id": campaign.as_str(),
		});
		let request =
			Self::document(Request::post("campaign-send-jobs"), &job)?;
		self.api
			.send(action, request, Resend::Once {
				look: "look for it under Campaigns, sending or sent",
			})
			.await?;
		// 3. as it stands now, which may be a draft until the job is taken up
		match read().await {
			Ok(sent) if sent.state != CampaignState::Draft => sent.xok(),
			// it was sent, whatever became of this read
			_ => sending.xok(),
		}
	}
}
