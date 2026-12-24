//! [`IcsFeed`], a calendar read by its address alone.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// Another place's taken nights from its secret `.ics` url, on [`Calendars`],
/// for a place whose API offers no more. One calendar, only read.
///
/// ```bsx
/// <IcsFeed place="lakeside-lets" url="LAKESIDE_CALENDAR" zone="Australia/Sydney"/>
/// ```
///
/// - **One that fails keeps what it last read**, a calendar's
///   [`busy`](Calendars::busy) saying how long ago that was. One never read is
///   an error, and never a calendar with nothing in it.
/// - **What it cannot read is an error, and never free**: an event that
///   repeats is [`CalendarError::Unexpanded`], there being no server to ask
///   when it does.
/// - **The url is a secret**, since whoever has it reads the calendar, and is
///   in no error or log. One written `webcal://` is asked for by https.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<IcsFeed>)]
pub struct IcsFeed {
	/// The place it is of, a name of the scene's own, which a
	/// [`ServeBusyFeed`] to the same place calls its subscriber.
	pub place: SmolStr,
	/// The name of the secret holding the url, which is the calendar's id.
	pub url: SmolStr,
	/// Where the place is, whose midnights its days begin at, ie
	/// `Australia/Sydney`.
	pub zone: SmolStr,
	/// The least time between two fetches, an hour by default.
	#[reflect(default = "IcsFeed::hourly")]
	pub refresh: Duration,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl IcsFeed {
	fn hourly() -> Duration { Duration::from_secs(60 * 60) }
}

impl ProductTag for IcsFeed {
	const ID: &'static str = "ics_feed";
	fn source(&self) -> ProductSource { ProductSource::Address }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let address =
			Arc::new(FeedAddress(mount.secret(&self.url).required(format!(
				"copy the address `{}` exports its calendar at",
				self.place
			))));
		let api =
			ApiClient::new(Self::ID, Url::default(), address, StatusReader);
		mount.contract(Calendars::new(IcsCalendar {
			calendar: Calendar {
				id: CalendarId::parse(&self.url)?,
				name: self.place.clone(),
				zone: TimeZoneId::parse(&self.zone)?,
				access: CalendarAccess::Read,
			},
			refresh: self.refresh,
			api: mount.transported(api)?,
			held: default(),
		}))
	}
}

/// Sends a request to the secret address, so that nothing but the request ever
/// holds it and what fails is cleared of it.
struct FeedAddress(StoredSecret);

impl RequestAuth for FeedAddress {
	fn authorize(
		&self,
		mut request: Request,
	) -> SendBoxedFuture<Result<Request>> {
		let secret = self.0.clone();
		Box::pin(async move {
			let address = secret
				.get()
				.await?
				.ok_or_else(|| bevyhow!("{} is empty", secret.describe()))?;
			let address = address.expose().trim();
			let address = match address.split_once("://") {
				Some((scheme, rest))
					if scheme.eq_ignore_ascii_case("webcal") =>
				{
					format!("https://{rest}")
				}
				_ => address.to_string(),
			};
			// neither error quotes what it was given
			let url = Url::parse(&address)
				.ok()
				.filter(|url| url.scheme().is_secure() || url.is_loopback())
				.ok_or_else(|| {
					bevyhow!("{} holds no `https://` url", secret.describe())
				})?;
			*request.url_mut() = url;
			request.xok()
		})
	}
}

/// The calendar at the end of an [`IcsFeed`]'s url.
#[derive(Clone)]
struct IcsCalendar {
	calendar: Calendar,
	refresh: Duration,
	api: ApiClient,
	/// Held while it is fetched, so that whoever asks meanwhile waits for that
	/// answer.
	held: Arc<async_lock::Mutex<Option<ReadFeed>>>,
}

/// What a feed held when it was last read.
#[derive(Clone)]
struct ReadFeed {
	events: Arc<Vec<CalendarEvent>>,
	/// When it was asked for what it answered.
	read: Timestamp,
	/// When it was last asked, whatever came of it.
	asked: Timestamp,
}

