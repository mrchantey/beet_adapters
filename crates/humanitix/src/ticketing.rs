//! The events of a [`HumanitixClient`], what each sells and who is coming.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl HumanitixClient {
	async fn find_event(
		&self,
		action: &'static str,
		event: &TicketedEventId,
	) -> Result<Option<WireEvent>> {
		if !EventPart::is_id(event.as_str()) {
			return None.xok();
		}
		self.find(action, Request::get(format!("events/{event}")))
			.await
	}
}

impl TicketingProvider for HumanitixClient {
	fn events(
		&self,
		ending_after: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			let number = Self::number(page.as_ref())?;
			// Humanitix knows only of an event over by now, and by one date of
			// it, so what is asked for is kept here
			let page = this
				.page::<WireEvent>(
					"list events",
					"events",
					"events",
					None,
					number,
					Self::MOST,
				)
				.await?;
			let mut items = Vec::new();
			for event in page.items {
				let event = event.read()?;
				let is_kept = ending_after.is_none_or(|after| {
					event
						.sessions
						.iter()
						.any(|session| session.span.end.at > after)
				});
				if is_kept {
					items.push(event);
				}
			}
			Paged {
				items,
				next: page
					.has_more
					.then(|| PageCursor::new((number + 1).to_string())),
			}
			.xok()
		})
	}

	fn event(&self, event: TicketedEventId) -> Reply<Option<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_event("get event", &event)
				.await?
				.map(|event| event.read())
				.transpose()
		})
	}

	fn ticket_types(&self, event: TicketedEventId) -> Reply<Vec<TicketType>> {
		let this = self.clone();
		Box::pin(async move {
			let action = "list ticket types";
			match this.find_event(action, &event).await? {
				Some(event) => event.ticket_types(),
				None => Err(Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no event `{event}`"),
				)),
			}
		})
	}

	fn orders(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketOrder>> {
		let this = self.clone();
		Box::pin(async move {
			this.of_event::<WireOrder>(
				"list orders",
				&event,
				"orders",
				since,
				page,
			)
			.await?
			.try_map(|order| order.ticket_order(event.as_str()))
		})
	}

	fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_order(&order)
				.await?
				.map(|(event, order)| order.ticket_order(&event))
				.transpose()
		})
	}

	fn attendees(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketAttendee>> {
		let this = self.clone();
		Box::pin(async move {
			this.of_event::<WireTicket>(
				"list tickets",
				&event,
				"tickets",
				since,
				page,
			)
			.await?
			.try_map(|ticket| ticket.read())
		})
	}

	fn attendee(&self, attendee: AttendeeId) -> Reply<Option<TicketAttendee>> {
		let this = self.clone();
		Box::pin(async move {
			let Some((event, ticket)) = EventPart::split(attendee.as_str())
			else {
				return None.xok();
			};
			this.find::<WireTicket>(
				"get ticket",
				Request::get(format!("events/{event}/tickets/{ticket}")),
			)
			.await?
			.map(|ticket| ticket.read())
			.transpose()
		})
	}
}
