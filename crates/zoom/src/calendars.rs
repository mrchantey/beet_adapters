//! [`ZoomCalendars`], a user's calendars on the contract.
use crate::client::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Clone)]
pub(crate) struct ZoomCalendars {
	pub client: ZoomClient,
}

impl ZoomCalendars {
	/// The most of anything asked for on one page.
	const PAGE: &'static str = "250";
	/// The most calendars one question of when they are busy may name.
	const BUSY_AT_ONCE: usize = 50;

	fn event_path(calendar: &CalendarId, event: &CalendarEventId) -> Url {
		ZoomClient::events(calendar).push(event.as_str())
	}

	fn with_notice(request: Request, notice: Notice) -> Request {
		request.with_param("sendUpdates", match notice {
			Notice::Send => "all",
			Notice::Silent => "none",
		})
	}

	/// `request` for what touches `during`. Zoom counts in whole seconds and
	/// leaves out what takes no time as `during` starts, so a second more is
	/// asked for on either side.
	fn within(request: Request, during: &TimeRange) -> Request {
		let secs = |millis: i64| {
			Timestamp::from_secs(millis.div_euclid(1_000)).format_iso8601_secs()
		};
		request
			.with_param("timeMin", &secs(during.since.millis() - 1_000))
			.with_param("timeMax", &secs(during.until.millis() + 999))
			.with_param("maxResults", Self::PAGE)
	}