impl IcsCalendar {
	/// What it holds, asked again once `refresh` has passed.
	async fn current(&self) -> Result<ReadFeed> {
		let mut held = self.held.lock().await;
		let now = Timestamp::now();
		if let Some(feed) = held.as_ref()
			&& now < feed.asked + self.refresh
		{
			return feed.clone().xok();
		}
		match (self.fetch().await, held.as_mut()) {
			(Ok(events), _) => {
				let feed = ReadFeed {
					events: Arc::new(events),
					read: now,
					asked: now,
				};
				*held = Some(feed.clone());
				feed.xok()
			}
			// one that repeats will next time too, so it is not waited out
			(Err(err), Some(feed)) if !err.is::<CalendarError>() => {
				warn!(
					"the feed of `{}` keeps what it read at {}: {err}",
					self.calendar.name,
					feed.read.format_iso8601_secs()
				);
				feed.asked = now;
				feed.clone().xok()
			}
			(Err(err), _) => Err(err),
		}
	}

	async fn fetch(&self) -> Result<Vec<CalendarEvent>> {
		let request =
			Request::get("").with_header_raw("accept", "text/calendar");
		let answer = self
			.api
			.send(
				&format!("read the calendar of `{}`", self.calendar.name),
				request,
				Resend::Safe,
			)
			.await?;
		self.read(&answer.body)
	}

	/// Every event of a file.
	///
	/// # Errors
	/// Errors where any of it cannot be read, naming the event and nothing
	/// else of what it holds.
	fn read(&self, body: &[u8]) -> Result<Vec<CalendarEvent>> {
		let file = IcalComponent::parse_bytes(body)
			.map_err(|err| self.unread("its feed", err))?;
		if file.children("VFREEBUSY").next().is_some() {
			return Err(self.unread(
				"its feed",
				bevyhow!("it holds free and busy periods, and no events"),
			));
		}
		let zones = IcalZones {
			calendar: &file,
			floating: &self.calendar.zone,
		};
		file.children("VEVENT")
			.enumerate()
			.map(|(index, event)| {
				let uid = SmolStr::new(event.text("UID"));
				if event.repeats() {
					return Err(CalendarError::Unexpanded { uid }.into());
				}
				Self::read_event(&zones, event, index).map_err(|err| {
					self.unread(&format!("its event `{uid}`"), err)
				})
			})
			.collect()
	}

	/// One event, whoever was asked to it not being read.
	fn read_event(
		zones: &IcalZones,
		event: &IcalComponent,
		index: usize,
	) -> Result<CalendarEvent> {
		let uid =
			Some(SmolStr::new(event.text("UID"))).filter(|uid| !uid.is_empty());
		// an occurrence moved has its series' `UID`
		let id = [
			uid.clone()
				.unwrap_or_else(|| format!("event-{index}").into()),
			event
				.get("RECURRENCE-ID")
				.map(|time| format!("@{}", time.value).into())
				.unwrap_or_default(),
		]
		.concat()
		.replace('/', "-");
		CalendarEvent {
			id: CalendarEventId::parse(&id)?,
			series: None,
			uid,
			title: event.text("SUMMARY"),
			description: event.text("DESCRIPTION"),
			location: event.text("LOCATION"),
			span: zones.span(event)?,
			status: event.status(),
			is_busy: event.is_busy(),
			attendees: Vec::new(),
			join_url: None,
			repeats: None,
			revision: None,
		}
		.xok()
	}

	fn unread(&self, what: &str, err: BevyError) -> BevyError {
		bevyhow!("`{}`: {what} cannot be read: {err}", self.calendar.name)
	}

