//! What a [`CampaignMonitorClient`] sent and is to send, kept in
//! [three listings](https://www.campaignmonitor.com/api/v3-3/clients/#getting-sent-campaigns),
//! none of which says a campaign's state.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl CampaignMonitorClient {
	/// Those not sent yet of one listing, which is answered whole, the newest
	/// first.
	async fn unsent(
		&self,
		action: &'static str,
		state: CampaignState,
	) -> Result<Vec<Campaign>> {
		let listing = match state {
			CampaignState::Draft => "drafts",
			_ => "scheduled",
		};
		let request = Request::get(self.beneath_client(listing).await?);
		let mut held = self
			.read(action, request)
			.await?
			.json::<Vec<WireCampaign>>()?;
		// a time written so sorts as text does
		held.sort_by(|left, right| right.created.cmp(&left.created));
		held.into_iter()
			.map(|campaign| campaign.read(state.clone()))
			.collect()
	}

	/// Those scheduled and the drafts ahead of the first page of those sent.
	pub(crate) async fn campaign_page(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<Campaign>> {
		let action = "list campaigns";
		let number = match &page {
			None => 1,
			Some(page) => page.as_str().parse::<u64>().map_err(|_| {
				bevyhow!("`{}` is no page of campaigns", page.as_str())
			})?,
		};
		let mut items = Vec::new();
		if page.is_none() {
			for state in [CampaignState::Scheduled, CampaignState::Draft] {
				items.extend(self.unsent(action, state).await?);
			}
		}
		let request = Request::get(self.beneath_client("campaigns").await?)
			.with_param("page", &number.to_string())
			.with_param("pagesize", WirePage::<WireCampaign>::SIZE)
			.with_param("orderdirection", "desc");
		let sent = self
			.read(action, request)
			.await?
			.json::<WirePage<WireCampaign>>()?;
		let next = sent.next().map(|next| PageCursor::new(next.to_string()));
		for campaign in sent.results {
			items.push(campaign.read(CampaignState::Sent)?);
		}
		Paged { items, next }.xok()
	}

	/// How a campaign did, which only one sent has.
	pub(crate) async fn summary(
		&self,
		action: &'static str,
		campaign: &CampaignId,
	) -> Result<WireSummary> {
		let url = Self::path("campaigns", &[campaign.as_str(), "summary"])?;
		self.read(action, Request::get(url)).await?.json()
	}

	/// A campaign by its id, found in whichever listing has it.
	pub(crate) async fn campaign(
		&self,
		action: &'static str,
		campaign: &CampaignId,
	) -> Result<Campaign> {
		for state in [CampaignState::Draft, CampaignState::Scheduled] {
			let held = self
				.unsent(action, state)
				.await?
				.into_iter()
				.find(|held| held.id == *campaign);
			if let Some(held) = held {
				return held.xok();
			}
		}
		Campaign {
			id: campaign.clone(),
			name: self.summary(action, campaign).await?.name,
			state: CampaignState::Sent,
		}
		.xok()
	}
}
