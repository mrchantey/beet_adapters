//! What has changed among a [`TicketTailorClient`]'s tickets and orders.
use crate::prelude::*;
use crate::ticketing::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What a tag watches.
pub(crate) const ATTENDEES: &str = "attendees";
pub(crate) const ORDERS: &str = "orders";

impl TicketTailorClient {
	/// Longer than most, neither tickets nor orders being listed by when they
	/// changed, so that a poll reads them all.
	const INTERVAL: Duration = Duration::from_secs(30 * 60);
	/// How many days an event has been over for when its orders are watched no
	/// more.
	const OVER: i64 = 30;
	/// How many events the orders of are asked for at once.
	const EVENTS: usize = 50;
	/// What the cursor of a page of scans begins with, that of one of tickets
	/// beginning with their status.
	const SCANS: &'static str = "scans:";

	/// Each ticket sold, given, voided, renamed or scanned.
	pub(crate) fn changed_attendees(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: ATTENDEES.into(),
			scope: self.scope(),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let page = page.as_ref().map(PageCursor::as_str);
					match page.and_then(|page| page.strip_prefix(Self::SCANS)) {
						Some(after) => this.scans(since, after).await,
						None => this.tickets(since, page).await,
					}
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// A page of the tickets changed since, the scans coming after the last.
	async fn tickets(
		&self,
		since: Option<Timestamp>,
		page: Option<&str>,
	) -> Result<Paged<ModifiedItem>> {
		let walk = StatusWalk::parse(StatusWalk::TICKETS, page)?;
		let request = Request::get("v1/issued_tickets")
			.with_param("status", walk.status());
		let (tickets, after) = self
			.page::<WireTicket>("list changed tickets", request, walk.after())
			.await?;
		Paged {
			items: tickets
				.into_iter()
				.filter(WireTicket::is_admission)
				.map(|ticket| ModifiedItem {
					modified: ticket.changed(),
					id: ticket.id,
				})
				.filter(|item| {
					since.is_none_or(|since| {
						item.modified.secs() >= since.secs()
					})
				})
				.collect(),
			// a first reading lists a ticket scanned already
			next: walk.next(after).or_else(|| {
				since.is_some().then(|| PageCursor::new(Self::SCANS))
			}),
		}
		.xok()
	}

	/// A page of the tickets scanned since, by when each was.
	async fn scans(
		&self,
		since: Option<Timestamp>,
		after: &str,
	) -> Result<Paged<ModifiedItem>> {
		let request = Request::get("v1/check_ins");
		let request = match since {
			Some(since) => {
				request.with_param("created_at.gte", &since.secs().to_string())
			}
			None => request,
		};
		let after = (!after.is_empty()).then_some(after);
		let (scans, next) = self
			.page::<WireCheckIn>("list check-ins", request, after)
			.await?;
		Paged {
			items: scans
				.into_iter()
				.map(|scan| ModifiedItem {
					modified: Timestamp::from_secs(scan.created_at),
					id: scan.issued_ticket_id,
				})
				.collect(),
			next: next
				.map(|next| PageCursor::new(format!("{}{next}", Self::SCANS))),
		}
		.xok()
	}

	/// Each order completed, paid, refunded or canceled, of an event not long
	/// over. An order says of itself neither when nor that it changed.
	pub(crate) fn changed_orders(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		SnapshotFeed {
			product: self.shared(),
			resource: ORDERS.into(),
			scope: self.scope(),
			interval: Self::INTERVAL,
			look: move |_| {
				let this = this.clone();
				Box::pin(async move { this.standing_orders().await })
					as Reply<_>
			},
		}
	}

	/// How each order is of the events not long over, each on the day the last
	/// of its events ends.
	async fn standing_orders(&self) -> Result<Snapshot> {
		let first = Date::today().add_days(-Self::OVER);
		let after = first.timestamp().secs().to_string();
		// 1. the events
		let mut ends = HashMap::<SmolStr, Date>::default();
		let events = self
			.all::<WireEvent>("list events", || {
				Request::get("v1/events")
					.with_param("status", Self::EVERY_STATUS)
					.with_param("end_at.gt", &after)
			})
			.await?;
		for event in events {
			ends.insert(event.id.clone(), event.ends()?.into());
		}
		// 2. what was bought of them, several at once
		let mut standing = Snapshot::new(first);
		let events = ends.keys().cloned().collect::<Vec<_>>();
		for events in events.chunks(Self::EVENTS) {
			let events = events.join(",");
			for status in StatusWalk::ORDERS {
				let orders = self
					.all::<WireOrder>("list orders", || {
						Request::get("v2/orders")
							.with_param("event_id", &events)
							.with_param("status", status)
					})
					.await?;
				for order in orders {
					let day =
						order.events().filter_map(|id| ends.get(id)).max();
					if let (Some(day), true) = (day, order.is_purchase()?) {
						standing.hold(order.id.clone(), *day, &order);
					}
				}
			}
		}
		standing.xok()
	}
}
