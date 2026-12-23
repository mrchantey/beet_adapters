//! Contract 3, calendars: the events of a calendar, and when it is busy.
//!
//! - [`calendar_provider`]: what an adapter writes.
//! - [`calendar_types`]: events, repetition and busy times.
//! - [`calendars_handle`]: [`Calendars`], the handle.
//! - [`calendar_feeds`]: another place's nights in, and ours out, as `.ics`.
//! - [`calendar_verbs`]: its routes.
mod calendar_feeds;
mod calendar_provider;
mod calendar_types;
mod calendar_verbs;
mod calendars_handle;

pub use calendar_feeds::*;
pub use calendar_provider::*;
pub use calendar_types::*;
pub use calendar_verbs::*;
pub use calendars_handle::*;
