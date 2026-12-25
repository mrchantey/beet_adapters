//! The calendar contract's routes. One that changes an event says each time
//! whether the people in it are told.
use crate::prelude::*;
use beet::prelude::*;

/// The calendars this account reaches.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsList(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let calendars = Calendars::of(&cx.caller).await?.list().await?;
	MediaBytes::serialize(MediaType::Json, &calendars)
}

/// The events touching a span of time, each occurrence of a series apart.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsEvents(
	/// The calendar's id.
	#[param(path)]
	calendar: SmolStr,
	/// From this instant, ie `2026-12-24T09:00:00+11:00`.
	#[param]
	since: SmolStr,
	/// Up to but not including this one.
	#[param]
	until: SmolStr,
	/// Where to go on from, a last answer's `next`.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let events = Calendars::of(&cx.caller)
		.await?
		.events(
			CalendarId::parse(&calendar)?,
			parse_during(&since, &until)?,
			page.map(PageCursor::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &events)
}

/// One event, a series or one occurrence of it, `null` where it is gone.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsEvent(
	/// The calendar's id.
	#[param(path)]
	calendar: SmolStr,
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let event = Calendars::of(&cx.caller)
		.await?
		.event(
			CalendarId::parse(&calendar)?,
			CalendarEventId::parse(&event)?,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// When a calendar is busy, and when that was true.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsBusy(
	/// The calendar's id.
	#[param(path)]
	calendar: SmolStr,
	/// From this instant, ie `2026-12-24T09:00:00+11:00`.
	#[param]
	since: SmolStr,
	/// Up to but not including this one.
	#[param]
	until: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let busy = Calendars::of(&cx.caller)
		.await?
		.busy(CalendarId::parse(&calendar)?, parse_during(&since, &until)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &busy)
}

/// What [`CalendarsBusyOf`] reads as its JSON body, an address being in no log.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarsBusyOfInput {
	/// Each person's email.
	pub addresses: Vec<SmolStr>,
	pub during: TimeRange,
}

/// When other people are busy, as far as this account may look.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsBusyOf(
	cx: ActionContext<CalendarsBusyOfInput>,
) -> Result<MediaBytes> {
	let busy = Calendars::of(&cx.caller)
		.await?
		.busy_of(cx.input.addresses, cx.input.during)
		.await?;
	MediaBytes::serialize(MediaType::Json, &busy)
}

/// What [`CalendarsCreate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarsCreateInput {
	pub calendar: CalendarId,
	pub event: NewEvent,
	/// Whether the people invited are told.
	pub notice: Notice,
	/// Names this act, so asking again creates once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Put an event in a calendar.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsCreate(
	cx: ActionContext<CalendarsCreateInput>,
) -> Result<MediaBytes> {
	let calendars = Calendars::of(&cx.caller).await?;
	let input = cx.input;
	let token = input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let event = calendars
		.create(input.calendar, input.event, input.notice, token)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// What [`CalendarsUpdate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarsUpdateInput {
	pub calendar: CalendarId,
	pub event: CalendarEventId,
	pub update: EventUpdate,
	/// Refused where the event is no longer at this revision.
	#[serde(default)]
	pub unless_changed: Option<EventRevision>,
	/// Whether the people involved are told.
	pub notice: Notice,
}

/// Change a series, or one occurrence and no other.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsUpdate(
	cx: ActionContext<CalendarsUpdateInput>,
) -> Result<MediaBytes> {
	let calendars = Calendars::of(&cx.caller).await?;
	let input = cx.input;
	let event = calendars
		.update(
			input.calendar,
			input.event,
			input.update,
			input.unless_changed,
			input.notice,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &event)
}