	/// The events touching `during` in `calendar`, and when that was so.
	async fn touching(
		&self,
		action: &str,
		calendar: &CalendarId,
		during: &TimeRange,
	) -> Result<(Vec<CalendarEvent>, Timestamp)> {
		if *calendar != self.calendar.id {
			return Err(ApiError {
				product: IcsFeed::ID.into(),
				action: action.into(),
				failure: ApiFailure::new(
					ApiFailureKind::NotFound,
					format!(
						"there is no calendar `{calendar}`, only `{}`",
						self.calendar.id
					),
				),
			}
			.into());
		}
		let feed = self.current().await?;
		let mut events = Vec::new();
		for event in feed.events.iter() {
			if event.span.touches(during, &self.calendar.zone)? {
				events.push(event.clone());
			}
		}
		(events, feed.read).xok()
	}
}

impl ProductProvider for IcsCalendar {
	fn id(&self) -> &'static str { IcsFeed::ID }
	fn describe(&self) -> String { format!("feed of {}", self.calendar.name) }
}

impl CalendarProvider for IcsCalendar {
	fn lacks(&self, _: CalendarAbility) -> Option<&'static str> {
		Some("a feed is a file that is read, hours old and never written to")
	}

	fn list(&self) -> Reply<Vec<Calendar>> {
		let calendar = self.calendar.clone();
		Box::pin(async move { vec![calendar].xok() })
	}

	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			if let Some(page) = page {
				bevybail!("`{}` is no page of a feed", page.as_str());
			}
			let (events, _) =
				this.touching("list events", &calendar, &during).await?;
			Paged::whole(events).xok()
		})
	}

	fn busy(
		&self,
		calendar: CalendarId,
		during: TimeRange,
	) -> Reply<BusyTimes> {
		let this = self.clone();
		Box::pin(async move {
			let (events, as_of) =
				this.touching("query free busy", &calendar, &during).await?;
			let times = events
				.iter()
				.filter(|event| {
					event.is_busy && event.status != EventStatus::Canceled
				})
				.map(|event| event.span.range_in(&this.calendar.zone))
				.collect::<Result<Vec<_>>>()?;
			BusyTimes::merged(times, as_of).xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::super::feed_mock::*;
	use super::*;

	/// March 2027 in Sydney.
	fn march() -> TimeRange {
		let day = |day| Date::from_civil(2027, 3, day).unwrap();
		EventSpan::Days(DateRange::days(day(1), day(31)).unwrap())
			.range_in(&TimeZoneId::parse("Australia/Sydney").unwrap())
			.unwrap()
	}

	fn scene(refresh: &str) -> String {
		format!(
			"<IcsFeed place=\"lets\" url=\"LETS_CALENDAR\" \
			 zone=\"Australia/Sydney\" refresh=\"{refresh}\"/>"
		)
	}

	async fn busy(calendars: &Calendars) -> Result<BusyTimes> {
		let calendar = calendars.list().await?.remove(0);
		calendars.busy(calendar.id, march()).await
	}

	fn error(answer: Result<BusyTimes>) -> String {
		let said = answer.unwrap_err().to_string();
		said.as_str()
			.xpect_contains("lets")
			.xnot()
			.xpect_contains(crate::testing::MockTransport::CREDENTIAL);
		said
	}

	#[beet::test]
	async fn reads_a_calendar() {
		let mock = FeedMock::default();
		mock.export("lets", &[
			"UID:a\nSUMMARY:Reserved\nDTSTART;VALUE=DATE:20270310\n\
			 DTEND;VALUE=DATE:20270312",
			// by the clocks of the place, which says no zone
			"UID:b\nSUMMARY:Painters\nDTSTART:20270312T000000\n\
			 DTEND:20270312T090000\nSTATUS:TENTATIVE",
			"UID:c\nSUMMARY:Open day\nDTSTART;VALUE=DATE:20270320\n\
			 TRANSP:TRANSPARENT",
			"UID:d\nSTATUS:CANCELLED\nDTSTART;VALUE=DATE:20270321",
			"UID:e\nDTSTART;VALUE=DATE:20270501",
		]);
		mock.transport(&["lets"])
			.run(&scene("1h"), async |scene| {
				let calendars = scene.handle::<Calendars>().await?;
				let calendar = calendars.list().await?.remove(0);
				calendar.name.as_str().xpect_eq("lets");
				let events = calendars
					.events(calendar.id.clone(), march(), None)
					.await?;
				events
					.items
					.iter()
					.map(|event| event.id.as_str())
					.collect::<Vec<_>>()
					.xpect_eq(vec!["a", "b", "c", "d"]);
				events.next.xpect_none();
				// one run of time, whole days beginning at Sydney's midnight
				let times = busy(&calendars).await?.times;
				times.len().xpect_eq(1);
				times[0]
					.since
					.format_iso8601_secs()
					.xpect_eq("2027-03-09T13:00:00Z");
				times[0]
					.until
					.format_iso8601_secs()
					.xpect_eq("2027-03-11T22:00:00Z");
				// read but the once, within the hour
				scene.mock.calls().len().xpect_eq(1);
				// another calendar is none of its
				calendars
					.busy(CalendarId::parse("other")?, march())
					.await
					.unwrap_err()
					.downcast_ref::<ApiError>()
					.unwrap()
					.failure
					.kind
					.xpect_eq(ApiFailureKind::NotFound);
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn keeps_what_it_read() {
		let mock = FeedMock::default();
		mock.clone()
			.transport(&["lets"])
			.run(&scene("0s"), async move |scene| {
				let calendars = scene.handle::<Calendars>().await?;
				// one never read is not a calendar with nothing in it
				error(busy(&calendars).await);
				let night = "UID:a\nDTSTART;VALUE=DATE:20270310";
				mock.export("lets", &[night]);
				let read = busy(&calendars).await?;
				for file in [None, Some("<html>Back soon</html>")] {
					match file {
						Some(file) => mock.answer("lets", file),
						None => mock.remove("lets"),
					}
					// the nights it had, and how old they are
					busy(&calendars).await?.xpect_eq(read.clone());
				}
				mock.export("lets", &[]);
				busy(&calendars).await?.times.xpect_empty();
				OK
			})
			.await
			.unwrap();
	}

	#[beet::test]
	async fn never_reads_as_free() {
		let mock = FeedMock::default();
		mock.clone()
			.transport(&["lets"])
			.run(&scene("0s"), async move |scene| {
				let calendars = scene.handle::<Calendars>().await?;
				for (event, said) in [
					("UID:a\nSUMMARY:Reserved", "`a` cannot be read"),
					(
						"UID:a\nDTSTART;TZID=Nowhere:20270301T090000",
						"the time zone `Nowhere`",
					),
				] {
					mock.export("lets", &[event]);
					error(busy(&calendars).await).xpect_contains(said);
				}
				// free and busy periods are no events
				mock.answer(
					"lets",
					"BEGIN:VCALENDAR\nBEGIN:VFREEBUSY\n\
					 FREEBUSY:20270301T000000Z/P1D\nEND:VFREEBUSY\n\
					 END:VCALENDAR",
				);
				error(busy(&calendars).await).xpect_contains("no events");
				// nor is one that repeats covered by what was read before
				mock.export("lets", &[]);
				busy(&calendars).await?;
				mock.export("lets", &["UID:a\nDTSTART;VALUE=DATE:20270301\n\
					 RRULE:FREQ=WEEKLY;BYDAY=MO"]);
				busy(&calendars)
					.await
					.unwrap_err()
					.downcast_ref::<CalendarError>()
					.unwrap()
					.clone()
					.xpect_eq(CalendarError::Unexpanded { uid: "a".into() });
				OK
			})
			.await
			.unwrap();
	}

	/// What is wrong with an address is said without quoting it.
	#[beet::test]
	async fn wants_a_whole_address() {
		for address in ["not an address", "http://lets.example/house.ics", ""] {
			FeedMock::default()
				.transport(&[])
				.with_secret("LETS_CALENDAR", address)
				.run(&scene("1h"), async move |scene| {
					let calendars = scene.handle::<Calendars>().await?;
					let said = busy(&calendars).await.unwrap_err().to_string();
					said.as_str().xpect_contains("LETS_CALENDAR");
					if !address.is_empty() {
						said.xnot().xpect_contains(address);
					}
					OK
				})
				.await
				.unwrap();
		}
	}
}
