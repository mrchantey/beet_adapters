//! Contract 3, calendars: the events of a calendar, and when it is busy.
//!
//! - [`calendar_provider`]: what an adapter writes.
//! - [`calendar_types`]: events, repetition and busy times.
//! - [`recurrence`]: a repetition read and written as iCalendar does.
//! - [`calendars_handle`]: [`Calendars`], the handle.
//! - [`ics_feed`]: [`IcsFeed`], another place's nights read by address.
//! - [`serve_busy_feed`]: [`ServeBusyFeed`], ours read by another place, and
//!   how a night is kept from coming back as one of its own.
//! - [`ical`]: iCalendar itself.
//! - [`windows_zone`]: the time zones Outlook goes by.
//! - [`calendar_verbs`]: its routes.
mod busy_ledger;
mod calendar_provider;
mod calendar_types;
mod calendar_verbs;
mod calendars_handle;
#[cfg(test)]
mod feed_mock;
mod ical;
mod ics_feed;
mod recurrence;
mod serve_busy_feed;
mod windows_zone;

pub use busy_ledger::*;
pub use calendar_provider::*;
pub use calendar_types::*;
pub use calendar_verbs::*;
pub use calendars_handle::*;
pub use ical::*;
pub use ics_feed::*;
pub use serve_busy_feed::*;
pub use windows_zone::*;
