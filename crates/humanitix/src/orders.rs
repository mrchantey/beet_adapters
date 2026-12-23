//! The orders of every event a [`HumanitixClient`] reaches.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl HumanitixClient {
	/// The order `order` names and the event it is of.
	pub(crate) async fn find_order(
		&self,
		order: &OrderId,
	) -> Result<Option<(SmolStr, WireOrder)>> {
		let Some((event, id)) = EventPart::split(order.as_str()) else {
			return None.xok();
		};
		self.find::<WireOrder>(
			"get order",
			Request::get(format!("events/{event}/orders/{id}")),
		)
		.await?
		.map(|order| (SmolStr::new(event), order))
		.xok()
	}
}

impl OrderProvider for HumanitixClient {
	fn lacks(&self, ability: OrderAbility) -> Option<&'static str> {
		match ability {
			OrderAbility::Lines => Some(
				"an order names no lines: what it bought is its tickets, which \
				 `ticketing/attendees` lists",
			),
			OrderAbility::WholeHistory => None,
		}
	}

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.of_every_event::<WireOrder>(
					"list orders",
					"orders",
					Some(changed.since),
					page,
				)
				.await?;
			let mut items = Vec::new();
			for (event, order) in found.items {
				let time = order.changed()?;
				if (changed.since..changed.until).contains(&time) {
					items.push(order.order(&event)?);
				}
			}
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_order(&order)
				.await?
				.map(|(event, order)| order.order(&event))
				.transpose()
		})
	}
}
