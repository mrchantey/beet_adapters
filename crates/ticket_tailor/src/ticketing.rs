//! The events of a [`TicketTailorClient`], what each sells and who is coming.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How far a reading has come of a list that is asked for one status at a time,
/// what it holds where none is asked for being told by no page. The status an
/// item may move to is read last, so one that moves meanwhile is not missed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StatusWalk {
	/// Each status to read, in order.
	statuses: &'static [&'static str],
	/// Which of `statuses` is being read.
	index: usize,
	after: Option<SmolStr>,
}

impl StatusWalk {
	/// Every order, one `pending` being a purchase where it is
	/// [paid for offline](https://help.tickettailor.com/en/articles/3011516-how-to-set-up-offline-payments).
	pub const ORDERS: &'static [&'static str] =
		&["pending", "completed", "cancelled"];
	/// Every ticket.
	pub const TICKETS: &'static [&'static str] = &["valid", "voided"];

	pub fn status(&self) -> &'static str { self.statuses[self.index] }
	pub fn after(&self) -> Option<&str> { self.after.as_deref() }

	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!(
			"{}:{}",
			self.status(),
			self.after().unwrap_or_default()
		))
	}

	/// Where `cursor` left off, the beginning where there is none.
	pub fn parse(
		statuses: &'static [&'static str],
		cursor: Option<&str>,
	) -> Result<Self> {
		let Some(cursor) = cursor else {
			return Self {
				statuses,
				index: 0,
				after: None,
			}
			.xok();
		};
		let read = || {
			let (status, after) = cursor.split_once(':')?;
			Self {
				statuses,
				index: statuses.iter().position(|known| *known == status)?,
				after: match after {
					"" => None,
					after if WireId::is_one(after) => Some(after.into()),
					_ => return None,
				},
			}
			.xsome()
		};
		read()
			.ok_or_else(|| bevyhow!("`{cursor}` is no page of Ticket Tailor's"))
	}

	/// Where to go on after a page whose list goes on after `after`, `None`
	/// after the last of the last status.
	pub fn next(&self, after: Option<SmolStr>) -> Option<PageCursor> {
		let index = match after {
			Some(_) => self.index,
			None => self.index + 1,
		};
		(index < self.statuses.len()).then(|| {
			Self {
				statuses: self.statuses,
				index,
				after,
			}
			.cursor()
		})
	}
}

impl TicketTailorClient {
	/// Every state an event may be in, one left out perhaps leaving out drafts.
	pub(crate) const EVERY_STATUS: &'static str =
		"draft,published,sales_closed";

	/// The event `id`.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is none, which a
	/// list filtered by it is not told to say.
	async fn known_event(
		&self,
		action: &'static str,
		id: &TicketedEventId,
	) -> Result<WireEvent> {
		self.find(action, "v1/events", id.as_str())
			.await?
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no event `{id}`"),
				)
			})
	}

	/// The ticket `id`, `None` for a voucher, which lets nobody in.
	pub(crate) async fn find_ticket(
		&self,
		action: &'static str,
		id: &AttendeeId,
	) -> Result<Option<WireTicket>> {
		self.find::<WireTicket>(action, "v1/issued_tickets", id.as_str())
			.await?
			.filter(WireTicket::is_admission)
			.xok()
	}

	/// The tickets of `event` scanned since, by any door.
	async fn scanned(
		&self,
		event: &TicketedEventId,
		since: Timestamp,
	) -> Result<HashSet<SmolStr>> {
		self.all::<WireCheckIn>("list check-ins", || {
			Request::get("v1/check_ins")
				.with_param("event_id", event.as_str())
				.with_param("created_at.gte", &since.secs().to_string())
		})
		.await?
		.into_iter()
		.map(|scan| scan.issued_ticket_id)
		.collect::<HashSet<_>>()
		.xok()
	}
}

