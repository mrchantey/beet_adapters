//! The donations of a [`RaiselyClient`]'s campaign, each a payment.
use crate::listing::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What was [bought](https://developers.raisely.com/reference/getorder), ie
/// tickets, and the donation that paid for it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOrder {
	donation_uuid: Option<SmolStr>,
}

impl PaymentProvider for RaiselyClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::Refund
			| PaymentAbility::ReadRefund
			| PaymentAbility::KeepsRefunds
			| PaymentAbility::Keyed => Some(
				"Raisely gives money back only from its own pages, its API \
				 having no call for it",
			),
			PaymentAbility::CreateLink => Some(
				"a donor gives what they choose on the campaign's own site, \
				 and a link to it names no price",
			),
			PaymentAbility::ListByTime | PaymentAbility::ListByOrder => None,
		}
	}

	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let range = match scope {
				PaymentScope::Made(range) => range,
				PaymentScope::Order(order) => {
					let donation = this
						.read::<WireData<WireOrder>>(
							"get order",
							Request::get(format!(
								"orders/{}",
								RaiselyClient::path_id(order.as_str())?
							)),
						)
						.await?
						.data
						.donation_uuid;
					let donation = match donation {
						Some(donation) => this.donation(&donation).await?,
						// nothing was paid for it
						None => None,
					};
					return donation
						.iter()
						.map(WireDonation::payment)
						.collect::<Result<Vec<_>>>()
						.map(Paged::whole);
				}
			};
			let listed = this
				.donations(
					"list donations",
					DonationTime::Created,
					Some(range.since),
					page.as_ref(),
				)
				.await?;
			let is_past = |donation: &WireDonation| {
				DonationTime::Created.of(donation) >= range.until
			};
			Paged {
				next: listed.next.filter(|_| !listed.items.iter().any(is_past)),
				items: listed
					.items
					.iter()
					.filter(|donation| !is_past(donation))
					.map(WireDonation::payment)
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			this.donation(payment.as_str())
				.await?
				.map(|donation| donation.payment())
				.transpose()
		})
	}
}
