//! Ticketing: events, what was bought and who is coming.
//!
//! Reads only. Every act is one product's own verb, check-in among them.
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

vendor_ids! {
	pub struct TicketedEventId;
	/// One date of an event.
	pub struct EventSessionId;
	pub struct TicketTypeId;
	/// One ticket and whoever holds it.
	pub struct AttendeeId;
}

/// Reads only, and has no abilities: an adapter does every method.
pub trait TicketingProvider: ProductProvider {
	/// Drafts and past ones included. `ending_after` keeps those with a session
	/// ending after it, the provider applying it to the page where its vendor
	/// cannot, a vendor's near match never sent in its place.
	fn events(
		&self,
		ending_after: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketedEvent>>;
	fn event(&self, event: TicketedEventId) -> Reply<Option<TicketedEvent>>;
	/// Every type an attendee may hold, hidden and withdrawn ones included.
	fn ticket_types(&self, event: TicketedEventId) -> Reply<Vec<TicketType>>;
	/// Completed purchases.
	fn orders(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketOrder>>;
	fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>>;
	/// Canceled ones included.
	fn attendees(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketAttendee>>;
	fn attendee(&self, attendee: AttendeeId) -> Reply<Option<TicketAttendee>>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TicketedEvent {
	pub id: TicketedEventId,
	pub name: SmolStr,
	/// Where tickets are sold, to link wherever the event is shown. `None` for
	/// a draft with no page yet.
	pub url: Option<Url>,
	pub state: TicketedEventState,
	pub place: EventPlace,
	/// Its dates, earliest first, one taken back left out though an attendee
	/// may still name it. Empty only for a draft with none.
	pub sessions: Vec<EventSession>,
}

/// `Published` whether on sale, running or over, and archived or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TicketedEventState {
	Draft,
	Published,
	Canceled,
	Unknown(SmolStr),
}

/// A place in the host's own words is a `Venue` of that name. `Unstated` is to
/// be announced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum EventPlace {
	Online,
	Venue {
		name: SmolStr,
		address: Option<SmolStr>,
	},
	Unstated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EventSession {
	pub id: EventSessionId,
	pub span: TimeSpan,
}

/// `quantity` is `None` for no limit of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TicketType {
	pub id: TicketTypeId,
	pub name: SmolStr,
	pub price: TicketPrice,
	pub quantity: Option<u32>,
}

/// `Chosen` by the buyer, freely or among several.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TicketPrice {
	Free,
	Fixed(Money),
	Chosen,
	Unknown(SmolStr),
}

/// One purchase by one buyer, of one ticket or many. `placed` is when it
/// completed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TicketOrder {
	pub id: OrderId,
	pub event: TicketedEventId,
	pub buyer: Buyer,
	pub total: Money,
	pub placed: Timestamp,
}

/// One ticket. Two tickets are two attendees, though one person hold both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TicketAttendee {
	pub id: AttendeeId,
	/// Which holds the only email. `None` for a ticket given rather than
	/// bought, where the vendor has no order for it.
	pub order: Option<OrderId>,
	pub event: TicketedEventId,
	pub session: EventSessionId,
	/// `None` where the vendor names no type, `ticket_type_name` still saying
	/// what it is.
	pub ticket_type: Option<TicketTypeId>,
	pub ticket_type_name: SmolStr,
	/// `None` where the buyer named nobody.
	pub name: Option<SmolStr>,
	pub state: TicketState,
	pub checked_in: bool,
}

/// `Canceled` also when refunded or handed on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum TicketState {
	Valid,
	Canceled,
	Unknown(SmolStr),
}

/// Valid tickets, and those of them checked in.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Attendance {
	pub expected: u32,
	pub arrived: u32,
}

contract_handle! {
	@handle
	/// The events of the account it was landed by.
	TicketingClient, TicketingProvider
}

