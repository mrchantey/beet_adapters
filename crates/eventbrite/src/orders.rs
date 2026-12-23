//! The orders of every event an [`EventbriteClient`] has.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl EventbriteClient {
	/// The order `order`, `None` for one of another organization's event, whose
	/// buyer is answered it too.
	pub(crate) async fn find_order(
		&self,
		order: &OrderId,
	) -> Result<Option<WireOrder>> {
		const ACTION: &str = "get order";
		if !WireId::is_id(order.as_str()) {
			return None.xok();
		}
		let request = Request::get(format!("orders/{order}/"))
			.with_param("expand", "attendees");
		let Some(found) = self.find::<WireOrder>(ACTION, request).await? else {
			return None.xok();
		};
		self.owns(ACTION, &found.event_id)
			.await?
			.then_some(found)
			.xok()
	}

	/// The orders of every event changed since.
	pub(crate) async fn all_orders(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<WireOrder>> {
		let request = WireOrder::every(self.path("orders").await?)
			.xmap(|request| WireTime::since(request, since));
		self.page::<WireOrder>("list orders", "orders", request, page)
			.await
	}
}

impl OrderProvider for EventbriteClient {
	/// Its lines are its tickets, those of a type one line.
	fn lacks(&self, _: OrderAbility) -> Option<&'static str> { None }

	fn list(
		&self,
		changed: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Order>> {
		let this = self.clone();
		Box::pin(async move {
			let page = this.all_orders(Some(changed.since), page).await?;
			let mut items = Vec::new();
			for order in page.items {
				let time = order.changed()?;
				if (changed.since..changed.until).contains(&time) {
					items.push(order.order()?);
				}
			}
			Paged {
				items,
				next: page.next,
			}
			.xok()
		})
	}

	fn get(&self, order: OrderId) -> Reply<Option<Order>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_order(&order)
				.await?
				.map(|order| order.order())
				.transpose()
		})
	}
}
