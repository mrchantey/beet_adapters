//! What has changed among a [`HumanitixClient`]'s orders and tickets.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const ATTENDEES: &str = "attendees";
pub(crate) const ORDERS: &str = "orders";

impl HumanitixClient {
	/// Longer than most, a poll asking of every event out of an allowance the
	/// whole account shares.
	const INTERVAL: Duration = Duration::from_secs(15 * 60);

	/// Each ticket bought, called off, handed on or scanned.
	pub(crate) fn changed_attendees(&self) -> impl ChangeFeedProvider + use<> {
		self.changed::<WireTicket>(
			ATTENDEES,
			"list changed tickets",
			"tickets",
			|_, ticket| {
				ModifiedItem {
					id: ticket.id()?.as_str().into(),
					modified: ticket.changed()?,
				}
				.xok()
			},
		)
	}

	/// Each order completed, paid or refunded.
	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		self.changed::<WireOrder>(
			ORDERS,
			"list changed orders",
			"orders",
			|event, order| {
				ModifiedItem {
					id: order.id(event)?.as_str().into(),
					modified: order.changed()?,
				}
				.xok()
			},
		)
	}

	fn changed<T: 'static + Send + DeserializeOwned>(
		&self,
		resource: &'static str,
		action: &'static str,
		records: &'static str,
		item: fn(&str, &T) -> Result<ModifiedItem>,
	) -> impl ChangeFeedProvider + use<T> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: resource.into(),
			scope: self.scope(),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move {
					this.of_every_event::<T>(action, records, since, page)
						.await
						.map_err(|err| {
							WatchEnded::by(err, |failure| {
								failure.code == HumanitixReader::DISABLED
							})
						})?
						.try_map(|(event, held)| item(&event, &held))
				}) as Reply<_>
			},
			lists_all: true,
		}
	}
}
