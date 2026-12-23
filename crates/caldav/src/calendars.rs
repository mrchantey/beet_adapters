//! [`CalDavCalendars`], a person's calendars on the contract.
use crate::api::*;
use crate::dav::*;
use crate::ical::*;
use crate::ical_time::*;
use crate::object::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Clone)]
pub(crate) struct CalDavCalendars {
	pub api: CalDavApi,
	/// Whether the account says that its server sends invitations.
	pub schedules: bool,
	/// Who signs in, the person's address where the server gives none.
	pub user: SmolStr,
}

impl CalDavCalendars {
	/// What a calendar says of itself.
	const PROPS: [&str; 6] = [
		"D:resourcetype",
		"D:displayname",
		"D:current-user-privilege-set",
		"C:supported-calendar-component-set",
		"C:calendar-timezone",
		"C:calendar-timezone-id",
	];
	/// How long a stretch of a calendar one page is, CalDAV having no pages.
	const PAGE: i64 = 31 * Self::DAY;
	/// The least one is cut to where the server answers less at once.
	const LEAST: i64 = 60 * 60 * 1_000;
	const DAY: i64 = 24 * 60 * 60 * 1_000;
	/// How often a change is tried where others change the event meanwhile.
	const TRIES: usize = 4;
	const LOOK: &'static str = "read the event again";

	// ---- calendars ----

	/// The path of a calendar, its id being the end of it, or all of it where
	/// it is not among the person's own.
	pub async fn path(&self, calendar: &CalendarId) -> Result<Vec<SmolStr>> {
		let id = calendar.as_str();
		if id.starts_with('/') {
			return Url::split_path(id).xok();
		}
		let mut path = self.api.home().await?.calendars;
		path.push(id.into());
		path.xok()
	}

	fn id(home: &[SmolStr], path: &[SmolStr]) -> Result<CalendarId> {
		match path.strip_prefix(home) {
			Some([id]) => CalendarId::parse(id),
			_ => CalendarId::parse(&format!("/{}", path.join("/"))),
		}
	}

	/// `None` for what holds no events.
	fn read_calendar(
		home: &[SmolStr],
		found: &DavResponse,
	) -> Result<Option<Calendar>> {
		const EVENTS: &str = "VEVENT";
		let holds_events = match found.prop("supported-calendar-component-set")
		{
			// one that does not say takes them all
			None => true,
			Some(set) => set.children_named("comp").any(|component| {
				component
					.attribute("name")
					.is_some_and(|name| name.eq_ignore_ascii_case(EVENTS))
			}),
		};
		if !found.holds("resourcetype", "calendar") || !holds_events {
			return None.xok();
		}
		let id = Self::id(home, found.place.path())?;
		let name = found.text("displayname").unwrap_or_default();
		Calendar {
			name: match name.trim() {
				"" => id.as_str().into(),
				name => name.into(),
			},
			zone: Self::zone_of(found),
			access: Self::access(found),
			id,
		}
		.xsome()
		.xok()
	}

	/// ([RFC 3744 §5.4](https://www.rfc-editor.org/rfc/rfc3744#section-5.4))
	fn access(found: &DavResponse) -> CalendarAccess {
		const PRIVILEGES: &str = "current-user-privilege-set";
		if found.prop(PRIVILEGES).is_none() {
			// it is among the person's own
			return CalendarAccess::Write;
		}
		let may = |names: &[&str]| {
			names.iter().any(|name| found.holds(PRIVILEGES, name))
		};
		if may(&["all", "write", "write-content", "bind"]) {
			CalendarAccess::Write
		} else if may(&["read"]) {
			CalendarAccess::Read
		} else if may(&["read-free-busy"]) {
			CalendarAccess::Busy
		} else {
			CalendarAccess::Unknown("none".into())
		}
	}

	/// The zone a calendar says it is in, by its name
	/// ([RFC 7809 §5.2](https://www.rfc-editor.org/rfc/rfc7809#section-5.2)) or
	/// by the whole of it
	/// ([RFC 4791 §5.2.2](https://www.rfc-editor.org/rfc/rfc4791#section-5.2.2)),
	/// UTC where it says neither.
	fn zone_of(found: &DavResponse) -> TimeZoneId {
		let named = found
			.text("calendar-timezone-id")
			.and_then(|zone| TimeZoneId::parse(zone.trim()).ok());
		let written = || {
			let calendar =
				IcalComponent::parse(&found.text("calendar-timezone")?).ok()?;
			let zone = calendar.children("VTIMEZONE").next()?.text("TZID");
			IcalZones {
				calendar: &calendar,
				floating: &TimeZoneId::utc(),
			}
			.zone(&zone)
		};
		named.or_else(written).unwrap_or_else(TimeZoneId::utc)
	}