impl TicketingClient {
	/// Counted by reading every attendee.
	pub async fn attendance(
		&self,
		event: TicketedEventId,
		session: EventSessionId,
	) -> Result<Attendance> {
		let provider = self.provider.clone();
		let mut attendees = Box::pin(Paged::stream(move |page| {
			provider.attendees(event.clone(), None, page)
		}));
		let mut attendance = Attendance::default();
		while let Some(attendee) = attendees.next().await {
			let attendee = attendee?;
			if attendee.session == session
				&& attendee.state == TicketState::Valid
			{
				attendance.expected += 1;
				attendance.arrived += u32::from(attendee.checked_in);
			}
		}
		attendance.xok()
	}

	/// [`TicketingProvider::events`]
	pub fn events(
		&self,
		ending_after: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketedEvent>> {
		self.provider.events(ending_after, page)
	}
	/// [`TicketingProvider::event`]
	pub fn event(
		&self,
		event: TicketedEventId,
	) -> Reply<Option<TicketedEvent>> {
		self.provider.event(event)
	}
	/// [`TicketingProvider::ticket_types`]
	pub fn ticket_types(
		&self,
		event: TicketedEventId,
	) -> Reply<Vec<TicketType>> {
		self.provider.ticket_types(event)
	}
	/// [`TicketingProvider::orders`]
	pub fn orders(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketOrder>> {
		self.provider.orders(event, since, page)
	}
	/// [`TicketingProvider::order`]
	pub fn order(&self, order: OrderId) -> Reply<Option<TicketOrder>> {
		self.provider.order(order)
	}
	/// [`TicketingProvider::attendees`]
	pub fn attendees(
		&self,
		event: TicketedEventId,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Reply<Paged<TicketAttendee>> {
		self.provider.attendees(event, since, page)
	}
	/// [`TicketingProvider::attendee`]
	pub fn attendee(
		&self,
		attendee: AttendeeId,
	) -> Reply<Option<TicketAttendee>> {
		self.provider.attendee(attendee)
	}
}

// ---- verbs ----

impl Contract for TicketingClient {
	const PREFIX: &'static str = "ticketing";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<TicketingEvents>("ticketing/events"),
			Verb::read::<TicketingEvent>("ticketing/event"),
			Verb::read::<TicketingTicketTypes>("ticketing/ticket-types"),
			Verb::read::<TicketingOrders>("ticketing/orders"),
			Verb::read::<TicketingOrder>("ticketing/order"),
			Verb::read::<TicketingAttendees>("ticketing/attendees"),
			Verb::read::<TicketingAttendee>("ticketing/attendee"),
			Verb::read::<TicketingAttendance>("ticketing/attendance"),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The events, drafts and past ones included.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingEvents(
	/// Only those with a session ending after this, ie `2026-07-01`.
	#[param]
	ending_after: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let ending_after = ending_after
		.map(|after| PrecisionDate::parse(&after)?.timestamp())
		.transpose()?;
	let events = TicketingClient::of(&cx.caller)
		.await?
		.events(ending_after, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &events)
}

/// One event, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingEvent(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let event = TicketingClient::of(&cx.caller)
		.await?
		.event(TicketedEventId::parse(&event)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// The types of ticket an event sells or once sold.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingTicketTypes(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let types = TicketingClient::of(&cx.caller)
		.await?
		.ticket_types(TicketedEventId::parse(&event)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &types)
}

/// The completed purchases of an event.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingOrders(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	/// Only those changed since, ie `2026-07-01`.
	#[param]
	since: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let since = since
		.map(|since| PrecisionDate::parse(&since)?.timestamp())
		.transpose()?;
	let orders = TicketingClient::of(&cx.caller)
		.await?
		.orders(
			TicketedEventId::parse(&event)?,
			since,
			page.map(PageCursor::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &orders)
}

/// One purchase, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingOrder(
	/// The order's id.
	#[param(path)]
	order: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let order = TicketingClient::of(&cx.caller)
		.await?
		.order(OrderId::parse(&order)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &order)
}

/// Every ticket of an event and who holds it, canceled ones included.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingAttendees(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	/// Only those changed since, ie `2026-07-01`.
	#[param]
	since: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let since = since
		.map(|since| PrecisionDate::parse(&since)?.timestamp())
		.transpose()?;
	let attendees = TicketingClient::of(&cx.caller)
		.await?
		.attendees(
			TicketedEventId::parse(&event)?,
			since,
			page.map(PageCursor::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendees)
}

/// One ticket and who holds it, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingAttendee(
	/// The attendee's id.
	#[param(path)]
	attendee: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendee = TicketingClient::of(&cx.caller)
		.await?
		.attendee(AttendeeId::parse(&attendee)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendee)
}

/// How many are expected at one date of an event, and how many have arrived.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TicketingAttendance(
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	/// The session's id, as the event lists it.
	#[param(path)]
	session: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let attendance = TicketingClient::of(&cx.caller)
		.await?
		.attendance(
			TicketedEventId::parse(&event)?,
			EventSessionId::parse(&session)?,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &attendance)
}

#[cfg(test)]
mod test {
	use super::*;

