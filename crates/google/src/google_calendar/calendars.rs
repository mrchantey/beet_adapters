//! [`GoogleCalendars`], a person's calendars on the contract.
use super::api::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone)]
pub(super) struct GoogleCalendars {
	pub api: GoogleCalendarApi,
}

impl GoogleCalendars {
	/// The most events a page may hold but for asking for more, and the most
	/// calendars.
	const PAGE: &'static str = "250";
	/// The most calendars one question of when they are busy may name.
	const BUSY_AT_ONCE: usize = 50;
	/// How often a change of the attendees is tried where others change the
	/// event meanwhile.
	const TRIES: usize = 4;
	const LOOK: &'static str = "read the event again";

	fn event_path(calendar: &CalendarId, event: &CalendarEventId) -> Url {
		GoogleCalendarApi::events(calendar.as_str()).push(event.as_str())
	}

	fn with_notice(request: Request, notice: Notice) -> Request {
		request.with_param("sendUpdates", match notice {
			Notice::Send => "all",
			Notice::Silent => "none",
		})
	}

	/// Google's own of an event, one that was deleted being none.
	async fn find(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<Option<GoogleEvent>> {
		let request = Request::get(Self::event_path(calendar, event));
		self.api
			.find::<GoogleEvent>("get event", request)
			.await?
			.filter(|event| !event.is_canceled())
			.xok()
	}

	/// [`find`](Self::find), for what must be there to be changed.
	async fn get(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<GoogleEvent> {
		self.find(calendar, event).await?.ok_or_else(|| {
			self.api.error(
				"get event",
				ApiFailureKind::NotFound,
				format!("there is no event `{event}`"),
			)
		})
	}

	/// `event` with its times in the zones they are in, asking the calendar for
	/// its own where one does not say.
	async fn read(
		&self,
		calendar: &CalendarId,
		event: GoogleEvent,
	) -> Result<CalendarEvent> {
		let zone = match event.lacks_zone() {
			true => self.api.zone(calendar).await?,
			false => TimeZoneId::utc(),
		};
		event.into_event(&zone)
	}

	/// Change the fields in `body` and no other
	/// ([patch](https://developers.google.com/workspace/calendar/api/v3/reference/events/patch)),
	/// where the event is still at `revision`.
	async fn patch(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
		body: &Json,
		revision: Option<&str>,
		notice: Notice,
		resend: Resend,
	) -> Result<GoogleEvent> {
		let request = Request::patch(Self::event_path(calendar, event));
		let request = Self::with_notice(request, notice);
		let request = Self::at_revision(request, revision);
		self.api
			.send::<GoogleEvent>(
				"update event",
				request.with_json_body(body)?,
				resend,
			)
			.await
	}

	/// Refused with `conditionNotMet` where the event is at another revision
	/// ([Get specific versions](https://developers.google.com/workspace/calendar/api/guides/version-resources)).
	fn at_revision(request: Request, revision: Option<&str>) -> Request {
		match revision {
			Some(revision) => request.with_header_raw("if-match", revision),
			None => request,
		}
	}

	fn is_changed(err: &BevyError) -> bool {
		GoogleCalendarApi::is_refused(err, "conditionNotMet")
	}

	/// How a write is sent again: it lands on the same event, unless the event
	/// it names is at another revision for having been written.
	fn resend(unless_changed: Option<&EventRevision>) -> Resend {
		match unless_changed {
			Some(_) => Resend::Once { look: Self::LOOK },
			None => GoogleReader::repeatable(),
		}
	}

	/// Invite and uninvite too, by the attendees as they stand, Google taking
	/// the whole list alone.
	async fn update_attendees(
		&self,
		calendar: &CalendarId,
		id: &CalendarEventId,
		update: &EventUpdate,
		unless_changed: Option<&EventRevision>,
		notice: Notice,
	) -> Result<GoogleEvent> {
		let mut tries = 0;
		loop {
			tries += 1;
			// 1. those there are
			let event = self.get(calendar, id).await?;
			let found = event.etag.clone();
			if unless_changed.is_some_and(|revision| {
				found.as_deref() != Some(revision.as_str())
			}) {
				return Err(CalendarError::Changed { event: id.clone() }.into());
			}
			// 2. what is new
			let mut body = GoogleEvent::write_update(update)?;
			match event.invited(update) {
				Some(attendees) => {
					body["attendees"] = serde_json::to_value(attendees)?;
				}
				None if body.as_object().is_none_or(|body| body.is_empty()) => {
					return event.xok();
				}
				None => {}
			}
			// 3. written over those and no others
			let resend = Self::resend(unless_changed);
			let written = self
				.patch(calendar, id, &body, found.as_deref(), notice, resend)
				.await;
			match written {
				Err(err)
					if Self::is_changed(&err)
						&& unless_changed.is_none()
						&& tries < Self::TRIES => {}
				written => return written,
			}
		}
	}

	/// When each of `ids` is busy
	/// ([Freebusy](https://developers.google.com/workspace/calendar/api/v3/reference/freebusy/query)).
	async fn free_busy(
		&self,
		ids: &[SmolStr],
		during: TimeRange,
	) -> Result<GoogleFreeBusy> {
		let items = ids.iter().map(|id| json!({ "id": id }));
		let body = json!({
			"timeMin": during.since.format_iso8601(),
			"timeMax": during.until.format_iso8601(),
			"items": items.collect::<Vec<_>>(),
		});
		let request = Request::post(GoogleCalendarApi::path(["freeBusy"]))
			.with_json_body(&body)?;
		self.api
			.send("query free busy", request, Resend::Safe)
			.await
	}

	/// The busy times of `id` in an answer, `None` where it may not be seen.
	fn busy_in(
		&self,
		answer: &GoogleFreeBusy,
		id: &str,
		as_of: Timestamp,
	) -> Result<Option<BusyTimes>> {
		// an address may come back in another case
		let is_its = |known: &SmolStr| known.eq_ignore_ascii_case(id);
		let calendar = |id: &str| {
			answer
				.calendars
				.iter()
				.find(|(known, _)| known.eq_ignore_ascii_case(id))
				.map(|(_, calendar)| calendar)
		};
		let group = answer.groups.iter().find(|(known, _)| is_its(known));
		// 1. itself, or everybody of a group
		let (calendars, errors) = match (calendar(id), group) {
			(Some(calendar), _) => (vec![calendar], Vec::new()),
			(None, Some((_, group))) => (
				group
					.calendars
					.iter()
					.filter_map(|id| calendar(id))
					.collect(),
				group.errors.iter().collect(),
			),
			(None, None) => return None.xok(),
		};
		// 2. one that cannot be seen is not free
		let errors = errors
			.into_iter()
			.chain(calendars.iter().flat_map(|calendar| &calendar.errors));
		for error in errors {
			if error.reason == "notFound" {
				return None.xok();
			}
			return Err(self.api.error(
				"query free busy",
				ApiFailureKind::Unknown,
				format!("Google cannot say of `{id}`: {}", error.reason),
			));
		}
		// 3. together
		let instant = |time: &str| {
			Timestamp::parse_rfc3339(time)
				.ok_or_else(|| bevyhow!("Google gives a time that is not one"))
		};
		let times = calendars
			.iter()
			.flat_map(|calendar| &calendar.busy)
			.map(|time| {
				TimeRange::new(instant(&time.start)?, instant(&time.end)?)
			})
			.collect::<Result<Vec<_>>>()?;
		BusyTimes::merged(times, as_of).xsome().xok()
	}
}

impl ProductProvider for GoogleCalendars {
	fn id(&self) -> &'static str { "google_calendar" }
	fn describe(&self) -> String { "google calendar".into() }
}

impl CalendarProvider for GoogleCalendars {
	fn lacks(&self, _: CalendarAbility) -> Option<&'static str> { None }

	/// ([calendarList.list](https://developers.google.com/workspace/calendar/api/v3/reference/calendarList/list))
	fn list(&self) -> Reply<Vec<Calendar>> {
		let this = self.clone();
		Box::pin(async move {
			let mut calendars = Vec::new();
			let mut token = None::<SmolStr>;
			loop {
				let path =
					GoogleCalendarApi::path(["users", "me", "calendarList"]);
				let mut request =
					Request::get(path).with_param("maxResults", Self::PAGE);
				if let Some(token) = &token {
					request = request.with_param("pageToken", token);
				}
				let page = this
					.api
					.send::<GooglePage<GoogleCalendarEntry>>(
						"list calendars",
						request,
						Resend::Safe,
					)
					.await?;
				for entry in page.items {
					calendars.push(entry.calendar()?);
				}
				token = page.next_page_token;
				if token.is_none() {
					return calendars.xok();
				}
			}
		})
	}

	/// ([events.list](https://developers.google.com/workspace/calendar/api/v3/reference/events/list)),
	/// which counts in whole seconds and leaves out what takes no time as
	/// `during` starts, so a second more is asked for and the rest left out
	/// here.
	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			let secs =
				|millis: i64| Timestamp::from_secs(millis.div_euclid(1_000));
			let since = secs(during.since.millis() - 1_000);
			let until = secs(during.until.millis() + 999);
			let path = GoogleCalendarApi::events(calendar.as_str());
			let mut request = Request::get(path)
				.with_param("singleEvents", "true")
				.with_param("orderBy", "startTime")
				.with_param("timeMin", &since.format_iso8601_secs())
				.with_param("timeMax", &until.format_iso8601_secs())
				.with_param("maxResults", Self::PAGE);
			if let Some(page) = &page {
				request = request.with_param("pageToken", page.as_str());
			}
			let page = this
				.api
				.send::<GooglePage<GoogleEvent>>(
					"list events",
					request,
					Resend::Safe,
				)
				.await?;
			let zone = GoogleCalendarApi::zone_of(page.time_zone.as_deref());
			let mut items = Vec::new();
			for event in page.items {
				if event.is_canceled() {
					continue;
				}
				let event = event.into_event(&zone)?;
				if event.span.touches(&during, &zone)? {
					items.push(event);
				}
			}
			Paged {
				items,
				next: page.next_page_token.map(PageCursor::new),
			}
			.xok()
		})
	}

	fn busy(
		&self,
		calendar: CalendarId,
		during: TimeRange,
	) -> Reply<BusyTimes> {
		let this = self.clone();
		Box::pin(async move {
			let as_of = Timestamp::now();
			let id = SmolStr::new(calendar.as_str());
			let answer =
				this.free_busy(core::slice::from_ref(&id), during).await?;
			this.busy_in(&answer, &id, as_of)?.ok_or_else(|| {
				this.api.error(
					"query free busy",
					ApiFailureKind::NotFound,
					format!("there is no calendar `{calendar}` to be seen"),
				)
			})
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
				Some(event) => this.read(&calendar, event).await?.xsome(),
				None => None,
			}
			.xok()
		})
	}

	fn busy_of(
		&self,
		addresses: Vec<SmolStr>,
		during: TimeRange,
	) -> Reply<Vec<AddressBusy>> {
		let this = self.clone();
		Box::pin(async move {
			let mut found = Vec::new();
			for addresses in addresses.chunks(Self::BUSY_AT_ONCE) {
				let as_of = Timestamp::now();
				let answer = this.free_busy(addresses, during).await?;
				for address in addresses {
					found.push(AddressBusy {
						address: address.clone(),
						busy: this.busy_in(&answer, address, as_of)?,
					});
				}
			}
			found.xok()
		})
	}

	/// By an id of our choosing, which Google takes once
	/// ([Create events](https://developers.google.com/workspace/calendar/api/guides/create-events)).
	fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		notice: Notice,
		token: CallToken,
	) -> Reply<CalendarEvent> {
		/// An id is taken for good, so this is only how long one call tries.
		const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
		let this = self.clone();
		Box::pin(async move {
			// 1. asked for under the token
			let id = token.vendor_key().simple().to_string();
			let mut body = GoogleEvent::write(&event)?;
			body["id"] = id.as_str().into();
			let resend = Resend::Keyed {
				until: Timestamp::now() + KEPT,
			};
			let path = GoogleCalendarApi::events(calendar.as_str());
			let request = Self::with_notice(Request::post(path), notice)
				.with_json_body(&body)?;
			let created = this.api.send("create event", request, resend).await;
			// 2. or it was before, and that is the event
			let id = CalendarEventId::parse(&id)?;
			let created = match created {
				Err(err)
					if GoogleCalendarApi::is_refused(&err, "duplicate") =>
				{
					let request =
						Request::get(Self::event_path(&calendar, &id));
					this.api.send("get event", request, resend).await?
				}
				created => created?,
			};
			if GoogleEvent::is_canceled(&created) {
				bevybail!(
					"the event `{id}` was created under this token and has \
					 since been removed"
				);
			}
			this.read(&calendar, created).await
		})
	}

	fn update(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		update: EventUpdate,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply<CalendarEvent> {
		let this = self.clone();
		Box::pin(async move {
			let revision = unless_changed.as_ref();
			let body = GoogleEvent::write_update(&update)?;
			let is_plain = update.invite.is_empty()
				&& update.uninvite.is_empty()
				&& body.as_object().is_some_and(|body| !body.is_empty());
			let written = match is_plain {
				true => {
					this.patch(
						&calendar,
						&event,
						&body,
						revision.map(EventRevision::as_str),
						notice,
						Self::resend(revision),
					)
					.await
				}
				false => {
					this.update_attendees(
						&calendar, &event, &update, revision, notice,
					)
					.await
				}
			};
			let written = match written {
				Err(err) if Self::is_changed(&err) => {
					return Err(CalendarError::Changed { event }.into());
				}
				written => written?,
			};
			if written.is_canceled() {
				return Err(this.api.error(
					"update event",
					ApiFailureKind::NotFound,
					format!("the event `{event}` was removed"),
				));
			}
			this.read(&calendar, written).await
		})
	}

	/// ([events.delete](https://developers.google.com/workspace/calendar/api/v3/reference/events/delete)),
	/// one already deleted being as it was asked for.
	fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let revision = unless_changed.as_ref();
			let request = Request::delete(Self::event_path(&calendar, &event));
			let request = Self::at_revision(
				Self::with_notice(request, notice),
				revision.map(EventRevision::as_str),
			);
			let resend = Self::resend(revision);
			match this.api.api.send("delete event", request, resend).await {
				Err(err) if GoogleCalendarApi::is_refused(&err, "deleted") => {
					OK
				}
				Err(err) if Self::is_changed(&err) => {
					Err(CalendarError::Changed { event }.into())
				}
				removed => removed.map(drop),
			}
		})
	}

	/// By the one attendee this person is, the others being said to be left out.
	fn respond(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let found = this.get(&calendar, &event).await?;
			let Some(mut own) =
				found.attendees.into_iter().find(|one| one.is_self)
			else {
				bevybail!(
					"nobody invited this calendar's owner to the event \
					 `{event}`, so there is nothing to answer"
				);
			};
			own.response_status = GoogleAttendee::status(&response).xsome();
			let body = json!({"attendeesOmitted": true, "attendees": [own]});
			let resend = GoogleReader::repeatable();
			this.patch(&calendar, &event, &body, None, notice, resend)
				.await
				.map(drop)
		})
	}
}