	async fn zone(&self, path: &[SmolStr]) -> Result<TimeZoneId> {
		let request = CalDavApi::propfind(path.to_vec(), 0, &[
			"C:calendar-timezone",
			"C:calendar-timezone-id",
		]);
		self.api
			.ask("read calendar", request)
			.await?
			.responses
			.first()
			.map(Self::zone_of)
			.unwrap_or_else(TimeZoneId::utc)
			.xok()
	}

	// ---- reading events ----

	/// Each event touching `during`, and some just outside it.
	async fn touching(
		&self,
		path: &[SmolStr],
		zone: &TimeZoneId,
		during: &TimeRange,
	) -> Result<Vec<CalendarEvent>> {
		// 1. those there are, as they are written
		let request = Self::query(path, during, "<C:calendar-data/>");
		let objects = self.objects("list events", request).await?;
		// 2. which of them their server is to say when they are
		let (asked, plain) = objects
			.into_iter()
			.partition::<Vec<_>, _>(|object| object.needs_expanding(zone));
		let mut events = Vec::new();
		for object in &plain {
			events.extend(object.read_all(zone)?);
		}
		if !asked.is_empty() {
			events.extend(self.expand(path, zone, &asked, during).await?);
		}
		events.xok()
	}

	/// Asks for the files of the events of a time, each written as `data` has it
	/// ([RFC 4791 §7.8](https://www.rfc-editor.org/rfc/rfc4791#section-7.8)).
	fn query(path: &[SmolStr], during: &TimeRange, data: &str) -> Request {
		let range = DavXml::range(during);
		CalDavApi::report(
			path.to_vec(),
			1,
			"C:calendar-query",
			&format!(
				"<D:prop><D:getetag/>{data}</D:prop><C:filter>\
				 <C:comp-filter name=\"VCALENDAR\">\
				 <C:comp-filter name=\"VEVENT\"><C:time-range {range}/>\
				 </C:comp-filter></C:comp-filter></C:filter>"
			),
		)
	}

	/// Asks for these files
	/// ([RFC 4791 §7.9](https://www.rfc-editor.org/rfc/rfc4791#section-7.9)).
	fn multiget(
		path: &[SmolStr],
		objects: &[CalDavObject],
		data: &str,
	) -> Request {
		let places = objects
			.iter()
			.map(|object| {
				let place = Self::file_url(path, &object.file).to_string();
				format!("<D:href>{}</D:href>", DavXml::escape(&place))
			})
			.collect::<String>();
		let mut request = CalDavApi::report(
			path.to_vec(),
			1,
			"C:calendar-multiget",
			&format!("<D:prop><D:getetag/>{data}</D:prop>{places}"),
		);
		// it names its files, so it is to say no depth (RFC 4791 §7.9)
		request.headers_mut().remove_raw("depth");
		request
	}

	/// The objects a report gives.
	async fn objects(
		&self,
		action: &str,
		request: Request,
	) -> Result<Vec<CalDavObject>> {
		let found = self.api.ask(action, request).await?;
		let mut objects = Vec::new();
		for found in found.responses {
			match found.status {
				Some(404) => continue,
				// it answered as many as it does at once
				Some(507) => {
					return Err(self.api.error(
						action,
						ApiFailureKind::Invalid,
						CalDavReader::TOO_MANY,
					));
				}
				_ => {}
			}
			let file = found.place.last_segment().unwrap_or_default();
			let Some(text) = found.text("calendar-data") else {
				return Err(self.api.unread(action));
			};
			objects.push(CalDavObject {
				file: file.into(),
				etag: found.etag(),
				calendar: self.api.calendar(action, text.as_bytes())?,
			});
		}
		objects.xok()
	}