	/// Every item over all the pages of what `request` makes.
	async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut token = None::<SmolStr>;
		loop {
			let request = match &token {
				Some(token) => request().with_param("pageToken", token),
				None => request(),
			};
			let page = self
				.client
				.send::<WirePage<T>>(action, request, Resend::Safe)
				.await?;
			token = page.next();
			items.extend(page.items);
			if token.is_none() {
				return items.xok();
			}
		}
	}

	/// Zoom's own of an event, one that was deleted being none
	/// ([Get the event](https://developers.zoom.us/docs/api/calendar/#tag/events/GET/calendars/{calId}/events/{eventId})).
	async fn find(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<Option<WireEvent>> {
		let request = Request::get(Self::event_path(calendar, event));
		let found = self
			.client
			.send::<WireEvent>("get event", request, Resend::Safe)
			.await;
		match found {
			Err(err) if ZoomClient::is(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			found => found?.xsome().filter(|event| !event.is_canceled()).xok(),
		}
	}

	/// [`find`](Self::find), for what must be there to be changed.
	async fn get(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
	) -> Result<WireEvent> {
		self.find(calendar, event).await?.ok_or_else(|| {
			self.client.error(
				"get event",
				ApiFailureKind::NotFound,
				format!("there is no event `{event}`"),
			)
		})
	}

	/// The zone the times of `event` are in, asking the calendar for its own
	/// where one does not say.
	async fn zone_of(
		&self,
		calendar: &CalendarId,
		event: &WireEvent,
	) -> Result<TimeZoneId> {
		match event.lacks_zone() {
			true => self.client.zone(calendar).await,
			false => TimeZoneId::utc().xok(),
		}
	}

	/// The series that each of `events` is an occurrence of, by its id.
	///
	/// Zoom's reference has no field for it, so the series with an occurrence
	/// at the time of these are listed, and each is asked for
	/// [its occurrences](https://developers.zoom.us/docs/api/calendar/#tag/events/GET/calendars/{calId}/events/{eventId}/instances)
	/// then, but where an event is named after its series as Google Calendar
	/// names one.
	async fn series(
		&self,
		calendar: &CalendarId,
		events: &[WireEvent],
		zone: &TimeZoneId,
	) -> Result<HashMap<SmolStr, CalendarEventId>> {
		let mut found = HashMap::default();
		// 1. those that say, and the time of the rest
		let mut unsaid = Vec::<&SmolStr>::new();
		let mut during = None::<TimeRange>;
		for event in events.iter().filter(|event| !event.is_series()) {
			if let Some(series) = &event.recurring_event_id {
				found.insert(event.id.clone(), CalendarEventId::parse(series)?);
				continue;
			}
			let range = event.span(zone)?.range_in(zone)?;
			during = Some(match during {
				Some(during) => TimeRange {
					since: during.since.min(range.since),
					until: during.until.max(range.until),
				},
				None => range,
			});
			unsaid.push(&event.id);
		}
		let Some(during) = during else {
			return found.xok();
		};
		// 2. each series then
		let list = || {
			let request = Request::get(ZoomClient::events(calendar))
				.with_param("singleEvents", "false");
			Self::within(request, &during)
		};
		let listed = self.all::<WireEvent>("list series", list).await?;
		for series in listed
			.into_iter()
			.filter(|event| event.is_series() && !event.is_canceled())
		{
			let id = CalendarEventId::parse(&series.id)?;
			let is_named = |event: &SmolStr| {
				event
					.strip_prefix(series.id.as_str())
					.is_some_and(|rest| rest.starts_with('_'))
			};
			let mut occurrences = unsaid
				.iter()
				.copied()
				.filter(|event| is_named(event))
				.cloned()
				.collect::<Vec<_>>();
			if occurrences.is_empty() {
				let instances = || {
					let path =
						Self::event_path(calendar, &id).push("instances");
					Self::within(Request::get(path), &during)
				};
				occurrences = self
					.all::<WireEvent>("list occurrences", instances)
					.await?
					.into_iter()
					.map(|event| event.id)
					.collect();
			}
			found.extend(
				occurrences.into_iter().map(|event| (event, id.clone())),
			);
		}
		found.xok()
	}

	/// What `event` is an occurrence of, `None` for one alone and for a series.
	async fn series_of(
		&self,
		calendar: &CalendarId,
		event: &WireEvent,
		zone: &TimeZoneId,
	) -> Result<Option<CalendarEventId>> {
		if event.is_series() {
			return None.xok();
		}
		self.series(calendar, core::slice::from_ref(event), zone)
			.await?
			.remove(&event.id)
			.xok()
	}

	/// Change the fields in `body`, its start and end among them
	/// ([Update the event](https://developers.zoom.us/docs/api/calendar/#tag/events/PATCH/calendars/{calId}/events/{eventId})).
	async fn patch(
		&self,
		calendar: &CalendarId,
		event: &CalendarEventId,
		body: &serde_json::Value,
		notice: Notice,
	) -> Result<WireEvent> {
		let request = Request::patch(Self::event_path(calendar, event));
		let request =
			Self::with_notice(request, notice).with_json_body(body)?;
		self.client
			.send("update event", request, ZoomClient::repeatable())
			.await
	}

	/// When each of `ids` is busy
	/// ([Query freebusy](https://developers.zoom.us/docs/api/calendar/#tag/freebusy/POST/calendars/freeBusy)).
	async fn free_busy(
		&self,
		ids: &[SmolStr],
		during: TimeRange,
	) -> Result<WireFreeBusy> {
		let items = ids.iter().map(|id| json!({ "id": id }));
		let body = json!({
			"timeMin": during.since.format_iso8601(),
			"timeMax": during.until.format_iso8601(),
			"items": items.collect::<Vec<_>>(),
		});
		let path = ZoomClient::path(["calendars", "freeBusy"]);
		let request = Request::post(path).with_json_body(&body)?;
		self.client
			.send("query free busy", request, Resend::Safe)
			.await
	}

	/// The busy times of `id` in an answer, `None` where it may not be seen.
	fn busy_in(
		&self,
		answer: &WireFreeBusy,
		id: &str,
		as_of: Timestamp,
	) -> Result<Option<BusyTimes>> {
		// an address may come back in another case
		let calendar = |id: &str| {
			answer
				.calendars
				.iter()
				.find(|calendar| calendar.id.eq_ignore_ascii_case(id))
		};
		let group = answer
			.groups
			.iter()
			.find(|group| group.id.eq_ignore_ascii_case(id));
		// 1. itself, or everybody of a group, one of whom left out is not free
		let (calendars, errors) = match (calendar(id), group) {
			(Some(calendar), _) => (vec![calendar], Vec::new()),
			(None, Some(group)) => {
				let calendars = group
					.calendars
					.iter()
					.map(|id| calendar(id))
					.collect::<Option<Vec<_>>>();
				match calendars {
					Some(calendars) => {
						(calendars, group.errors.iter().collect())
					}
					None => return None.xok(),
				}
			}
			(None, None) => return None.xok(),
		};
		// 2. nor is one that cannot be seen
		let reason = errors
			.into_iter()
			.chain(calendars.iter().flat_map(|calendar| &calendar.errors))
			.find_map(|error| error.reason.as_deref());
		match reason {
			None => {}
			Some("notFound") => return None.xok(),
			Some(reason) => {
				return Err(self.client.error(
					"query free busy",
					ApiFailureKind::Unknown,
					format!("Zoom cannot say of `{id}`: {reason}"),
				));
			}
		}
		// 3. together
		let instant = |time: &str| {
			Timestamp::parse_rfc3339(time)
				.ok_or_else(|| bevyhow!("Zoom gives a time that is not one"))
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

impl ProductProvider for ZoomCalendars {
	fn id(&self) -> &'static str { Zoom::ID }
	fn describe(&self) -> String {
		format!("zoom calendars of {}", self.client.account.name())
	}
}

impl CalendarProvider for ZoomCalendars {
	fn lacks(&self, ability: CalendarAbility) -> Option<&'static str> {
		match ability {
			CalendarAbility::ConditionalWrites => Some(
				"Zoom gives an event's `etag`, and no page of it says a write \
				 may name the one it expects: reading it first leaves a \
				 moment in which it changes",
			),
			CalendarAbility::Keyed => Some(
				"Zoom gives each event its id, one it imports too, and names \
				 no key a request may carry: an event of the same title and \
				 time may be somebody's own",
			),
			CalendarAbility::Write
			| CalendarAbility::Respond
			| CalendarAbility::BusyOf
			| CalendarAbility::Invites
			| CalendarAbility::SilentWrites
			| CalendarAbility::Live => None,
		}
	}

	/// ([List calendars](https://developers.zoom.us/docs/api/calendar/#tag/calendarlist/GET/calendars/users/{userIdentifier}/calendarList))
	fn list(&self) -> Reply<Vec<Calendar>> {
		let this = self.clone();
		Box::pin(async move {
			let request = || {
				Request::get(ZoomClient::path([
					"calendars",
					"users",
					"me",
					"calendarList",
				]))
				.with_param("maxResults", Self::PAGE)
			};
			this.all::<WireCalendar>("list calendars", request)
				.await?
				.into_iter()
				.filter(|calendar| !calendar.deleted)
				.map(WireCalendar::calendar)
				.collect()
		})
	}

	/// ([List events](https://developers.zoom.us/docs/api/calendar/#tag/events/GET/calendars/{calId}/events)),
	/// what is outside of `during` being left out here.
	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. a page of them
			let request = Request::get(ZoomClient::events(&calendar))
				.with_param("singleEvents", "true")
				.with_param("orderBy", "startTime");
			let mut request = Self::within(request, &during);
			if let Some(page) = &page {
				request = request.with_param("pageToken", page.as_str());
			}
			let page = this
				.client
				.send::<WirePage<WireEvent>>(
					"list events",
					request,
					Resend::Safe,
				)
				.await?;
			let next = page.next().map(PageCursor::new);
			let zone = ZoomClient::zone_of(page.time_zone.as_deref());
			// 2. those within it
			let mut events = Vec::new();
			for mut event in page.items {
				if event.is_canceled() {
					continue;
				}
				// each is one occurrence, whatever is said of its rule
				event.recurrence.clear();
				if event.span(&zone)?.touches(&during, &zone)? {
					events.push(event);
				}
			}
			// 3. each with its series
			let mut series = this.series(&calendar, &events, &zone).await?;
			Paged {
				items: events
					.into_iter()
					.map(|event| {
						let series = series.remove(&event.id);
						event.into_event(&zone, series)
					})
					.collect::<Result<_>>()?,
				next,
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
				this.client.error(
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
			let Some(event) = this.find(&calendar, &event).await? else {
				return None.xok();
			};
			let zone = this.zone_of(&calendar, &event).await?;
			let series = this.series_of(&calendar, &event, &zone).await?;
			event.into_event(&zone, series)?.xsome().xok()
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

	/// ([Insert a new event](https://developers.zoom.us/docs/api/calendar/#tag/events/POST/calendars/{calId}/events))
	fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		notice: Notice,
		_: CallToken,
	) -> Reply<CalendarEvent> {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::post(ZoomClient::events(&calendar));
			let request = Self::with_notice(request, notice)
				.with_json_body(&WireEvent::write(&event)?)?;
			let created = this
				.client
				.send::<WireEvent>("create event", request, Resend::Once {
					look: "look in the calendar at its time",
				})
				.await?;
			// a time that comes back without its zone is in the one sent
			let zone = match &event.span {
				EventSpan::Times(span) => span.start.zone.clone(),
				EventSpan::Days(_) => TimeZoneId::utc(),
			};
			created.into_event(&zone, None)
		})
	}

	/// The event is read first, since Zoom takes no change without its times,
	/// and its attendees as a whole list.
	fn update(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		update: EventUpdate,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply<CalendarEvent> {
		if unless_changed.is_some() {
			return Unsupported::reply(
				self,
				CalendarAbility::ConditionalWrites,
			);
		}
		let this = self.clone();
		Box::pin(async move {
			// 1. what it is, nothing being asked once it is written
			let found = this.get(&calendar, &event).await?;
			let zone = this.zone_of(&calendar, &found).await?;
			let series = this.series_of(&calendar, &found, &zone).await?;
			// 2. what it is to be
			let Some(body) = found.write_update(&update)? else {
				return found.into_event(&zone, series);
			};
			this.patch(&calendar, &event, &body, notice)
				.await?
				.into_event(&zone, series)
		})
	}

	/// ([Delete the event](https://developers.zoom.us/docs/api/calendar/#tag/events/DELETE/calendars/{calId}/events/{eventId})),
	/// one already gone from a calendar there is being as it was asked for.
	fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		if unless_changed.is_some() {
			return Unsupported::reply(
				self,
				CalendarAbility::ConditionalWrites,
			);
		}
		let this = self.clone();
		Box::pin(async move {
			let request = Request::delete(Self::event_path(&calendar, &event));
			let removed = this
				.client
				.api
				.send(
					"delete event",
					Self::with_notice(request, notice),
					ZoomClient::repeatable(),
				)
				.await;
			match removed {
				Err(err) if ZoomClient::is(&err, ApiFailureKind::NotFound) => {
					this.client.zone(&calendar).await.map(drop)
				}
				removed => removed.map(drop),
			}
		})
	}

	/// By the attendee whose address is the calendar's, a calendar's id being
	/// the email of whoever's it is. Zoom has no method to answer by, so the
	/// attendees are written back with that one answer changed.
	fn respond(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let address = calendar.as_str();
			let found = this.get(&calendar, &event).await?;
			let Some(body) = found.write_response(address, &response)? else {
				bevybail!(
					"nobody invited `{calendar}` to the event `{event}`, so \
					 there is nothing to answer"
				);
			};
			if found.response_of(address).as_ref() == Some(&response) {
				return OK;
			}
			let written = this.patch(&calendar, &event, &body, notice).await?;
			match written.response_of(address) == Some(response) {
				true => OK,
				false => Err(this.client.error(
					"update event",
					ApiFailureKind::Forbidden,
					format!("Zoom left the answer to `{event}` as it was"),
				)),
			}
		})
	}
}
