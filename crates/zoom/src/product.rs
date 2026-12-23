//! [`Zoom`], the tag.
use crate::calendars::*;
use crate::feed::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The calendars of a [`ZoomAccount`], on [`Calendars`], and its meetings.
///
/// ```bsx
/// <Zoom account=$entity:office
/// 	verbs=["calendars", "calendars/create", "zoom/meetings"]
/// 	watch=["calendar-events"] calendars=["ann@example.com"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Zoom>)]
pub struct Zoom {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `calendar-events` for what changes in each of `calendars`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The calendars watched, each an id as `calendars/list` has it, a
	/// person's own being their email.
	#[reflect(default)]
	pub calendars: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Zoom {
	/// The two requests a second a free plan allows of most of what is asked
	/// here, by [the limits](https://developers.zoom.us/docs/api/rate-limits/)
	/// everybody of a Zoom account shares. The calendar list and the writes of
	/// events are allowed one, and are asked again where that was too often.
	const PACE: Pace = Pace {
		at_once: 2,
		per_second: 2,
		per_minute: 120,
	};
}

impl ProductTag for Zoom {
	const ID: &'static str = "zoom";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// The [granular scopes](https://developers.zoom.us/docs/integrations/oauth-scopes-overview/)
	/// each method lists, an event being changed only once it is read.
	fn scopes() -> Vec<ScopeNeed> {
		const LIST: &str = "calendar:read:list_calendar_lists";
		const EVENTS: &str = "calendar:read:list_events";
		const EVENT: &str = "calendar:read:event";
		const INSTANCES: &str = "calendar:read:instance_event";
		const MEETINGS: &str = "meeting:read:list_meetings";
		[
			("calendars/list", vec![LIST]),
			("calendars/events", vec![EVENTS, INSTANCES]),
			("calendars/event", vec![EVENT, EVENTS, INSTANCES]),
			("calendars/busy", vec![EVENTS]),
			("calendars/busy-of", vec![EVENTS]),
			// an agent's asks leave naming the calendar, which only listing
			// tells
			("calendars/create", vec!["calendar:write:event", LIST]),
			("calendars/update", vec![
				"calendar:update:event",
				EVENT,
				EVENTS,
				INSTANCES,
			]),
			("calendars/remove", vec!["calendar:delete:event", EVENTS]),
			("watch/calendar-events", vec![EVENTS]),
			("zoom/meetings", vec![MEETINGS]),
			("zoom/recordings", vec![
				"cloud_recording:read:list_user_recordings",
			]),
			("zoom/create-meeting", vec![
				"meeting:write:meeting",
				MEETINGS,
			]),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![scopes.into_iter().collect()],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<ZoomAccount>()?;
		// 1. the one client everything here is asked through
		let api = mount.api(
			Url::parse(ZoomAccount::BASE)?,
			Audience::Account,
			ZoomReader,
		)?;
		let client = ZoomClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
		};

		// 2. its calendars, and what Zoom has beside them
		mount.contract(Calendars::new(ZoomCalendars {
			client: client.clone(),
		}))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<ZoomMeetings>("zoom/meetings"));
		mount.verb(Verb::read::<ZoomRecordings>("zoom/recordings"));
		mount.verb(
			Verb::shared::<ZoomCreateMeeting>("zoom/create-meeting")
				.shows(ZoomCreateMeeting::describe),
		);

		// 3. what brings its changes
		if self.calendars.is_empty() && !self.watch.is_empty() {
			bevybail!(
				"name the `calendars` to watch, each an id as \
				 `calendars/list` has it"
			);
		}
		for calendar in &self.calendars {
			mount.feed(ZoomCalendarFeed {
				client: client.clone(),
				calendar: CalendarId::parse(calendar)?,
			});
		}
		OK
	}
}