	/// `objects` told apart by their server
	/// ([RFC 4791 §9.6.5](https://www.rfc-editor.org/rfc/rfc4791#section-9.6.5)).
	async fn expand(
		&self,
		path: &[SmolStr],
		zone: &TimeZoneId,
		objects: &[CalDavObject],
		during: &TimeRange,
	) -> Result<Vec<CalendarEvent>> {
		const ACTION: &str = "list events";
		let range = DavXml::range(during);
		let data =
			format!("<C:calendar-data><C:expand {range}/></C:calendar-data>");
		// 1. by the time, which more servers expand all of than by their names
		let request = Self::query(path, during, &data);
		let expanded = match self.objects(ACTION, request).await {
			// 2. but one that trips over another event of that time may not over
			// these
			Err(err)
				if CalDavApi::is(&err, ApiFailureKind::Invalid)
					&& !Self::is_too_many(&err) =>
			{
				let request = Self::multiget(path, objects, &data);
				self.objects(ACTION, request).await?
			}
			expanded => expanded?,
		};
		let mut events = Vec::new();
		for expanded in &expanded {
			let Some(object) =
				objects.iter().find(|object| object.file == expanded.file)
			else {
				continue;
			};
			if object.etag != expanded.etag {
				return Err(self.api.error(
					"list events",
					ApiFailureKind::Unavailable,
					format!(
						"the event `{}` was changed while it was read: ask \
						 again",
						object.file
					),
				));
			}
			events.extend(object.read_expanded(&expanded.calendar, zone)?);
		}
		// 3. one that repeats nothing is there, or it was not told of
		for object in objects.iter().filter(|object| !object.is_series()) {
			if !expanded.iter().any(|found| found.file == object.file) {
				bevybail!(
					"the event `{}` is in a time zone that is unknown, and its \
					 server does not say when it is",
					object.file
				);
			}
		}
		events.xok()
	}

	/// The file an event is in, as it stands.
	async fn find(
		&self,
		path: &[SmolStr],
		file: &SmolStr,
	) -> Result<Option<CalDavObject>> {
		const ACTION: &str = "get event";
		let request = Request::get(Self::file_url(path, file));
		let response = match self.api.send(ACTION, request, Resend::Safe).await
		{
			Err(err) if CalDavApi::is(&err, ApiFailureKind::NotFound) => {
				return None.xok();
			}
			response => response?,
		};
		CalDavObject {
			file: file.clone(),
			etag: response.headers.first_raw("etag").map(DavResponse::strong),
			calendar: self.api.calendar(ACTION, &response.body)?,
		}
		.xsome()
		.xok()
	}

	fn file_url(path: &[SmolStr], file: &str) -> Url {
		Url::default().with_path(path.to_vec()).push(file)
	}

	/// The event of `object` that `occurrence` is, `None` where there is no
	/// such one.
	async fn read(
		&self,
		path: &[SmolStr],
		zone: &TimeZoneId,
		object: &CalDavObject,
		occurrence: Option<&IcalTime>,
	) -> Result<Option<CalendarEvent>> {
		let objects = core::slice::from_ref(object);
		let Some(stamp) = occurrence else {
			// 1. all of it, whose times may take its server to tell
			if object.says_when(zone) {
				return object.read(zone);
			}
			let Some(about) = object.about() else {
				return None.xok();
			};
			let during = TimeRange::new(
				Timestamp::from_millis(about.millis() - 2 * Self::DAY),
				Timestamp::from_millis(about.millis() + 2 * Self::DAY),
			)?;
			let first = self
				.expand(path, zone, objects, &during)
				.await?
				.into_iter()
				.map(|event| {
					(event.span.range_in(zone).map(|at| at.since), event.span)
				})
				.filter_map(|(since, span)| Some((since.ok()?, span)))
				.min_by_key(|(since, _)| *since);
			return match first {
				Some((_, span)) => object.read_at(span),
				None => None.xok(),
			};
		};
		// 2. an occurrence that says when it is
		if let Some(event) = object.read_differing(stamp, zone)? {
			return event.xsome().xok();
		}
		// 3. one that only its series does
		let during = match stamp {
			IcalTime::Day(day) => TimeRange::new(
				day.add_days(-1).timestamp(),
				day.add_days(2).timestamp(),
			)?,
			IcalTime::Utc(at) => TimeRange::new(
				*at,
				Timestamp::from_millis(at.millis() + 1_000),
			)?,
			IcalTime::Local { .. } => return None.xok(),
		};
		let id = EventRef {
			file: object.file.clone(),
			occurrence: stamp.clone().xsome(),
		}
		.id()?;
		self.expand(path, zone, objects, &during)
			.await?
			.into_iter()
			.find(|event| event.id == id)
			.xok()
	}

