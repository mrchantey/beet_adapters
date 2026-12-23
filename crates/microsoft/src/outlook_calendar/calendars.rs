//! [`OutlookCalendars`], a person's calendars on the contract.
use super::product::*;
use super::recurrence::*;
use super::types::*;
use super::zone::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone)]
pub(super) struct OutlookCalendars {
	pub api: GraphApi,
}

impl OutlookCalendars {
	/// How many events a page holds with everything they say, and how many
	/// calendars.
	const PAGE: &'static str = "100";
	/// The most a view of a calendar holds on a page
	/// ([List calendarView](https://learn.microsoft.com/en-us/graph/api/calendar-list-calendarview)).
	const MOST: &'static str = "1000";
	/// Whom one question of when they are busy may name, and how long a time
	/// ([Limits and error conditions](https://learn.microsoft.com/en-us/graph/outlook-get-free-busy-schedule#limits-and-error-conditions)).
	const BUSY_AT_ONCE: usize = 20;
	const BUSY_FOR: Duration = Duration::from_secs(61 * 24 * 60 * 60);
	/// What a day begun in another zone than the mailbox's may be off by.
	const DAY: i64 = 24 * 60 * 60 * 1_000;
	/// Why nothing is written silently where people are invited.
	const TELLS: &'static str = "Outlook itself sends each invitation, change \
		and cancellation, no parameter of Graph stops it, and `isDraft`, which \
		says one is yet to be sent, is only read";