/// Remove an event, a whole series where the id is the series'.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsRemove(
	/// The calendar's id.
	#[param(path)]
	calendar: SmolStr,
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	/// Refuse where the event is no longer at this revision.
	#[param]
	unless_changed: Option<SmolStr>,
	/// Whether the people involved are told, `send` or `silent`.
	#[param]
	notice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	Calendars::of(&cx.caller)
		.await?
		.remove(
			CalendarId::parse(&calendar)?,
			CalendarEventId::parse(&event)?,
			unless_changed
				.map(|revision| EventRevision::parse(&revision))
				.transpose()?,
			notice.parse()?,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Answer an invitation.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn CalendarsRespond(
	/// The calendar's id.
	#[param(path)]
	calendar: SmolStr,
	/// The event's id.
	#[param(path)]
	event: SmolStr,
	/// `accepted`, `tentative` or `declined`.
	#[param]
	response: SmolStr,
	/// Whether the organizer is told, `send` or `silent`.
	#[param]
	notice: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	Calendars::of(&cx.caller)
		.await?
		.respond(
			CalendarId::parse(&calendar)?,
			CalendarEventId::parse(&event)?,
			response.parse()?,
			notice.parse()?,
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The event a call would create and the calendar it would be in, for whoever
/// is asked to consent to it.
pub(super) async fn describe_new_event(
	cx: ActionContext<Request>,
) -> Result<String> {
	let input = cx.input.body.into_json::<CalendarsCreateInput>().await?;
	let calendar = Calendars::of(&cx.caller)
		.await?
		.list()
		.await?
		.into_iter()
		.find(|calendar| calendar.id == input.calendar)
		.map(|calendar| calendar.name)
		// one a product takes and does not list, ie google's `primary`
		.unwrap_or_else(|| input.calendar.to_string().into());
	format!(
		"`{}`, {}, in the calendar `{}`",
		input.event.title,
		input.event.span.line()?,
		calendar
	)
	.xok()
}

/// The event a call's body names, as it now stands.
pub(super) async fn describe_updated_event(
	cx: ActionContext<Request>,
) -> Result<String> {
	let input = cx.input.body.into_json::<CalendarsUpdateInput>().await?;
	let calendars = Calendars::of(&cx.caller).await?;
	event_line(&calendars, input.calendar, input.event).await
}

/// The event a call's path names, as it now stands.
pub(super) async fn describe_event(
	cx: ActionContext<Request>,
) -> Result<String> {
	let calendar = CalendarId::parse(&Verb::argument(&cx.input, "calendar")?)?;
	let event = CalendarEventId::parse(&Verb::argument(&cx.input, "event")?)?;
	let calendars = Calendars::of(&cx.caller).await?;
	event_line(&calendars, calendar, event).await
}

/// An event by its title, its time and who is in it, by its id where the
/// product reads no one event back.
async fn event_line(
	calendars: &Calendars,
	calendar: CalendarId,
	event: CalendarEventId,
) -> Result<String> {
	if !calendars.supports(CalendarAbility::Write) {
		return format!("the event of id `{event}`").xok();
	}
	let found = calendars
		.event(calendar, event.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no event `{event}`"))?;
	let mut line = format!("`{}`, {}", found.title, found.span.line()?);
	if !found.attendees.is_empty() {
		let attendees = found
			.attendees
			.iter()
			.map(|attendee| {
				attendee.name.as_ref().unwrap_or(&attendee.address).as_str()
			})
			.collect::<Vec<_>>();
		line.push_str(&format!(", with {}", attendees.join(", ")));
	}
	line.xok()
}

impl EventSpan {
	/// When it is, for a person to read.
	pub(crate) fn line(&self) -> Result<String> {
		match self {
			Self::Days(days) => days.to_string().xok(),
			Self::Times(span) => format!(
				"{} to {}",
				span.start.format_rfc3339()?,
				span.end.format_rfc3339()?
			)
			.xok(),
		}
	}
}

/// The range two flags name.
fn parse_during(since: &str, until: &str) -> Result<TimeRange> {
	let instant = |text: &str| {
		Timestamp::parse_rfc3339(text).ok_or_else(|| {
			bevyhow!("`{text}` is no instant, ie `2026-12-24T09:00:00+11:00`")
		})
	};
	TimeRange::new(instant(since)?, instant(until)?)
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_flags() {
		let during = parse_during(
			"2026-12-24T09:00:00+11:00",
			"2026-12-24T10:00:00+11:00",
		)
		.unwrap();
		(during.until.secs() - during.since.secs()).xpect_eq(3600);
		parse_during("tomorrow", "2026-12-24T10:00:00Z").unwrap_err();
		"send".parse::<Notice>().unwrap().xpect_eq(Notice::Send);
		// a notice is never guessed
		"".parse::<Notice>().unwrap_err();
		"waiting".parse::<AttendeeResponse>().unwrap_err();
	}
}