	fn none_such(&self, action: &str, event: &CalendarEventId) -> BevyError {
		self.api.error(
			action,
			ApiFailureKind::NotFound,
			format!("there is no event `{event}`"),
		)
	}

	// ---- people ----

	/// The person's own addresses, the first being the one to invite as.
	async fn own(&self) -> Result<Vec<SmolStr>> {
		let mut own = self.api.home().await?.addresses;
		// of several the one signed in by is the one known best
		own.sort_by_key(|address| !address.eq_ignore_ascii_case(&self.user));
		if own.is_empty() && CalDavApi::is_email(&self.user) {
			own.push(self.user.clone());
		}
		own.xok()
	}

	/// Whether an event with people in it may be written with `notice`, a
	/// server that sends invitations sending them
	/// ([RFC 6638 §3.2](https://www.rfc-editor.org/rfc/rfc6638#section-3.2)),
	/// which it is not asked to hold back, and any other never.
	///
	/// # Errors
	/// Errors where the server is not as the account says, for then nothing is
	/// known of who would be told.
	async fn check_notice(&self, notice: Notice) -> Result {
		let schedules = self.api.schedules().await?;
		if schedules != self.schedules {
			bevybail!(
				"this calendar's server {} invitations itself, so its \
				 `CalDavAccount` is to have `schedules={schedules}` before an \
				 event with people in it is written",
				match schedules {
					true => "sends",
					false => "does not send",
				}
			);
		}
		let ability = match (notice, schedules) {
			(Notice::Send, true) | (Notice::Silent, false) => return OK,
			(Notice::Send, false) => CalendarAbility::Invites,
			(Notice::Silent, true) => CalendarAbility::SilentWrites,
		};
		Err(Unsupported {
			product: CalDav::ID,
			ability: format!("{ability:?}").into(),
			tried: self.lacks(ability).unwrap_or_default(),
		}
		.into())
	}

	// ---- writing ----

	/// Write `object` over what was read, and nothing else.
	async fn put(&self, path: &[SmolStr], object: &CalDavObject) -> Result {
		let url = Self::file_url(path, &object.file);
		let mut request = Request::new(HttpMethod::Put, url)
			.with_header_raw("content-type", "text/calendar; charset=utf-8")
			.with_body(object.calendar.write());
		if let Some(etag) = &object.etag {
			request = request.with_header_raw("if-match", etag);
		}
		let resend = Resend::Once { look: Self::LOOK };
		self.api
			.send("update event", request, resend)
			.await
			.map(drop)
	}

	/// Take the file away, one that is gone being as it was asked for.
	async fn delete(
		&self,
		path: &[SmolStr],
		file: &str,
		etag: Option<&str>,
	) -> Result {
		let mut request = Request::delete(Self::file_url(path, file));
		if let Some(etag) = etag {
			request = request.with_header_raw("if-match", etag);
		}
		match self.api.send("remove event", request, Resend::Safe).await {
			Err(err) if CalDavApi::is(&err, ApiFailureKind::NotFound) => OK,
			removed => removed.map(drop),
		}
	}

