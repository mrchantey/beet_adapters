//! [`CalendarProvider`], what a calendar adapter writes.
use crate::prelude::*;
use beet::prelude::*;

/// The calendars one account reaches.
///
/// The provider expands a series and the core never does. A vendor's midnights
/// become [`EventSpan::Days`], the excluded end every vendor writes becoming the
/// day before.
pub trait CalendarProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: CalendarAbility) -> Option<&'static str>;

	fn list(&self) -> Reply<Vec<Calendar>>;
	/// The events touching `during`, each occurrence of a series apart.
	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>>;
	fn busy(&self, calendar: CalendarId, during: TimeRange)
	-> Reply<BusyTimes>;

	// by ability

	fn event(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
	) -> Reply<Option<CalendarEvent>> {
		let _ = (calendar, event);
		Unsupported::reply(self, CalendarAbility::Write)
	}
	fn busy_of(
		&self,
		addresses: Vec<SmolStr>,
		during: TimeRange,
	) -> Reply<Vec<AddressBusy>> {
		let _ = (addresses, during);
		Unsupported::reply(self, CalendarAbility::BusyOf)
	}
	fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		notice: Notice,
		token: CallToken,
	) -> Reply<CalendarEvent> {
		let _ = (calendar, event, notice, token);
		Unsupported::reply(self, CalendarAbility::Write)
	}
	/// Change a series, or one occurrence and no other.
	fn update(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		update: EventUpdate,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply<CalendarEvent> {
		let _ = (calendar, event, update, unless_changed, notice);
		Unsupported::reply(self, CalendarAbility::Write)
	}
	fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		let _ = (calendar, event, unless_changed, notice);
		Unsupported::reply(self, CalendarAbility::Write)
	}
	/// Answer an invitation, `notice` telling its organizer.
	fn respond(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> Reply {
		let _ = (calendar, event, response, notice);
		Unsupported::reply(self, CalendarAbility::Respond)
	}
}

/// What not every calendar has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum CalendarAbility {
	/// `event`, `create`, `update` and `remove`.
	Write,
	Respond,
	BusyOf,
	/// [`Notice::Send`] where there are attendees.
	Invites,
	/// [`Notice::Silent`] where there are attendees.
	SilentWrites,
	/// `unless_changed` is honored.
	ConditionalWrites,
	Keyed,
	/// Answers are the present, not a copy hours old.
	Live,
}

/// What only a calendar can answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CalendarError {
	/// The event changed since the revision given.
	#[error("the event `{event}` changed since it was read: read it again")]
	Changed { event: CalendarEventId },
	/// A feed repeats an event, which is never read as free.
	#[error("the event `{uid}` repeats, and this feed does not say when")]
	Unexpanded { uid: SmolStr },
}
