//! What has changed among a [`RaiselyClient`]'s donations.
use crate::listing::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const PAYMENTS: &str = "payments";

impl WireDonation {
	/// The change that made it what it is, whichever way it is heard of.
	pub fn change(&self) -> Change {
		Change::changed(PAYMENTS, self.uuid.clone(), self.updated_at.0.millis())
	}
}

impl RaiselyClient {
	/// Each donation made, charged, refunded or corrected. One struck out is
	/// told by the hook, or by a resync.
	pub(crate) fn changed_donations(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: PAYMENTS.into(),
			scope: FeedScope::Known(self.campaign.clone()),
			interval: Duration::from_secs(15 * 60),
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let listed = this
						.donations(
							"list changed donations",
							DonationTime::Updated,
							since,
							page.as_ref(),
						)
						.await?;
					Paged {
						next: listed.next,
						items: listed
							.items
							.into_iter()
							.map(|donation| ModifiedItem {
								modified: donation.updated_at.0,
								id: donation.uuid,
							})
							.collect(),
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