	/// Do `edit` to the event as it stands, again where others changed it
	/// meanwhile, or where nobody knows whether the write landed: an edit that
	/// finds itself done changes nothing.
	///
	/// Answers what it is now, `None` where there is nothing left to be.
	async fn change(
		&self,
		calendar: &CalendarId,
		id: &CalendarEventId,
		edit: CalDavEdit<'_>,
		unless_changed: Option<&EventRevision>,
		notice: Notice,
	) -> Result<Option<CalendarEvent>> {
		const ACTION: &str = "update event";
		let path = self.path(calendar).await?;
		let zone = self.zone(&path).await?;
		let target = EventRef::parse(id);
		let which = target.occurrence.as_ref();
		let own = self.own().await?;
		let mut tries = 0;
		loop {
			tries += 1;
			// 1. what it is
			let Some(held) = self.find(&path, &target.file).await? else {
				return match edit {
					CalDavEdit::Remove => None.xok(),
					_ => Err(self.none_such(ACTION, id)),
				};
			};
			if unless_changed.is_some_and(|revision| {
				held.etag.as_deref() != Some(revision.as_str())
			}) {
				return Err(CalendarError::Changed { event: id.clone() }.into());
			}
			// 2. whether there is such an occurrence of it
			if which.is_some()
				&& self.read(&path, &zone, &held, which).await?.is_none()
			{
				return match edit {
					CalDavEdit::Remove => None.xok(),
					_ => Err(self.none_such(ACTION, id)),
				};
			}
			if edit.invites() || held.has_people(&own) {
				self.check_notice(notice).await?;
			}
			// 3. what it is to be
			let mut object = held.clone();
			let is_new = match (&edit, which) {
				(CalDavEdit::Update(update), which) => {
					object.update(which, update, &own, &zone)?
				}
				(CalDavEdit::Respond(response), which) => {
					object.respond(which, &own, response, &zone)?
				}
				(CalDavEdit::Remove, Some(stamp)) => {
					object.take_out(stamp, &own, &zone)?
				}
				(CalDavEdit::Remove, None) => {
					object.calendar.components.clear();
					true
				}
			};
			// 4. written over that and no other
			let is_left = object.events().next().is_some();
			let written = match (is_new, is_left) {
				(false, _) => OK,
				(true, true) => self.put(&path, &object).await,
				(true, false) => {
					let etag = held.etag.as_deref();
					self.delete(&path, &object.file, etag).await
				}
			};
			match written {
				Ok(()) if matches!(edit, CalDavEdit::Remove) => {
					return None.xok();
				}
				Ok(()) => {
					return self
						.read_back(&path, &zone, &object, which)
						.await?
						.xsome()
						.xok();
				}
				Err(err) => {
					let was_changed = Self::is_unmet(&err);
					let is_unknown =
						CalDavApi::is(&err, ApiFailureKind::OutcomeUnknown);
					if was_changed && unless_changed.is_some() {
						let event = id.clone();
						return Err(CalendarError::Changed { event }.into());
					}
					// one asked for on a condition is looked at by whoever
					// made it
					let is_final =
						tries == Self::TRIES || unless_changed.is_some();
					if is_final || !(was_changed || is_unknown) {
						return Err(err);
					}
				}
			}
		}
	}

	/// What the server made of `written`, or that where it cannot now be asked,
	/// for a write that landed is never told as one that did not.
	async fn read_back(
		&self,
		path: &[SmolStr],
		zone: &TimeZoneId,
		written: &CalDavObject,
		which: Option<&IcalTime>,
	) -> Result<CalendarEvent> {
		let held = async {
			let held = self.find(path, &written.file).await?;
			match held {
				Some(held) => self.read(path, zone, &held, which).await,
				None => None.xok(),
			}
		};
		if let Ok(Some(event)) = held.await {
			return event.xok();
		}
		let written = CalDavObject {
			etag: None,
			..written.clone()
		};
		match which {
			Some(stamp) => written.read_differing(stamp, zone)?,
			None => written.read(zone)?,
		}
		.ok_or_else(|| {
			self.api.error(
				"update event",
				ApiFailureKind::OutcomeUnknown,
				format!(
					"`{}` was written and cannot be read: {}",
					written.file,
					Self::LOOK
				),
			)
		})
	}

	// ---- busy ----

	/// What a `VFREEBUSY` says is taken
	/// ([RFC 5545 §3.8.2.6](https://www.rfc-editor.org/rfc/rfc5545#section-3.8.2.6)),
	/// within `during`.
	fn read_busy(
		calendar: &IcalComponent,
		during: &TimeRange,
	) -> Result<Vec<TimeRange>> {
		let utc = TimeZoneId::utc();
		let zones = IcalZones {
			calendar,
			floating: &utc,
		};
		let mut times = Vec::new();
		for busy in calendar
			.children("VFREEBUSY")
			.flat_map(|component| component.all("FREEBUSY"))
			.filter(|busy| {
				busy.param("FBTYPE")
					.is_none_or(|kind| !kind.eq_ignore_ascii_case("FREE"))
			}) {
			for period in busy.value.split(',').filter(|one| !one.is_empty()) {
				let unread = || bevyhow!("a busy time is no period");
				let (start, end) = period.split_once('/').ok_or_else(unread)?;
				let start = IcalTime::parse(start, None).ok_or_else(unread)?;
				let start = zones.time(&start)?;
				let end = match IcalTime::parse(end, None) {
					Some(end) => zones.time(&end)?,
					None => IcalDuration::parse(end)?.after(&start)?,
				};
				times.extend(Self::within(start.at, end.at, during));
			}
		}
		times.xok()
	}

	fn within(
		since: Timestamp,
		until: Timestamp,
		during: &TimeRange,
	) -> Option<TimeRange> {
		let time = TimeRange {
			since: since.max(during.since),
			until: until.min(during.until),
		};
		(time.since < time.until).then_some(time)
	}

