//! Contract 3, calendars: the events of a calendar, and when it is busy.
//!
//! - [`calendar_provider`]: what an adapter writes.
//! - [`calendar_types`]: events, repetition and busy times.
//! - [`recurrence`]: a repetition read and written as iCalendar does.
//! - [`calendars_handle`]: [`Calendars`], the handle.
//! - [`calendar_feeds`]: another place's nights in, and ours out, as `.ics`.
//! - [`windows_zone`]: the time zones Outlook goes by.
//! - [`calendar_verbs`]: its routes.
mod calendar_feeds;
mod calendar_provider;
mod calendar_types;
mod calendar_verbs;
mod calendars_handle;
mod recurrence;
mod windows_zone;

pub use calendar_feeds::*;
pub use calendar_provider::*;
pub use calendar_types::*;
pub use calendar_verbs::*;
pub use calendars_handle::*;
pub use windows_zone::*;
