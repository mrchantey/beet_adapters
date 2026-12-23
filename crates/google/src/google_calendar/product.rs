//! [`GoogleCalendar`], the tag.
use super::api::*;
use super::calendars::*;
use super::feed::*;
use super::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The calendars of a [`GoogleAccount`], on [`Calendars`].
///
/// ```bsx
/// <GoogleCalendar account=$entity:office
/// 	verbs=["calendars", "calendars/create"] watch=["calendar-events"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleCalendar>)]
pub struct GoogleCalendar {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `calendar-events` for what changes in each of `calendars`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The calendars watched, each an id as `calendars/list` has it. The
	/// person's own, `primary`, where empty.
	#[reflect(default)]
	pub calendars: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleCalendar {
	const ALL: &'static str = "https://www.googleapis.com/auth/calendar";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/calendar.readonly";
	const LIST: &'static str =
		"https://www.googleapis.com/auth/calendar.calendarlist";
	const LIST_READONLY: &'static str =
		"https://www.googleapis.com/auth/calendar.calendarlist.readonly";
	const EVENTS: &'static str =
		"https://www.googleapis.com/auth/calendar.events";
	const EVENTS_READONLY: &'static str =
		"https://www.googleapis.com/auth/calendar.events.readonly";
	const FREE_BUSY: &'static str =
		"https://www.googleapis.com/auth/calendar.events.freebusy";
	/// The calendar each person has, by whatever address.
	const PRIMARY: &'static str = "primary";
}

impl ProductTag for GoogleCalendar {
	const ID: &'static str = "google_calendar";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the discovery document lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let list: &[&[&str]] =
			&[&[Self::LIST_READONLY], &[Self::LIST], &[Self::READONLY], &[
				Self::ALL,
			]];
		let read: &[&[&str]] = &[
			&[Self::EVENTS_READONLY],
			&[Self::EVENTS],
			&[Self::READONLY],
			&[Self::ALL],
		];
		let busy: &[&[&str]] =
			&[&[Self::FREE_BUSY], &[Self::READONLY], &[Self::ALL]];
		let change: &[&[&str]] = &[&[Self::EVENTS], &[Self::ALL]];
		[
			("calendars/list", list),
			("calendars/events", read),
			("calendars/event", read),
			("calendars/busy", busy),
			("calendars/busy-of", busy),
			// an agent's asks leave naming the calendar, which only listing tells
			("calendars/create", &[
				&[Self::EVENTS, Self::LIST_READONLY],
				&[Self::EVENTS, Self::LIST],
				&[Self::EVENTS, Self::READONLY],
				&[Self::ALL],
			]),
			("calendars/update", change),
			("calendars/remove", change),
			("calendars/respond", change),
			("watch/calendar-events", read),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = mount.api(
			Url::parse("https://www.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		// the 600 a minute that one person has
		let api = GoogleCalendarApi {
			api: mount.paced(api, Pace {
				at_once: 10,
				per_minute: 600,
				..Pace::UNLIMITED
			})?,
		};
		mount.contract(Calendars::new(GoogleCalendars { api: api.clone() }))?;
		let calendars = match self.calendars.is_empty() {
			true => vec![CalendarId::parse(Self::PRIMARY)?],
			false => self
				.calendars
				.iter()
				.map(|calendar| CalendarId::parse(calendar))
				.collect::<Result<Vec<_>>>()?,
		};
		mount.hook(GoogleCalendarHook::new(&api, &calendars));
		for calendar in calendars {
			let scope = match calendar.as_str() {
				Self::PRIMARY => FeedScope::Account(mount.account()?.clone()),
				calendar => FeedScope::Known(calendar.into()),
			};
			mount.feed(GoogleCalendarFeed {
				api: api.clone(),
				calendar,
				scope,
			});
		}
		OK
	}
}