	/// By the events themselves, for a server that answers no such question.
	async fn busy_by_events(
		&self,
		calendar: &CalendarId,
		during: &TimeRange,
	) -> Result<Vec<TimeRange>> {
		let zone = self.zone(&self.path(calendar).await?).await?;
		let mut times = Vec::new();
		let mut page = None;
		loop {
			let found = self.events(calendar.clone(), *during, page).await?;
			for event in found.items {
				if event.is_busy && event.status != EventStatus::Canceled {
					let time = event.span.range_in(&zone)?;
					times.extend(Self::within(time.since, time.until, during));
				}
			}
			page = found.next;
			if page.is_none() {
				return times.xok();
			}
		}
	}
}

/// What is to be done to an event.
enum CalDavEdit<'a> {
	Update(&'a EventUpdate),
	Respond(&'a AttendeeResponse),
	Remove,
}

impl CalDavEdit<'_> {
	fn invites(&self) -> bool {
		match self {
			Self::Update(update) => {
				!update.invite.is_empty() || !update.uninvite.is_empty()
			}
			_ => false,
		}
	}
}

impl ProductProvider for CalDavCalendars {
	fn id(&self) -> &'static str { CalDav::ID }
	fn describe(&self) -> String { format!("calendars of {}", self.user) }
}