	/// The path under one calendar.
	pub fn path<'a>(
		calendar: &CalendarId,
		segments: impl IntoIterator<Item = &'a str>,
	) -> Url {
		segments
			.into_iter()
			.fold(GraphApi::me(["calendars", calendar.as_str()]), Url::push)
	}

	fn event_path(calendar: &CalendarId, event: &CalendarEventId) -> Url {
		Self::path(calendar, ["events", event.as_str()])
	}

	/// Have what `request` answers say each body in plain words.
	fn in_words(request: Request) -> Request {
		GraphApi::preferring(request, r#"outlook.body-content-type="text""#)
	}

	async fn find(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<Option<OutlookEvent>> {
		let request = Request::get(Self::event_path(calendar, event))
			.with_param("$select", OutlookEvent::FIELDS);
		self.api.find("get event", Self::in_words(request)).await
	}

	/// [`find`](Self::find), for what must be there to be changed.
	async fn get(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<OutlookEvent> {
		self.find(calendar, event).await?.ok_or_else(|| {
			self.api.failure(
				"get event",
				ApiFailureKind::NotFound,
				format!("there is no event `{event}`"),
			)
		})
	}

	/// What Windows calls the zone the person's days are in, UTC where they
	/// made one by hand
	/// ([Get user mailbox settings](https://learn.microsoft.com/en-us/graph/api/user-get-mailboxsettings)).
	async fn zone_name(&self) -> Result<SmolStr> {
		self.api
			.read::<OutlookSettings>(
				"get mailbox settings",
				Request::get(GraphApi::me(["mailboxSettings"])),
			)
			.await?
			.time_zone
			.filter(|name| WindowsZone::read(name).is_some())
			.unwrap_or_else(|| "UTC".into())
			.xok()
	}

	async fn zone(&self) -> Result<TimeZoneId> {
		WindowsZone::read(&self.zone_name().await?)
			.unwrap_or_else(TimeZoneId::utc)
			.xok()
	}

	/// The address of whose calendar it is
	/// ([Get calendar](https://learn.microsoft.com/en-us/graph/api/calendar-get)).
	async fn owner(&self, calendar: &CalendarId) -> Result<Option<SmolStr>> {
		let request = Request::get(Self::path(calendar, []))
			.with_param("$select", "owner");
		self.api
			.read::<OutlookCalendarOwner>("get calendar", request)
			.await?
			.owner
			.and_then(|owner| owner.address)
			.xok()
	}

	/// `events` as the contract has them, asking whose the calendar is and in
	/// which zone only where one does not say.
	async fn read(
		&self,
		calendar: &CalendarId,
		events: Vec<OutlookEvent>,
	) -> Result<Vec<CalendarEvent>> {
		let zone = match events.iter().any(OutlookEvent::lacks_zone) {
			true => self.zone().await?,
			false => TimeZoneId::utc(),
		};
		let owner = match events.iter().any(OutlookEvent::lacks_owner) {
			true => self.owner(calendar).await?,
			false => None,
		};
		events
			.into_iter()
			.map(|event| event.into_event(&zone, owner.as_deref()))
			.collect()
	}

	async fn read_one(
		&self,
		calendar: &CalendarId,
		event: OutlookEvent,
	) -> Result<CalendarEvent> {
		self.read(calendar, vec![event])
			.await?
			.pop()
			.ok_or_else(|| bevyhow!("one event reads as one"))
	}

	/// Asks for the events of `during` and of a day to each side, whole days
	/// being of whichever zone they were written in
	/// ([List calendarView](https://learn.microsoft.com/en-us/graph/api/calendar-list-calendarview)).
	fn view(calendar: &CalendarId, during: &TimeRange) -> Request {
		let bound = |millis| Timestamp::from_millis(millis).format_iso8601();
		Request::get(Self::path(calendar, ["calendarView"]))
			.with_param(
				"startDateTime",
				&bound(during.since.millis() - Self::DAY),
			)
			.with_param(
				"endDateTime",
				&bound(during.until.millis() + Self::DAY),
			)
	}

	/// The properties that hold `span`, whole days being those of the mailbox.
	async fn write_span(&self, span: &EventSpan) -> Result<Json> {
		let days_in = match span {
			EventSpan::Days(_) => self.zone_name().await?,
			EventSpan::Times(_) => "UTC".into(),
		};
		OutlookMoment::write(span, &days_in)
	}

	/// Refuse to write `event` silently where Outlook would tell of it.
	fn require_silence(event: &OutlookEvent) -> Result {
		match event.tells() {
			true => Err(Unsupported {
				product: OutlookCalendar::ID,
				ability: format!("{:?}", CalendarAbility::SilentWrites).into(),
				tried: Self::TELLS,
			}
			.into()),
			false => OK,
		}
	}

	/// What `update` writes over `event`, which is as it is now.
	async fn write_over(
		&self,
		calendar: &CalendarId,
		event: &OutlookEvent,
		update: &EventUpdate,
	) -> Result<Json> {
		let mut body = OutlookEvent::write_update(update);
		// 1. its attendees, Graph taking the whole list alone
		if let Some(attendees) = event.invited(update) {
			body["attendees"] = serde_json::to_value(attendees)?;
		}
		// 2. its description, without losing how to join
		if let Some(description) = &update.description {
			body["body"] = match event.is_online() {
				true => {
					let id = CalendarEventId::parse(&event.id)?;
					let request = Request::get(Self::event_path(calendar, &id))
						.with_param("$select", "id,body");
					let html = self
						.api
						.read::<OutlookEvent>("get event", request)
						.await?
						.body
						.and_then(|body| body.content)
						.unwrap_or_default();
					OutlookEvent::online_body(description, &html)
				}
				false => OutlookEvent::body(description),
			};
		}
		// 3. its times, a series beginning when its first event does
		if let Some(span) = &update.span {
			let written = self.write_span(span).await?;
			if let Some(recurrence) = &event.recurrence {
				body["recurrence"] = OutlookRecurrence::moved(
					recurrence.clone(),
					span,
					written["start"]["timeZone"].as_str().unwrap_or("UTC"),
				)?;
			}
			for (field, value) in written.as_object().into_iter().flatten() {
				body[field] = value.clone();
			}
		}
		body.xok()
	}

	/// The event made under `token` that begins at `start`.
	async fn made(
		&self,
		calendar: &CalendarId,
		start: Timestamp,
		token: &str,
	) -> Result<Option<OutlookEvent>> {
		let next = Timestamp::from_millis(start.millis() + 1_000);
		let request = Request::get(Self::path(calendar, ["events"]))
			.with_param(
				"$filter",
				&format!(
					"start/dateTime ge {} and start/dateTime lt {}",
					GraphApi::quoted(&start.format_iso8601_secs()),
					GraphApi::quoted(&next.format_iso8601_secs())
				),
			)
			.with_param("$select", OutlookEvent::FIELDS)
			.with_param("$top", Self::PAGE);
		self.api
			.all::<OutlookEvent>("list events", Self::in_words(request))
			.await?
			.into_iter()
			.find(|event| event.transaction_id.as_deref() == Some(token))
			.xok()
	}

	/// When each of `addresses` is busy within `during`, short enough to ask of
	/// at once.
	async fn schedules(
		&self,
		addresses: &[SmolStr],
		during: TimeRange,
	) -> Result<Vec<OutlookSchedule>> {
		let moment = |time: Timestamp| {
			ZonedTime::new(time, TimeZoneId::utc())
				.format_local()
				.map(|time| json!({"dateTime": time, "timeZone": "UTC"}))
		};
		// a wall clock is told to the second
		let until = Timestamp::from_millis(during.until.millis() + 999);
		let request = Request::post(GraphApi::me(["calendar", "getSchedule"]))
			.with_json_body(&json!({
				"schedules": addresses,
				"startTime": moment(during.since)?,
				"endTime": moment(until)?,
			}))?;
		self.api
			.read::<GraphPage<OutlookSchedule>>("get schedule", request)
			.await?
			.value
			.xok()
	}

	/// The times `schedule` has taken, `None` where it may not be seen.
	fn taken(
		&self,
		schedule: &OutlookSchedule,
	) -> Result<Option<Vec<TimeRange>>> {
		if let Some(error) = &schedule.error {
			let code = error.response_code.as_deref().unwrap_or("Unknown");
			return match code {
				"ErrorMailRecipientNotFound"
				| "ErrorNoFreeBusyAccess"
				| "ErrorInvalidSmtpAddress" => None.xok(),
				code => Err(self.api.failure(
					"get schedule",
					ApiFailureKind::Unknown,
					format!("Outlook cannot say when one is busy: {code}"),
				)),
			};
		}
		schedule
			.schedule_items
			.iter()
			.filter(|item| OutlookEvent::is_taken(item.status.as_deref()))
			.map(|item| match (&item.start, &item.end) {
				(Some(start), Some(end)) => {
					TimeRange::new(start.instant()?, end.instant()?)
				}
				_ => bevybail!("Outlook says no time for when one is busy"),
			})
			.collect::<Result<Vec<_>>>()?
			.xsome()
			.xok()
	}

	fn is_refused(err: &BevyError, code: &str) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.code == code)
	}
}

