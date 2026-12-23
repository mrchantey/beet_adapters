//! The events of an [`EventbriteClient`], what each sells and who is coming.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl TicketingProvider for EventbriteClient {
	/// Each date of a series is an event, and the series is none.
	fn events(
		&self,
		ending_after: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			// what it narrows by is this moment and no other
			let is_ahead =
				ending_after.is_some_and(|after| after >= Timestamp::now());
			let request = Request::get(this.path("events").await?)
				.with_param("status", "all")
				.with_param("order_by", "start_asc")
				.with_param("expand", "venue")
				.with_param("time_filter", match is_ahead {
					true => "current_future",
					false => "all",
				});
			let mut events = this
				.page::<WireEvent>("list events", "events", request, page)
				.await?
				.try_map(|event| event.read())?;
			events.items.retain(|event| {
				ending_after.is_none_or(|after| {
					event
						.sessions
						.iter()
						.any(|session| session.span.end.at > after)
				})
			});
			events.xok()
		})
	}

	fn event(&self, event: TicketedEventId) -> Reply<Option<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_event("get event", event.as_str())
				.await?
				.map(|event| event.read())
				.transpose()
		})
	}

	fn ticket_types(&self, event: TicketedEventId) -> Reply<Vec<TicketType>> {
		const ACTION: &str = "list ticket types";
		let this = self.clone();
		Box::pin(async move {
			this.own_event(ACTION, &event).await?;
			let mut types = Vec::new();
			let mut cursor = None;
			loop {
				// add-ons, donations and what is held back beside admission
				let request =
					Request::get(format!("events/{event}/ticket_classes/"))
						.with_param("category", "all")
						.with_param("include_holds", "true");
				let page = this
					.page::<WireTicketClass>(
						ACTION,
						"ticket_classes",
						request,
						cursor,
					)
					.await?;
				for held in page.items {
					types.push(held.read()?);
				}
				cursor = page.next;
				if cursor.is_none() {
					return types.xok();
				}
			}
		})
	}

	fn orders(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketOrder>> {
		const ACTION: &str = "list orders";
		let this = self.clone();
		Box::pin(async move {
			this.own_event(ACTION, &event).await?;
			let request = WireOrder::every(format!("events/{event}/orders/"))
				.xmap(|request| WireTime::since(request, since));
			let page = this
				.page::<WireOrder>(ACTION, "orders", request, page)
				.await?;
			Paged {
				next: page.next,
				items: page
					.items
					.iter()
					.filter(|order| order.is_complete())
					.map(WireOrder::ticket_order)
					.collect::<Result<Vec<_>>>()?,
			}
			.xok()
		})
	}

	fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_order(&order)
				.await?
				.filter(WireOrder::is_complete)
				.map(|order| order.ticket_order())
				.transpose()
		})
	}

	fn attendees(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketAttendee>> {
		const ACTION: &str = "list attendees";
		let this = self.clone();
		Box::pin(async move {
			this.own_event(ACTION, &event).await?;
			let request = Request::get(format!("events/{event}/attendees/"))
				.xmap(|request| WireTime::since(request, since));
			this.page::<WireAttendee>(ACTION, "attendees", request, page)
				.await?
				.try_map(|attendee| attendee.read())
		})
	}

	fn attendee(&self, attendee: AttendeeId) -> Reply<Option<TicketAttendee>> {
		const ACTION: &str = "get attendee";
		let this = self.clone();
		Box::pin(async move {
			let Some((event, id)) = WireId::split(attendee.as_str()) else {
				return None.xok();
			};
			if !this.owns(ACTION, event).await? {
				return None.xok();
			}
			let path = format!("events/{event}/attendees/{id}/");
			this.find::<WireAttendee>(ACTION, Request::get(path))
				.await?
				.map(|attendee| attendee.read())
				.transpose()
		})
	}
}