	/// An event whose attendees come in two pages.
	struct TwoPages;

	impl TwoPages {
		fn attendee(
			id: &str,
			session: &str,
			state: TicketState,
			checked_in: bool,
		) -> TicketAttendee {
			TicketAttendee {
				id: AttendeeId::parse(id).unwrap(),
				order: Some(OrderId::parse("order").unwrap()),
				event: TicketedEventId::parse("recital").unwrap(),
				session: EventSessionId::parse(session).unwrap(),
				ticket_type: Some(TicketTypeId::parse("seat").unwrap()),
				ticket_type_name: "Seat".into(),
				name: None,
				state,
				checked_in,
			}
		}
	}

	impl ProductProvider for TwoPages {
		fn id(&self) -> &'static str { "test" }
		fn describe(&self) -> String { "test".into() }
	}

	impl TicketingProvider for TwoPages {
		fn events(
			&self,
			_: Option<Timestamp>,
			_: Option<PageCursor>,
		) -> Reply<Paged<TicketedEvent>> {
			Box::pin(async { Ok(Paged::whole(Vec::new())) })
		}
		fn event(&self, _: TicketedEventId) -> Reply<Option<TicketedEvent>> {
			Box::pin(async { Ok(None) })
		}
		fn ticket_types(&self, _: TicketedEventId) -> Reply<Vec<TicketType>> {
			Box::pin(async { Ok(Vec::new()) })
		}
		fn orders(
			&self,
			_: TicketedEventId,
			_: Option<Timestamp>,
			_: Option<PageCursor>,
		) -> Reply<Paged<TicketOrder>> {
			Box::pin(async { Ok(Paged::whole(Vec::new())) })
		}
		fn order(&self, _: OrderId) -> Reply<Option<TicketOrder>> {
			Box::pin(async { Ok(None) })
		}
		fn attendees(
			&self,
			_: TicketedEventId,
			_: Option<Timestamp>,
			page: Option<PageCursor>,
		) -> Reply<Paged<TicketAttendee>> {
			let attendees = match page {
				None => Paged {
					items: vec![
						Self::attendee("1", "friday", TicketState::Valid, true),
						Self::attendee(
							"2",
							"friday",
							TicketState::Canceled,
							true,
						),
					],
					next: Some(PageCursor::new("2")),
				},
				Some(_) => Paged::whole(vec![
					Self::attendee("3", "friday", TicketState::Valid, false),
					Self::attendee("4", "saturday", TicketState::Valid, true),
				]),
			};
			Box::pin(async move { Ok(attendees) })
		}
		fn attendee(&self, _: AttendeeId) -> Reply<Option<TicketAttendee>> {
			Box::pin(async { Ok(None) })
		}
	}

	/// Every page is read, a canceled ticket and another date left out.
	#[beet::test]
	async fn counts_attendance() {
		TicketingClient::new(TwoPages)
			.attendance(
				TicketedEventId::parse("recital").unwrap(),
				EventSessionId::parse("friday").unwrap(),
			)
			.await
			.unwrap()
			.xpect_eq(Attendance {
				expected: 2,
				arrived: 1,
			});
	}
}