impl TicketingProvider for TicketTailorClient {
	fn events(
		&self,
		ending_after: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get("v1/events")
				.with_param("status", Self::EVERY_STATUS);
			let request = match ending_after {
				Some(after) => {
					request.with_param("end_at.gt", &after.secs().to_string())
				}
				None => request,
			};
			let after = page.as_ref().map(PageCursor::as_str);
			let (events, next) = this
				.page::<WireEvent>("list events", request, after)
				.await?;
			Paged {
				items: events
					.iter()
					.map(WireEvent::read)
					.collect::<Result<Vec<_>>>()?,
				next: next.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn event(&self, event: TicketedEventId) -> Reply<Option<TicketedEvent>> {
		let this = self.clone();
		Box::pin(async move {
			this.find::<WireEvent>("get event", "v1/events", event.as_str())
				.await?
				.map(|event| event.read())
				.transpose()
		})
	}

	fn ticket_types(&self, event: TicketedEventId) -> Reply<Vec<TicketType>> {
		let this = self.clone();
		Box::pin(async move {
			this.known_event("list ticket types", &event)
				.await?
				.ticket_types()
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
			let action = "list orders";
			if page.is_none() {
				this.known_event(action, &event).await?;
			}
			let walk = StatusWalk::parse(
				StatusWalk::ORDERS,
				page.as_ref().map(PageCursor::as_str),
			)?;
			let request = Request::get("v2/orders")
				.with_param("event_id", event.as_str())
				.with_param("status", walk.status());
			let (orders, after) = this
				.page::<WireOrder>(action, request, walk.after())
				.await?;
			let mut items = Vec::new();
			for order in orders {
				// no filter goes by when one changed, and a time is in seconds
				let is_since = match since {
					Some(since) => order.traced()?.secs() >= since.secs(),
					None => true,
				};
				if is_since && order.is_purchase()? {
					items.push(order.read(event.as_str())?);
				}
			}
			Paged {
				items,
				next: walk.next(after),
			}
			.xok()
		})
	}

	fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this
				.find::<WireOrder>("get order", "v2/orders", order.as_str())
				.await?;
			let Some(order) = found else {
				return None.xok();
			};
			// one of no event bought no ticket
			match order.events().next() {
				Some(event) if order.is_purchase()? => {
					order.read(event)?.xsome()
				}
				_ => None,
			}
			.xok()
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
			let action = "list tickets";
			if page.is_none() {
				this.known_event(action, &event).await?;
			}
			// 1. a page of them, no filter going by when one changed
			let walk = StatusWalk::parse(
				StatusWalk::TICKETS,
				page.as_ref().map(PageCursor::as_str),
			)?;
			let request = Request::get("v1/issued_tickets")
				.with_param("event_id", event.as_str())
				.with_param("status", walk.status());
			let (tickets, after) = this
				.page::<WireTicket>(action, request, walk.after())
				.await?;
			// 2. those changed since, a scan not being told to change one
			let mut tickets = tickets
				.into_iter()
				.filter(WireTicket::is_admission)
				.collect::<Vec<_>>();
			if let Some(since) = since {
				let is_since =
					|held: &WireTicket| held.changed().secs() >= since.secs();
				if !tickets.iter().all(is_since) {
					let scanned = this.scanned(&event, since).await?;
					tickets.retain(|held| {
						is_since(held) || scanned.contains(&held.id)
					});
				}
			}
			Paged {
				items: tickets
					.iter()
					.map(WireTicket::read)
					.collect::<Result<Vec<_>>>()?,
				next: walk.next(after),
			}
			.xok()
		})
	}

	fn attendee(&self, attendee: AttendeeId) -> Reply<Option<TicketAttendee>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_ticket("get ticket", &attendee)
				.await?
				.map(|ticket| ticket.read())
				.transpose()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each status in turn, and never from a page of anything else.
	#[beet::test]
	fn walks_from_where_it_was() {
		let parse = |cursor: Option<&str>| {
			StatusWalk::parse(StatusWalk::ORDERS, cursor)
		};
		let next = |cursor: Option<&str>, after: Option<&str>| {
			parse(cursor)
				.unwrap()
				.next(after.map(SmolStr::new))
				.map(|next| next.as_str().to_string())
		};
		next(None, Some("or_1")).xpect_eq(Some("pending:or_1".into()));
		next(Some("pending:or_1"), None).xpect_eq(Some("completed:".into()));
		next(Some("completed:or_1"), None).xpect_eq(Some("cancelled:".into()));
		next(Some("cancelled:"), Some("or_2"))
			.xpect_eq(Some("cancelled:or_2".into()));
		next(Some("cancelled:or_2"), None).xpect_none();
		for cursor in ["", "or_1", "valid:", "completed:or_1&limit=1"] {
			parse(Some(cursor)).xpect_err();
		}
	}
}