impl CalendarProvider for CalDavCalendars {
	fn lacks(&self, ability: CalendarAbility) -> Option<&'static str> {
		const NEVER: &str = "its server sends no invitations, or its \
		                     `CalDavAccount` lacks `schedules=true`";
		const ALWAYS: &str = "its server tells the people in an event of what \
		                      changes in it, and is not asked to hold that back";
		match (ability, self.schedules) {
			(
				CalendarAbility::Invites
				| CalendarAbility::BusyOf
				| CalendarAbility::Respond,
				false,
			) => Some(NEVER),
			(CalendarAbility::SilentWrites, true) => Some(ALWAYS),
			_ => None,
		}
	}

	fn list(&self) -> Reply<Vec<Calendar>> {
		let this = self.clone();
		Box::pin(async move {
			let home = this.api.home().await?.calendars;
			let request = CalDavApi::propfind(home.clone(), 1, &Self::PROPS);
			this.api
				.ask("list calendars", request)
				.await?
				.responses
				.iter()
				.filter_map(|found| {
					Self::read_calendar(&home, found).transpose()
				})
				.collect()
		})
	}

	/// A stretch of the calendar at a time, each event being on the page it
	/// starts within, and one begun before them all on the first.
	fn events(
		&self,
		calendar: CalendarId,
		during: TimeRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<CalendarEvent>> {
		let this = self.clone();
		Box::pin(async move {
			let since = match &page {
				Some(page) => page.as_str().parse::<i64>().map_err(|_| {
					bevyhow!("`{}` is no page of a calendar", page.as_str())
				})?,
				None => during.since.millis(),
			};
			let path = this.path(&calendar).await?;
			let zone = this.zone(&path).await?;
			let mut length = Self::PAGE;
			// 1. as long a stretch as the server answers at once
			let (until, found) = loop {
				let until =
					during.until.millis().min(since.saturating_add(length));
				// a day more each way, for its own idea of where a day begins
				let asked = TimeRange {
					since: Timestamp::from_millis(since - Self::DAY),
					until: Timestamp::from_millis(until + Self::DAY),
				};
				match this.touching(&path, &zone, &asked).await {
					Err(err)
						if Self::is_too_many(&err) && length > Self::LEAST =>
					{
						length /= 2;
					}
					found => break (until, found?),
				}
			};
			// 2. those of this page
			let mut items = Vec::new();
			for event in found {
				let start = event.span.range_in(&zone)?.since.millis();
				let is_here =
					start < until && (start >= since || page.is_none());
				// what takes no time as it all ends is in it to the last page
				if is_here && event.span.touches(&during, &zone)? {
					items.push((start, event));
				}
			}
			items.sort_by(|(start, event), (other, second)| {
				start
					.cmp(other)
					.then_with(|| event.id.as_str().cmp(second.id.as_str()))
			});
			Paged {
				items: items.into_iter().map(|(_, event)| event).collect(),
				next: (until < during.until.millis())
					.then(|| PageCursor::new(until.to_string())),
			}
			.xok()
		})
	}

	/// ([RFC 4791 §7.10](https://www.rfc-editor.org/rfc/rfc4791#section-7.10))
	fn busy(
		&self,
		calendar: CalendarId,
		during: TimeRange,
	) -> Reply<BusyTimes> {
		const ACTION: &str = "query free busy";
		let this = self.clone();
		Box::pin(async move {
			let as_of = Timestamp::now();
			let range = DavXml::range(&during);
			let request = CalDavApi::report(
				this.path(&calendar).await?,
				1,
				"C:free-busy-query",
				&format!("<C:time-range {range}/>"),
			);
			let times = match this.api.send(ACTION, request, Resend::Safe).await
			{
				Ok(found) => {
					let found = this.api.calendar(ACTION, &found.body)?;
					Self::read_busy(&found, &during)?
				}
				Err(err)
					if CalDavApi::is(&err, ApiFailureKind::Invalid)
						|| Self::is_too_many(&err) =>
				{
					this.busy_by_events(&calendar, &during).await?
				}
				Err(err) => return Err(err),
			};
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
			let path = this.path(&calendar).await?;
			let target = EventRef::parse(&event);
			let Some(object) = this.find(&path, &target.file).await? else {
				return None.xok();
			};
			let zone = this.zone(&path).await?;
			this.read(&path, &zone, &object, target.occurrence.as_ref())
				.await
		})
	}

	/// By asking the server's outbox
	/// ([RFC 6638 §5](https://www.rfc-editor.org/rfc/rfc6638#section-5)).
	fn busy_of(
		&self,
		addresses: Vec<SmolStr>,
		during: TimeRange,
	) -> Reply<Vec<AddressBusy>> {
		const ACTION: &str = "ask when others are busy";
		let this = self.clone();
		Box::pin(async move {
			if addresses.is_empty() {
				return Vec::new().xok();
			}
			// 1. the question, from the person
			let home = this.api.home().await?;
			let own = this.own().await?;
			let (Some(outbox), Some(own)) = (home.outbox, own.first()) else {
				bevybail!(
					"the server does not say where to ask when others are busy"
				);
			};
			let since = during.since.millis().div_euclid(1_000);
			let until = (during.until.millis() + 999).div_euclid(1_000);
			let time = |secs| IcalTime::Utc(Timestamp::from_secs(secs));
			let mut asked = IcalComponent::new("VFREEBUSY");
			asked.push(IcalProperty::new("UID", Uuid::new_v4().to_string()));
			asked.push(IcalTime::Utc(Timestamp::now()).write("DTSTAMP"));
			asked.push(time(since).write("DTSTART"));
			asked.push(time(until.max(since + 1)).write("DTEND"));
			asked.push(IcalProperty::new("ORGANIZER", format!("mailto:{own}")));
			for address in &addresses {
				let address = format!("mailto:{address}");
				asked.push(IcalProperty::new("ATTENDEE", address));
			}
			let mut calendar = IcalComponent::new("VCALENDAR");
			for (name, value) in [
				("VERSION", "2.0"),
				("PRODID", CalDavObject::PROGRAM),
				("METHOD", "REQUEST"),
			] {
				calendar.push(IcalProperty::new(name, value));
			}
			calendar.components.push(asked);
			let as_of = Timestamp::now();
			let url = CalDavApi::collection(outbox);
			let request = Request::post(url)
				.with_header_raw(
					"content-type",
					"text/calendar; charset=utf-8; component=VFREEBUSY; \
					 method=REQUEST",
				)
				.with_body(calendar.write());
			let response = this.api.send(ACTION, request, Resend::Safe).await?;
			// 2. and an answer for each
			let answers = core::str::from_utf8(&response.body)
				.ok()
				.and_then(|text| BsxElement::parse_xml(text).ok())
				.filter(|root| root.local_name() == "schedule-response")
				.ok_or_else(|| this.api.unread(ACTION))?;
			let mut found = Vec::new();
			for address in addresses {
				let answer = answers.children_named("response").find(|one| {
					let recipient = one
						.child("recipient")
						.map(BsxElement::text)
						.unwrap_or_default();
					let recipient = IcalProperty::new("X-HREF", recipient);
					let address = core::slice::from_ref(&address);
					IcalAttendee::is_one_of(&recipient, address)
				});
				// `2.` is a success, whatever follows
				let known = answer
					.filter(|answer| {
						answer.text_at("request-status").is_some_and(|status| {
							status.trim().starts_with("2.")
						})
					})
					.and_then(|answer| answer.child("calendar-data"));
				let busy = known
					.map(|known| -> Result<BusyTimes> {
						let calendar = this
							.api
							.calendar(ACTION, known.text().as_bytes())?;
						let times = Self::read_busy(&calendar, &during)?;
						BusyTimes::merged(times, as_of).xok()
					})
					.transpose()?;
				found.push(AddressBusy { address, busy });
			}
			found.xok()
		})
	}

	/// In a file named by the token, which a server is told to make and never to
	/// write over
	/// ([RFC 4791 §5.3.2](https://www.rfc-editor.org/rfc/rfc4791#section-5.3.2)).
	fn create(
		&self,
		calendar: CalendarId,
		event: NewEvent,
		notice: Notice,
		token: CallToken,
	) -> Reply<CalendarEvent> {
		/// The name is taken as long as the event is there, so this is only how
		/// long one call tries.
		const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
		let this = self.clone();
		Box::pin(async move {
			// 1. as whom
			let own = this.own().await?;
			if !event.attendees.is_empty() {
				this.check_notice(notice).await?;
				if own.is_empty() {
					bevybail!(
						"the server does not say this person's address, so \
						 there is nobody to invite as"
					);
				}
			}
			let path = this.path(&calendar).await?;
			let zone = this.zone(&path).await?;
			let uid = token.vendor_key().to_string();
			let object = CalDavObject {
				file: format!("{uid}.ics").into(),
				etag: None,
				calendar: CalDavObject::write(
					&uid,
					&event,
					own.first().map(SmolStr::as_str),
				)?,
			};
			// 2. made, unless it was before
			let url = Self::file_url(&path, &object.file);
			let request = Request::new(HttpMethod::Put, url)
				.with_header_raw("content-type", "text/calendar; charset=utf-8")
				.with_header_raw("if-none-match", "*")
				.with_body(object.calendar.write());
			let resend = Resend::Keyed {
				until: Timestamp::now() + KEPT,
			};
			match this.api.send("create event", request, resend).await {
				// `if-none-match` failed, so it was made before
				Err(err) if Self::is_unmet(&err) => {}
				made => {
					made?;
				}
			}
			this.read_back(&path, &zone, &object, None).await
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
			let edit = CalDavEdit::Update(&update);
			let revision = unless_changed.as_ref();
			this.change(&calendar, &event, edit, revision, notice)
				.await?
				.ok_or_else(|| this.none_such("update event", &event))
		})
	}

	/// An occurrence being taken out of its series.
	fn remove(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		unless_changed: Option<EventRevision>,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let edit = CalDavEdit::Remove;
			let revision = unless_changed.as_ref();
			this.change(&calendar, &event, edit, revision, notice)
				.await
				.map(drop)
		})
	}

	/// By the person's own line of the event, which the server then tells its
	/// organizer of
	/// ([RFC 6638 §3.2.2](https://www.rfc-editor.org/rfc/rfc6638#section-3.2.2)).
	fn respond(
		&self,
		calendar: CalendarId,
		event: CalendarEventId,
		response: AttendeeResponse,
		notice: Notice,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let edit = CalDavEdit::Respond(&response);
			this.change(&calendar, &event, edit, None, notice)
				.await
				.map(drop)
		})
	}
}

impl CalDavCalendars {
	/// Whether the condition of a write failed
	/// ([RFC 9110 §13](https://www.rfc-editor.org/rfc/rfc9110#section-13)).
	/// A `409` is a write refused for what it holds, or for where it goes
	/// ([RFC 4791 §1.3](https://www.rfc-editor.org/rfc/rfc4791#section-1.3)).
	fn is_unmet(err: &BevyError) -> bool {
		CalDavApi::failure(err).is_some_and(|failure| failure.status == 412)
	}

	fn is_too_many(err: &BevyError) -> bool {
		CalDavApi::failure(err).is_some_and(|failure| {
			failure.status == 507
				|| failure.code == CalDavReader::TOO_MANY
				|| failure.message == CalDavReader::TOO_MANY
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// RFC 4791 §7.9: a multiget names its files, and is to say no depth.
	#[beet::test]
	fn asks_for_files_at_no_depth() {
		let request = CalDavCalendars::multiget(&["garden".into()], &[], "");
		request.headers().first_raw("depth").is_none().xpect_true();
	}
}