impl ProductProvider for OutlookCalendars {
	fn id(&self) -> &'static str { OutlookCalendar::ID }
	fn describe(&self) -> String { "outlook calendar".into() }
}

impl CalendarProvider for OutlookCalendars {
	fn lacks(&self, ability: CalendarAbility) -> Option<&'static str> {
		match ability {
			CalendarAbility::SilentWrites => Some(Self::TELLS),
			CalendarAbility::ConditionalWrites => Some(
				"Graph gives an event's `changeKey`, and no page of it says a \
				 write may name the one it expects: reading it first leaves a \
				 moment in which it changes",
			),
			CalendarAbility::Write
			| CalendarAbility::Respond
			| CalendarAbility::BusyOf
			| CalendarAbility::Invites
			| CalendarAbility::Keyed
			| CalendarAbility::Live => None,
		}
	}

	/// ([List calendars](https://learn.microsoft.com/en-us/graph/api/user-list-calendars)),
	/// each in the zone of the mailbox.
	fn list(&self) -> Reply<Vec<Calendar>> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::get(GraphApi::me(["calendars"]))
				.with_param("$select", "id,name,canEdit")
				.with_param("$top", Self::PAGE);
			let calendars = this
				.api
				.all::<OutlookCalendarEntry>("list calendars", request)
				.await?;
			let zone = this.zone().await?;
			calendars
				.into_iter()
				.map(|calendar| {
					Calendar {
						id: CalendarId::parse(&calendar.id)?,
						name: calendar
							.name
							.filter(|name| !name.is_empty())
							.unwrap_or(calendar.id),
						zone: zone.clone(),
						access: match calendar.can_edit {
							Some(true) => CalendarAccess::Write,
							_ => CalendarAccess::Read,
						},
					}
					.xok()
				})
				.collect()
		})
	}

	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			let request = match page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => Self::view(&calendar, &during)
					.with_param("$select", OutlookEvent::FIELDS)
					.with_param("$orderby", "start/dateTime")
					.with_param("$top", Self::PAGE),
			};
			let page = this
				.api
				.read::<GraphPage<OutlookEvent>>(
					"list events",
					Self::in_words(request),
				)
				.await?;
			let found = this.read(&calendar, page.value).await?;
			let has_days = found
				.iter()
				.any(|event| matches!(event.span, EventSpan::Days(_)));
			let zone = match has_days {
				true => this.zone().await?,
				false => TimeZoneId::utc(),
			};
			let mut items = Vec::new();
			for event in found {
				if event.span.touches(&during, &zone)? {
					items.push(event);
				}
			}
			Paged {
				items,
				next: page.next.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// By its events, `getSchedule` telling only of whole people.
	fn busy(
		&self,
		calendar: CalendarId,
		during: TimeRange,
	) -> Reply<BusyTimes> {
		let this = self.clone();
		Box::pin(async move {
			let as_of = Timestamp::now();
			let request = Self::view(&calendar, &during)
				.with_param("$select", OutlookEvent::TIMES)
				.with_param("$top", Self::MOST);
			let events =
				this.api.all::<OutlookEvent>("list events", request).await?;
			let zone = this.zone().await?;
			let mut times = Vec::new();
			for event in events.iter().filter(|event| event.is_busy()) {
				let span = event.span(&zone)?;
				if span.touches(&during, &zone)? {
					times.push(span.range_in(&zone)?);
				}
			}
			BusyTimes::merged(times, as_of).xok()
		})
	}

	fn event(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
	) -> Reply<Option<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find(&calendar, &event).await? {
				Some(event) => this.read_one(&calendar, event).await?.xsome(),
				None => None,
			}
			.xok()
		})
	}

	/// ([getSchedule](https://learn.microsoft.com/en-us/graph/api/calendar-getschedule)),
	/// as often as its limits ask.
	fn busy_of(
		&self,
		addresses: Vec<SmolStr>,
		during: TimeRange,
	) -> Reply<Vec<AddressBusy>> {
		let this = self.clone();
		Box::pin(async move {
			let as_of = Timestamp::now();
			let mut found = Vec::new();
			for addresses in addresses.chunks(Self::BUSY_AT_ONCE) {
				let mut taken = addresses
					.iter()
					.map(|_| Some(Vec::new()))
					.collect::<Vec<_>>();
				let mut since = during.since;
				while since < during.until {
					// 1. as much of the time as may be asked of
					let until = Timestamp::from_millis(
						since.millis() + Self::BUSY_FOR.as_millis() as i64,
					)
					.min(during.until);
					let schedules = this
						.schedules(addresses, TimeRange { since, until })
						.await?;
					since = until;
					// 2. to whom it belongs, one left out being unseen
					for (address, taken) in addresses.iter().zip(&mut taken) {
						let schedule = schedules.iter().find(|schedule| {
							schedule.schedule_id.as_ref().is_some_and(|id| {
								id.eq_ignore_ascii_case(address)
							})
						});
						let times = match schedule {
							Some(schedule) => this.taken(schedule)?,
							None => None,
						};
						match (taken.as_mut(), times) {
							(Some(taken), Some(times)) => taken.extend(times),
							_ => *taken = None,
						}
					}
				}
				found.extend(addresses.iter().zip(taken).map(
					|(address, taken)| AddressBusy {
						address: address.clone(),
						busy:
							taken.map(|times| BusyTimes::merged(times, as_of)),
					},
				));
			}
			found.xok()
		})
	}

	/// Under a `transactionId`, by which Graph knows a create sent again
	/// ([event](https://learn.microsoft.com/en-us/graph/api/resources/event)).
	fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		_: Notice,
		token: CallToken,
	) -> Reply<CalendarEvent> {
		/// No page says how long an id is known, only that it is for retries.
		const KEPT: Duration = Duration::from_secs(10 * 60);
		let this = self.clone();
		Box::pin(async move {
			// 1. what it says and when it is
			let token = token.vendor_key().to_string();
			let mut body = OutlookEvent::write(&event);
			let written = this.write_span(&event.span).await?;
			for (field, value) in written.as_object().into_iter().flatten() {
				body[field] = value.clone();
			}
			if let Some(rule) = &event.repeats {
				body["recurrence"] =
					OutlookRecurrence::write(rule, &event.span)?;
			}
			body["transactionId"] = token.as_str().into();
			// 2. asked for once
			let request = Request::post(Self::path(&calendar, ["events"]))
				.with_json_body(&body)?;
			let created = this
				.api
				.api
				.send("create event", Self::in_words(request), Resend::Keyed {
					until: Timestamp::now() + KEPT,
				})
				.await;
			// 3. or it was before, and that is the event
			let created = match created {
				Err(err)
					if Self::is_refused(
						&err,
						"ErrorDuplicateTransactionId",
					) =>
				{
					let start = OutlookMoment::deserialize(&written["start"])?
						.instant()?;
					this.made(&calendar, start, &token).await?.ok_or_else(
						|| {
							bevyhow!(
								"an event was created under this token and \
								 has since been moved or removed"
							)
						},
					)?
				}
				created => created?.json::<OutlookEvent>()?,
			};
			this.read_one(&calendar, created).await
		})
	}

	/// ([Update event](https://learn.microsoft.com/en-us/graph/api/event-update)),
	/// reading the event first where what is written goes by what it is.
	fn update(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		update: EventUpdate,
		_: Option<EventRevision>,
		notice: Notice,
	) -> Reply<CalendarEvent> {
		let this = self.clone();
		Box::pin(async move {
			let is_plain = notice == Notice::Send
				&& update.invite.is_empty()
				&& update.uninvite.is_empty()
				&& update.span.is_none()
				&& update.description.is_none();
			let body = match is_plain {
				true => OutlookEvent::write_update(&update),
				false => {
					let known = this.get(&calendar, &event).await?;
					if notice == Notice::Silent {
						Self::require_silence(&known)?;
					}
					this.write_over(&calendar, &known, &update).await?
				}
			};
			let written = match body.as_object().is_some_and(Map::is_empty) {
				true => this.get(&calendar, &event).await?,
				false => {
					let request =
						Request::patch(Self::event_path(&calendar, &event))
							.with_json_body(&body)?;
					this.api
						.change("update event", Self::in_words(request))
						.await?
				}
			};
			this.read_one(&calendar, written).await
		})
	}

	/// ([Delete event](https://learn.microsoft.com/en-us/graph/api/event-delete)),
	/// one no longer there being as it was asked for.
	fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		_: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			if notice == Notice::Silent {
				match this.find(&calendar, &event).await? {
					Some(event) => Self::require_silence(&event)?,
					None => return OK,
				}
			}
			let request = Request::delete(Self::event_path(&calendar, &event));
			GraphApi::found(this.api.ask("delete event", request).await)
				.map(drop)
		})
	}

	/// ([accept](https://learn.microsoft.com/en-us/graph/api/event-accept),
	/// [tentativelyAccept](https://learn.microsoft.com/en-us/graph/api/event-tentativelyaccept),
	/// [decline](https://learn.microsoft.com/en-us/graph/api/event-decline)),
	/// the one write Outlook may keep to itself.
	fn respond(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let verb = match response {
				AttendeeResponse::Accepted => "accept",
				AttendeeResponse::Tentative => "tentativelyAccept",
				AttendeeResponse::Declined => "decline",
				response => bevybail!(
					"{response:?} is no answer to give: accept, accept \
					 tentatively or decline"
				),
			};
			let path = Self::event_path(&calendar, &event).push(verb);
			let request = Request::post(path).with_json_body(&json!({
				"sendResponse": notice == Notice::Send,
			}))?;
			match notice {
				// sent again it would tell the organizer twice
				Notice::Send => {
					this.api
						.act::<()>(
							"answer invitation",
							request,
							"read the event again for the answer it has",
						)
						.await
				}
				Notice::Silent => {
					this.api.ask("answer invitation", request).await.map(drop)
				}
			}
		})
	}
}
