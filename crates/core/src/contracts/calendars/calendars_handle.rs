//! [`Calendars`], the calendar contract's handle.
use super::calendar_verbs::*;
use crate::prelude::*;
use beet::prelude::*;

contract_handle! {
	/// The calendars of one account, whichever product keeps them.
	pub struct Calendars(CalendarProvider, CalendarAbility);

	fn list() -> Vec<Calendar>;
	fn events(
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Paged<CalendarEvent>;
	fn busy(calendar: CalendarId, during: TimeRange) -> BusyTimes;
	fn event(
		calendar: CalendarId,
		event: CalendarEventId,
	) -> Option<CalendarEvent>, needs Write;
	fn busy_of(
		addresses: Vec<SmolStr>,
		during: TimeRange,
	) -> Vec<AddressBusy>, needs BusyOf;
	fn respond(
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> (), needs Respond;
}

impl Calendars {
	/// The product keeping them, ie `google_calendar`.
	pub fn product(&self) -> &'static str { self.provider.id() }

	/// Whether nothing busy touches `during`, and when that was true.
	pub async fn is_free(
		&self,
		calendar: CalendarId,
		during: TimeRange,
	) -> Result<(bool, Timestamp)> {
		let busy = self.busy(calendar, during).await?;
		(busy.is_free(&during), busy.as_of).xok()
	}

	/// [`CalendarProvider::create`], once for each token.
	pub fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		notice: Notice,
		token: CallToken,
	) -> Reply<CalendarEvent> {
		if let Err(err) =
			self.require_write(notice, !event.attendees.is_empty(), None)
		{
			return Box::pin(async move { Err(err.into()) });
		}
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		let read_from = calendar.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"calendars/create",
			token,
			(calendar.clone(), event.clone(), notice),
			move |token| provider.create(calendar, event, notice, token),
			|event| vec![event.id.to_string().into()],
			move |ids| {
				Box::pin(async move {
					let id = CalendarEventId::parse(
						ids.first().map(SmolStr::as_str).unwrap_or_default(),
					)?;
					reader.event(read_from, id.clone()).await?.ok_or_else(
						|| {
							bevyhow!(
								"the event `{id}` was created under this \
								 token and has since been removed"
							)
						},
					)
				})
			},
		)
	}

	/// [`CalendarProvider::update`].
	pub fn update(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		update: EventUpdate,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply<CalendarEvent> {
		let people = !update.invite.is_empty() || !update.uninvite.is_empty();
		if let Err(err) =
			self.require_write(notice, people, unless_changed.as_ref())
		{
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider
			.update(calendar, event, update, unless_changed, notice)
	}

	/// [`CalendarProvider::remove`].
	pub fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		if let Err(err) =
			self.require_write(notice, false, unless_changed.as_ref())
		{
			return Box::pin(async move { Err(err.into()) });
		}
		self.provider
			.remove(calendar, event, unless_changed, notice)
	}

	/// Refuse a write asking what the product lacks. Whether an event already
	/// has `people` only its provider knows, which refuses the rest.
	fn require_write(
		&self,
		notice: Notice,
		people: bool,
		unless_changed: Option<&EventRevision>,
	) -> Result<(), Unsupported> {
		self.require(CalendarAbility::Write)?;
		if people {
			self.require(match notice {
				Notice::Send => CalendarAbility::Invites,
				Notice::Silent => CalendarAbility::SilentWrites,
			})?;
		}
		if unless_changed.is_some() {
			self.require(CalendarAbility::ConditionalWrites)?;
		}
		Ok(())
	}
}

impl Contract for Calendars {
	const PREFIX: &'static str = "calendars";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<CalendarsList>("calendars/list"),
			Verb::read::<CalendarsEvents>("calendars/events/:calendar"),
			Verb::read::<CalendarsEvent>("calendars/event/:calendar/:event"),
			Verb::read::<CalendarsBusy>("calendars/busy/:calendar"),
			Verb::read::<CalendarsBusyOf>("calendars/busy-of"),
			Verb::shared::<CalendarsCreate>("calendars/create")
				.shows(describe_new_event),
			Verb::shared::<CalendarsUpdate>("calendars/update")
				.shows(describe_updated_event),
			Verb::shared::<CalendarsRemove>(
				"calendars/remove/:calendar/:event",
			)
			.shows(describe_event),
			Verb::shared::<CalendarsRespond>(
				"calendars/respond/:calendar/:event",
			)
			.shows(describe_event),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}
