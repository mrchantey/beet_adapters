//! [`CalDavMock`], a CalDAV server as the RFCs have it, and the suites run over
//! it.
use crate::dav::*;
use crate::ical::*;
use crate::ical_time::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// One person's calendars in memory, kept at another host than they are asked
/// for at, as [RFC 6764](https://www.rfc-editor.org/rfc/rfc6764) allows.
#[derive(Clone)]
struct CalDavMock(Arc<Mutex<DavState>>);

struct DavState {
	files: Vec<StoredFile>,
	/// Each file taken away, by the write that did.
	removed: Vec<(String, u64)>,
	/// How many writes there were.
	written: u64,
	/// Whether it does RFC 6638.
	schedules: bool,
	/// Each person a write told of itself.
	told: Vec<String>,
	/// The most days it answers of at once.
	most_days: i64,
	/// Whether it does the free busy report, which one without it says.
	has_free_busy: bool,
	/// Whether it cannot tell the events of a time apart but by their names, as
	/// Radicale 3.9 cannot where an occurrence is there without its series.
	trips: bool,
	/// How often another program changes an event just after it is read.
	meddles: u32,
	/// The status and condition every write of a file is refused with.
	refusing: Option<(u16, &'static str)>,
}

struct StoredFile {
	name: String,
	text: String,
	/// The write that left it so.
	written: u64,
}

/// A status, and the condition its body names
/// ([RFC 4918 §16](https://www.rfc-editor.org/rfc/rfc4918#section-16)).
struct DavRefusal(u16, &'static str);

type DavReply = Result<Response, DavRefusal>;

/// One time of an event.
struct Instance {
	/// What of a series it is.
	stamp: Option<IcalTime>,
	event: IcalComponent,
	span: EventSpan,
}

impl CalDavMock {
	const HOST: &'static str = "caldav.example.com";
	const HOME_HOST: &'static str = "p01-caldav.example.com";
	const ADDRESS: &'static str = "ann@example.com";
	/// `ann@example.com:mock-credentia`, as far as three bytes make four
	/// characters.
	const SIGNED_IN: &'static str =
		"Basic YW5uQGV4YW1wbGUuY29tOm1vY2stY3JlZGVudGlh";
	const SEEN: &'static str = "robin@example.com";
	const UNSEEN: &'static str = "wren@example.com";
	const ZONE: &'static str = "Australia/Sydney";
	/// What Outlook calls the same in an invitation.
	const OUTLOOK_ZONE: &'static str =
		"(UTC+10:00) Canberra, Melbourne, Sydney";
	/// What it calls one made by hand.
	const CUSTOM_ZONE: &'static str = "Customized Time Zone";
	/// How long a series is told of, one with no end having no last.
	const LAST: &'static str = "2028-12-31";

	fn new(schedules: bool) -> Self {
		let mut state = DavState {
			files: Vec::new(),
			removed: Vec::new(),
			written: 0,
			schedules,
			told: Vec::new(),
			most_days: i64::MAX,
			has_free_busy: true,
			trips: false,
			meddles: 0,
			refusing: None,
		};
		let sydney = |name: &str, time: &str| {
			format!("{name};TZID={}:{time}", Self::ZONE)
		};
		let times = |start: &str, end: &str| {
			format!("{}\n{}", sydney("DTSTART", start), sydney("DTEND", end))
		};
		for (name, lines) in [
			// 1. up to the instant asked from
			("late", times("20270228T200000", "20270301T000000")),
			// 2. within it
			("night", times("20270228T230000", "20270301T010000")),
			("bell", sydney("DTSTART", "20270301T000000")),
			(
				"class",
				format!(
					"{}\nRRULE:FREQ=WEEKLY;COUNT=4;BYDAY=MO,WE\n\
					 BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT15M\n\
					 DESCRIPTION:Class\nEND:VALARM",
					times("20270222T100000", "20270222T110000")
				),
			),
			// overlapping one of the class, and touching its end
			("mulch", times("20270301T103000", "20270301T113000")),
			(
				"idea",
				format!(
					"{}\nTRANSP:TRANSPARENT\nCONFERENCE;VALUE=URI;\
					 FEATURE=VIDEO:https://meet.example.com/idea",
					times("20270303T140000", "20270303T150000")
				),
			),
			(
				"lunch",
				format!(
					"{}\nORGANIZER:mailto:{ann}\n\
					 ATTENDEE;CN=Robin Reed;PARTSTAT=ACCEPTED:mailto:{robin}\n\
					 ATTENDEE;PARTSTAT=ACCEPTED:mailto:{ann}",
					times("20270305T120000", "20270305T130000"),
					ann = Self::ADDRESS,
					robin = Self::SEEN
				),
			),
			(
				"stock",
				"DTSTART;VALUE=DATE:20270302\nDTEND;VALUE=DATE:20270304".into(),
			),
			// 3. a page after an empty one, each time written in its own way
			(
				"fair",
				format!(
					"DTSTART;TZID=\"{zone}\":20270510T090000\n\
					 DTEND;TZID=\"{zone}\":20270510T100000",
					zone = Self::OUTLOOK_ZONE
				),
			),
			// one in whichever zone the reader is
			("tea", "DTSTART:20270511T150000\nDURATION:PT1H".into()),
			// asked to one of a series alone
			(
				"choir",
				"RECURRENCE-ID:20270512T080000Z\nDTSTART:20270512T090000Z\n\
				 DTEND:20270512T100000Z"
					.into(),
			),
			(
				"dawn",
				format!(
					"DTSTART;TZID={}:20270605T060000\nDURATION:PT1H",
					Self::CUSTOM_ZONE
				),
			),
			// 4. the instant it is asked until
			("after", times("20270607T000000", "20270607T010000")),
			// 5. somebody else's
			(
				"guest",
				format!(
					"{}\nORGANIZER:mailto:{robin}\n\
					 ATTENDEE;PARTSTAT=ACCEPTED:mailto:{robin}\n\
					 ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{ann}\n\
					 ATTENDEE;ROLE=OPT-PARTICIPANT;PARTSTAT=DECLINED:\
					 mailto:{wren}",
					times("20270620T180000", "20270620T200000"),
					ann = Self::ADDRESS,
					robin = Self::SEEN,
					wren = Self::UNSEEN
				),
			),
		] {
			state.keep(&format!("{name}.ics"), &Self::file(name, &lines));
		}
		Self(Arc::new(Mutex::new(state)))
	}

	fn state(&self) -> MutexGuard<'_, DavState> { self.0.lock().unwrap() }

	/// A file as another program writes it, zones by their rules and all.
	fn file(name: &str, lines: &str) -> String {
		let zone = |name: &str| {
			// the same day, said two ways
			let first = match name {
				Self::CUSTOM_ZONE => "BYDAY=SU;BYMONTHDAY=1,2,3,4,5,6,7",
				_ => "BYDAY=1SU",
			};
			format!(
				"BEGIN:VTIMEZONE\nTZID:{name}\nBEGIN:STANDARD\n\
				 DTSTART:20080406T030000\nTZOFFSETFROM:+1100\n\
				 TZOFFSETTO:+1000\nTZNAME:AEST\n\
				 RRULE:FREQ=YEARLY;BYMONTH=4;{first}\nEND:STANDARD\n\
				 BEGIN:DAYLIGHT\nDTSTART:20081005T020000\n\
				 TZOFFSETFROM:+1000\nTZOFFSETTO:+1100\nTZNAME:AEDT\n\
				 RRULE:FREQ=YEARLY;BYMONTH=10;{first}\nEND:DAYLIGHT\n\
				 END:VTIMEZONE"
			)
		};
		let (alarm, lines) = match lines.split_once("\nBEGIN:VALARM") {
			Some((lines, alarm)) => (format!("\nBEGIN:VALARM{alarm}"), lines),
			None => (String::new(), lines),
		};
		format!(
			"BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Example Corp.//Garden//EN\n\
			 {}\n{}\n{}\nBEGIN:VEVENT\nUID:{name}@example.com\n\
			 DTSTAMP:20270101T000000Z\nSUMMARY:The {name}\n{lines}\n\
			 X-GARDEN-BED;SHAPE=\"round:ish\":7{alarm}\nEND:VEVENT\n\
			 END:VCALENDAR\n",
			zone(Self::ZONE),
			zone(Self::OUTLOOK_ZONE),
			zone(Self::CUSTOM_ZONE),
		)
		.replace('\n', "\r\n")
	}

	fn ids() -> CalendarMockIds {
		let zone = TimeZoneId::parse(Self::ZONE).unwrap();
		let day = |day: &str| {
			let day = Date::parse(day).unwrap();
			ZonedTime::start_of_day(day, zone.clone()).unwrap().at
		};
		let id = |id: &str| CalendarEventId::parse(id).unwrap();
		CalendarMockIds {
			calendar: CalendarId::parse("garden").unwrap(),
			during: TimeRange::new(day("2027-03-01"), day("2027-06-07"))
				.unwrap(),
			events: vec![
				id("night.ics"),
				id("bell.ics"),
				id("class.ics@20270228T230000Z"),
				id("mulch.ics"),
				id("stock.ics"),
				id("class.ics@20270302T230000Z"),
				id("idea.ics"),
				id("lunch.ics"),
				id("fair.ics"),
				id("tea.ics"),
				id("choir.ics@20270512T080000Z"),
				id("dawn.ics"),
			],
			free: Date::parse("2027-07-05").unwrap(),
			address: Self::ADDRESS.into(),
			invited: id("guest.ics"),
			attended: id("lunch.ics"),
			seen: Self::SEEN.into(),
			unseen: Self::UNSEEN.into(),
		}
	}

	fn refused(DavRefusal(status, condition): DavRefusal) -> Response {
		let response = Response::from_status(StatusCode::new(status));
		if condition.is_empty() {
			return response;
		}
		let body = format!(
			"<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n<error \
			 xmlns=\"DAV:\" xmlns:cal=\"urn:ietf:params:xml:ns:caldav\">\
			 <{condition}/></error>"
		);
		Self::xml(status, &body)
	}

	fn xml(status: u16, body: &str) -> Response {
		let mut response = Response::ok_text(body.to_string())
			.with_status(StatusCode::new(status));
		response.headers_mut().remove_raw("content-type");
		response
			.headers_mut()
			.set_raw("content-type", "application/xml; charset=\"utf-8\"");
		response
	}
}

impl Instance {
	fn range(&self) -> TimeRange {
		let zone = TimeZoneId::parse(CalDavMock::ZONE).unwrap();
		self.span.range_in(&zone).unwrap()
	}

	/// ([RFC 4791 §9.9](https://www.rfc-editor.org/rfc/rfc4791#section-9.9))
	fn is_in(&self, during: &TimeRange) -> bool {
		let time = self.range();
		match time.since == time.until {
			true => during.since <= time.since && during.until > time.since,
			false => during.since < time.until && during.until > time.since,
		}
	}

	/// As one told apart is given
	/// ([RFC 4791 §9.6.5](https://www.rfc-editor.org/rfc/rfc4791#section-9.6.5)).
	fn write(&self) -> IcalComponent {
		let mut event = self.event.clone();
		for name in ["RRULE", "RDATE", "EXDATE", "DURATION", "DTEND"] {
			event.remove(name);
		}
		let (start, end) = match &self.span {
			EventSpan::Days(days) => {
				let (first, last) = days.to_days().unwrap();
				(IcalTime::Day(first), IcalTime::Day(last.add_days(1)))
			}
			EventSpan::Times(span) => {
				(IcalTime::Utc(span.start.at), IcalTime::Utc(span.end.at))
			}
		};
		event.set(start.write("DTSTART"));
		event.set(end.write("DTEND"));
		if let Some(stamp) = &self.stamp {
			event.set(stamp.write("RECURRENCE-ID"));
		}
		event
	}
}

impl DavState {
	const HOME: [&'static str; 2] = ["calendars", "ann"];
	const TOKEN: &'static str = "http://example.com/ns/sync/";
	/// How many changes it tells of at once.
	const CHANGES: usize = 2;

	// ---- files ----

	fn keep(&mut self, name: &str, text: &str) {
		self.written += 1;
		self.files.retain(|file| file.name != name);
		self.removed.retain(|(removed, _)| removed != name);
		self.files.push(StoredFile {
			name: name.into(),
			text: text.into(),
			written: self.written,
		});
	}

	fn drop_file(&mut self, name: &str) {
		self.written += 1;
		self.files.retain(|file| file.name != name);
		self.removed.push((name.into(), self.written));
	}

	fn file(&self, name: &str) -> Result<&StoredFile, DavRefusal> {
		self.files
			.iter()
			.find(|file| file.name == name)
			.ok_or(DavRefusal(404, ""))
	}

	/// Each time an event of the file is.
	fn instances(text: &str) -> Vec<Instance> {
		// what the rules of the zone made by hand come to
		let known = format!("TZID={}:", CalDavMock::ZONE);
		let text =
			text.replace(&format!("TZID={}:", CalDavMock::CUSTOM_ZONE), &known);
		let calendar = IcalComponent::parse(&text).unwrap();
		let zone = TimeZoneId::parse(CalDavMock::ZONE).unwrap();
		let zones = IcalZones {
			calendar: &calendar,
			floating: &zone,
		};
		let stamp = |event: &IcalComponent| {
			let id = IcalTime::read(event.get("RECURRENCE-ID")?).unwrap();
			zones.stamp(&id).unwrap().xsome()
		};
		// 1. those that say themselves when they are
		let (others, masters) = calendar
			.children("VEVENT")
			.partition::<Vec<_>, _>(|event| event.has("RECURRENCE-ID"));
		let mut found = others
			.iter()
			.map(|event| Instance {
				stamp: stamp(event),
				event: (*event).clone(),
				span: zones.span(event).unwrap(),
			})
			.collect::<Vec<_>>();
		// 2. those of a series that do not
		for master in masters {
			let span = zones.span(master).unwrap();
			let Some(rule) = master.get("RRULE") else {
				found.push(Instance {
					stamp: None,
					event: master.clone(),
					span,
				});
				continue;
			};
			let rule = Recurrence::parse_rrule(&rule.value, &span).unwrap();
			let out = master
				.all("EXDATE")
				.flat_map(|time| IcalTime::read_all(time).unwrap())
				.map(|time| zones.stamp(&time).unwrap())
				.chain(others.iter().filter_map(|event| stamp(event)))
				.collect::<Vec<_>>();
			let first = span.first_day().unwrap();
			let last = Date::parse(CalDavMock::LAST).unwrap();
			for day in MockSeries::days(&rule, first, last) {
				let by = first.days_until(day);
				let span = match &span {
					EventSpan::Days(days) => {
						let (from, to) = days.to_days().unwrap();
						EventSpan::Days(
							DateRange::days(from.add_days(by), to.add_days(by))
								.unwrap(),
						)
					}
					EventSpan::Times(span) => {
						let later = |time: &ZonedTime| {
							let local = time.format_local().unwrap();
							let (_, clock) = local.split_once('T').unwrap();
							let day = time.date().unwrap().add_days(by);
							ZonedTime::from_local(
								&format!("{day}T{clock}"),
								time.zone.clone(),
							)
							.unwrap()
						};
						EventSpan::Times(
							TimeSpan::new(later(&span.start), later(&span.end))
								.unwrap(),
						)
					}
				};
				let stamp = match &span {
					EventSpan::Days(_) => IcalTime::Day(day),
					EventSpan::Times(span) => IcalTime::Utc(span.start.at),
				};
				if !out.contains(&stamp) {
					found.push(Instance {
						stamp: Some(stamp),
						event: master.clone(),
						span,
					});
				}
			}
		}
		found
	}

	// ---- answering ----

	fn reply(&mut self, parts: &RequestParts, body: &str) -> DavReply {
		let url = parts.url();
		let path = url.path().iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let host = url.host().unwrap_or_default();
		match (host, path.as_slice()) {
			// RFC 6764 §5
			(CalDavMock::HOST, [".well-known", "caldav"]) => {
				let mut moved = Response::from_status(StatusCode::new(301));
				moved.headers_mut().set_raw("location", "/dav/");
				moved.xok()
			}
			(CalDavMock::HOST, ["dav"] | ["principals", "ann"])
				if *parts.method() == HttpMethod::Propfind =>
			{
				self.propfind(parts, &path, body)
			}
			(CalDavMock::HOME_HOST, path) if path.starts_with(&Self::HOME) => {
				self.at_home(parts, path, body)
			}
			_ => Err(DavRefusal(404, "")),
		}
	}

	fn at_home(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
		body: &str,
	) -> DavReply {
		match (parts.method(), &path[2..]) {
			(HttpMethod::Propfind, [] | [_]) => {
				self.propfind(parts, path, body)
			}
			(HttpMethod::Options, _) => {
				// each class a header may hold several of, over several lines
				let mut response = Response::from_status(StatusCode::new(200));
				let headers = response.headers_mut();
				headers.set_raw("dav", "1, 2, 3, access-control");
				headers.set_raw("dav", match self.schedules {
					true => "calendar-access, calendar-auto-schedule",
					false => "calendar-access",
				});
				response.xok()
			}
			(HttpMethod::Post, ["outbox"]) if self.schedules => {
				self.outbox(parts, body)
			}
			(HttpMethod::Report, ["garden"]) => self.report(parts, body),
			(HttpMethod::Get, ["garden", name]) => {
				let file = self.file(name)?;
				let mut response = Response::ok_text(file.text.clone());
				// weakened by whatever packed it on its way
				let etag = format!("W/\"v{}\"", file.written);
				response.headers_mut().set_raw("etag", etag);
				if self.meddles > 0 {
					self.meddles -= 1;
					let bed =
						format!("X-GARDEN-BED:{}\r\nEND:VEVENT", self.meddles);
					let text =
						self.file(name)?.text.replace("END:VEVENT", &bed);
					self.keep(name, &text);
				}
				response.xok()
			}
			(HttpMethod::Put, ["garden", name]) => self.put(parts, name, body),
			(HttpMethod::Delete, ["garden", name]) => {
				let text = self.file(name)?.text.clone();
				self.check(parts, name)?;
				self.drop_file(name);
				self.tell(&text);
				Response::from_status(StatusCode::NO_CONTENT).xok()
			}
			_ => Err(DavRefusal(404, "")),
		}
	}

	/// The conditions of a write
	/// ([RFC 9110 §13](https://www.rfc-editor.org/rfc/rfc9110#section-13)),
	/// none of which a weak tag ever meets.
	fn check(
		&self,
		parts: &RequestParts,
		name: &str,
	) -> Result<(), DavRefusal> {
		let held = self
			.file(name)
			.ok()
			.map(|file| format!("\"v{}\"", file.written));
		let header = |name: &str| parts.headers.first_raw(name);
		let is_met = header("if-match")
			.is_none_or(|etag| held.as_deref() == Some(etag))
			&& header("if-none-match")
				.is_none_or(|etag| etag == "*" && held.is_none());
		match is_met {
			true => Ok(()),
			false => Err(DavRefusal(412, "")),
		}
	}

	/// ([RFC 4918 §9.1](https://www.rfc-editor.org/rfc/rfc4918#section-9.1))
	fn propfind(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &str,
	) -> DavReply {
		let asked = BsxElement::parse_xml(body).unwrap();
		if asked.tag != "D:propfind" || !Self::is_named(body) {
			return Err(DavRefusal(400, ""));
		}
		let of = |path: String| self.properties(&path, &asked);
		let path = path.join("/");
		let mut found = vec![of(path.clone()).ok_or(DavRefusal(404, ""))?];
		match parts.headers.first_raw("depth") {
			Some("0") => {}
			Some("1") => found.extend(
				["garden", "tasks", "roster", "outbox"]
					.into_iter()
					.filter_map(|name| of(format!("{path}/{name}"))),
			),
			// an infinite one may be refused, and is what none means
			_ => return Err(DavRefusal(403, "propfind-finite-depth")),
		}
		self.multistatus(&found.concat(), None)
	}

	/// Whether the names an ask uses are said whose they are.
	fn is_named(body: &str) -> bool {
		body.contains("xmlns:D=\"DAV:\"")
			&& body.contains("xmlns:C=\"urn:ietf:params:xml:ns:caldav\"")
	}

	/// What is asked for of a resource, that it lacks set apart.
	fn properties(&self, path: &str, asked: &BsxElement) -> Option<String> {
		let home = Self::HOME.join("/");
		let calendar = |name: &str, holds: &str, may: &[&str]| {
			let may = may
				.iter()
				.map(|may| format!("<privilege><{may}/></privilege>"))
				.collect::<String>();
			let zone = CalDavMock::file("", "");
			vec![
				("D:resourcetype", "<collection/><cal:calendar/>".to_string()),
				("D:displayname", name.to_string()),
				("D:current-user-privilege-set", may),
				(
					"C:supported-calendar-component-set",
					format!("<cal:comp name=\"{holds}\"/>"),
				),
				("C:calendar-timezone", format!("<![CDATA[{zone}]]>")),
				("D:sync-token", format!("{}{}", Self::TOKEN, self.written)),
			]
		};
		let known = match path {
			"dav" => vec![(
				"D:current-user-principal",
				"<href>/principals/ann/</href>".to_string(),
			)],
			"principals/ann" => {
				let mut known = vec![
					("D:displayname", "Ann Ash".to_string()),
					(
						"C:calendar-home-set",
						format!(
							"<href>https://{}/{home}/</href>",
							CalDavMock::HOME_HOST
						),
					),
					(
						"C:calendar-user-address-set",
						format!(
							"<href>/principals/ann/</href>\
							 <href>mailto:ann.ash@example.com</href>\
							 <href>mailto:{}</href>",
							CalDavMock::ADDRESS
						),
					),
				];
				if self.schedules {
					known.push((
						"C:schedule-outbox-URL",
						format!("<href>/{home}/outbox/</href>"),
					));
				}
				known
			}
			path if path == home => {
				vec![("D:resourcetype", "<collection/>".to_string())]
			}
			path => match path.strip_prefix(&home)? {
				"/garden" => {
					calendar("Garden &amp; shed", "VEVENT", &["read", "write"])
				}
				"/tasks" => calendar("Tasks", "VTODO", &["all"]),
				"/roster" => calendar("", "VEVENT", &["read"]),
				"/outbox" if self.schedules => vec![(
					"D:resourcetype",
					"<collection/><cal:schedule-outbox/>".to_string(),
				)],
				_ => return None,
			},
		};
		let (mut held, mut lacking) = (String::new(), String::new());
		for prop in asked.child("prop")?.elements() {
			let tag = Self::tag(&prop.tag);
			match known.iter().find(|(name, _)| *name == prop.tag) {
				Some((_, value)) => {
					held.push_str(&format!("<{tag}>{value}</{tag}>"));
				}
				None => lacking.push_str(&format!("<{tag}/>")),
			}
		}
		Some(Self::response(&format!("/{path}/"), &held, &lacking))
	}

	/// A name as this server writes it.
	fn tag(asked: &str) -> String {
		asked.replace("D:", "").replace("C:", "cal:")
	}

	fn response(place: &str, held: &str, lacking: &str) -> String {
		let props = |props: &str, status: &str| match props.is_empty() {
			true => String::new(),
			false => format!(
				"<propstat><prop>{props}</prop><status>HTTP/1.1 {status}\
				 </status></propstat>"
			),
		};
		format!(
			"<response><href>{place}</href>{}{}</response>",
			props(held, "200 OK"),
			props(lacking, "404 Not Found")
		)
	}

	fn multistatus(&self, found: &str, token: Option<u64>) -> DavReply {
		let token = token
			.map(|token| {
				format!("<sync-token>{}{token}</sync-token>", Self::TOKEN)
			})
			.unwrap_or_default();
		CalDavMock::xml(
			207,
			&format!(
				"<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n<multistatus \
				 xmlns=\"DAV:\" xmlns:cal=\"urn:ietf:params:xml:ns:caldav\">\
				 {found}{token}</multistatus>"
			),
		)
		.xok()
	}

	fn place(name: &str) -> String {
		format!("/{}/garden/{name}", Self::HOME.join("/"))
	}

	// ---- reports ----

	fn report(&self, parts: &RequestParts, body: &str) -> DavReply {
		let asked = BsxElement::parse_xml(body).unwrap();
		if !Self::is_named(body) {
			return Err(DavRefusal(400, ""));
		}
		let depth = parts.headers.first_raw("depth");
		match (asked.tag.as_str(), depth) {
			("C:calendar-query", Some("1"))
				if self.trips && asked.find("expand").is_some() =>
			{
				Err(DavRefusal(400, ""))
			}
			("C:calendar-query", Some("1")) => self.query(&asked),
			("C:calendar-multiget", _) => {
				let mut found = String::new();
				for place in asked.children_named("href") {
					let place = Url::parse(place.text()).unwrap();
					let name = place.last_segment().unwrap();
					found.push_str(&match self.file(name) {
						Ok(file) => self.write_file(file, &asked)?,
						Err(_) => format!(
							"<response><href>{}</href><status>HTTP/1.1 404 \
							 Not Found</status></response>",
							Self::place(name)
						),
					});
				}
				self.multistatus(&found, None)
			}
			("C:free-busy-query", Some("1")) if self.has_free_busy => {
				let during = self.range(asked.child("time-range"))?;
				let body = Self::write_busy(&self.busy(&during));
				Response::ok_text(body).xok()
			}
			// RFC 6578 §3.2, asked of the collection alone
			("D:sync-collection", Some("0")) => self.sync(&asked),
			("C:free-busy-query", Some("1")) => {
				Err(DavRefusal(403, "supported-report"))
			}
			_ => Err(DavRefusal(400, "")),
		}
	}

	/// The time an element asks of, in UTC and of some length.
	fn range(
		&self,
		range: Option<&BsxElement>,
	) -> Result<TimeRange, DavRefusal> {
		let read = |name: &str| {
			let time = range?.attribute(name)?;
			match IcalTime::parse(time, None)? {
				IcalTime::Utc(at) => Some(at),
				_ => None,
			}
		};
		let (Some(since), Some(until)) = (read("start"), read("end")) else {
			return Err(DavRefusal(403, "cal:valid-filter"));
		};
		if since >= until {
			return Err(DavRefusal(403, "cal:valid-filter"));
		}
		let days = (until.secs() - since.secs()) / (24 * 60 * 60);
		if days > self.most_days {
			return Err(DavRefusal(403, "number-of-matches-within-limits"));
		}
		Ok(TimeRange { since, until })
	}

	/// ([RFC 4791 §7.8](https://www.rfc-editor.org/rfc/rfc4791#section-7.8))
	fn query(&self, asked: &BsxElement) -> DavReply {
		let events = asked
			.child("filter")
			.and_then(|filter| filter.child("comp-filter"))
			.filter(|one| one.attribute("name") == Some("VCALENDAR"))
			.and_then(|filter| filter.child("comp-filter"))
			.filter(|one| one.attribute("name") == Some("VEVENT"))
			.ok_or(DavRefusal(403, "cal:valid-filter"))?;
		let during = events
			.child("time-range")
			.map(|range| self.range(Some(range)))
			.transpose()?;
		let mut found = String::new();
		for file in &self.files {
			let is_in = during.as_ref().is_none_or(|during| {
				Self::instances(&file.text)
					.iter()
					.any(|one| one.is_in(during))
			});
			if is_in {
				found.push_str(&self.write_file(file, asked)?);
			}
		}
		self.multistatus(&found, None)
	}

	/// What is asked for of a file, its events told apart where that is.
	fn write_file(
		&self,
		file: &StoredFile,
		asked: &BsxElement,
	) -> Result<String, DavRefusal> {
		let mut held = String::new();
		for prop in asked.child("prop").unwrap().elements() {
			let value = match prop.tag.as_str() {
				"D:getetag" => format!("\"v{}\"", file.written),
				"D:getcontenttype" => {
					"text/calendar; charset=utf-8; component=VEVENT".into()
				}
				"C:calendar-data" => match prop.child("expand") {
					Some(range) => {
						let during = self.range(Some(range))?;
						let mut calendar = IcalComponent::new("VCALENDAR");
						calendar.push(IcalProperty::new("VERSION", "2.0"));
						calendar.components = Self::instances(&file.text)
							.iter()
							.filter(|one| one.is_in(&during))
							.map(Instance::write)
							.collect();
						DavXml::escape(&calendar.write())
					}
					None => DavXml::escape(&file.text),
				},
				_ => return Err(DavRefusal(400, "")),
			};
			let tag = Self::tag(&prop.tag);
			held.push_str(&format!("<{tag}>{value}</{tag}>"));
		}
		Ok(Self::response(&Self::place(&file.name), &held, ""))
	}

	/// A part at a time where there is more
	/// ([RFC 6578 §3.6](https://www.rfc-editor.org/rfc/rfc6578#section-3.6)).
	fn sync(&self, asked: &BsxElement) -> DavReply {
		let since = asked
			.child("sync-token")
			.map(BsxElement::text)
			.and_then(|token| {
				token.strip_prefix(Self::TOKEN)?.parse::<u64>().ok()
			})
			.filter(|since| *since <= self.written)
			.ok_or(DavRefusal(403, "valid-sync-token"))?;
		if asked.text_at("sync-level") != Some("1") {
			return Err(DavRefusal(400, ""));
		}
		let mut changes = Vec::new();
		for file in self.files.iter().filter(|file| file.written > since) {
			changes.push((file.written, self.write_file(file, asked)?));
		}
		for (name, written) in &self.removed {
			if *written > since {
				changes.push((
					*written,
					format!(
						"<response><href>{}</href><status>HTTP/1.1 404 Not \
						 Found</status></response>",
						Self::place(name)
					),
				));
			}
		}
		changes.sort_by_key(|(written, _)| *written);
		let is_more = changes.len() > Self::CHANGES;
		changes.truncate(Self::CHANGES);
		let token = match (is_more, changes.last()) {
			(true, Some((written, _))) => *written,
			_ => self.written,
		};
		let mut found = changes
			.into_iter()
			.map(|(_, change)| change)
			.collect::<String>();
		if is_more {
			found.push_str(&format!(
				"<response><href>{}</href><status>HTTP/1.1 507 Insufficient \
				 Storage</status><error><number-of-matches-within-limits/>\
				 </error></response>",
				Self::place("")
			));
		}
		self.multistatus(&found, Some(token))
	}

	fn busy(&self, during: &TimeRange) -> Vec<TimeRange> {
		self.files
			.iter()
			.flat_map(|file| Self::instances(&file.text))
			.filter(|one| one.event.text("TRANSP") != "TRANSPARENT")
			.filter(|one| one.is_in(during))
			.map(|one| one.range())
			.collect()
	}

	/// ([RFC 4791 §7.10.1](https://www.rfc-editor.org/rfc/rfc4791#section-7.10.1)),
	/// every other end being a length, and one time said to be free.
	fn write_busy(times: &[TimeRange]) -> String {
		let mut busy = IcalComponent::new("VFREEBUSY");
		busy.push(IcalProperty::new("DTSTAMP", "20270101T000000Z"));
		for (index, time) in times.iter().enumerate() {
			let since = IcalTime::Utc(time.since).value();
			let until = match index % 2 {
				0 => IcalTime::Utc(time.until).value(),
				_ => {
					let secs = time.until.secs() - time.since.secs();
					format!("PT{}H{}M", secs / 3_600, secs / 60 % 60)
				}
			};
			busy.push(IcalProperty::new(
				"FREEBUSY",
				format!("{since}/{until}"),
			));
		}
		busy.push(
			IcalProperty::new("FREEBUSY", "20270101T000000Z/20280101T000000Z")
				.with_param("FBTYPE", "FREE"),
		);
		let mut calendar = IcalComponent::new("VCALENDAR");
		calendar.push(IcalProperty::new("VERSION", "2.0"));
		calendar.components.push(busy);
		calendar.write()
	}

	/// ([RFC 6638 §B.5](https://www.rfc-editor.org/rfc/rfc6638#appendix-B.5))
	fn outbox(&self, parts: &RequestParts, body: &str) -> DavReply {
		let media = parts.headers.first_raw("content-type").unwrap_or_default();
		if !media.starts_with("text/calendar") {
			return Err(DavRefusal(403, "cal:supported-calendar-data"));
		}
		let calendar = IcalComponent::parse(body)
			.map_err(|_| DavRefusal(403, "cal:valid-calendar-data"))?;
		let Some(asked) = calendar
			.children("VFREEBUSY")
			.next()
			.filter(|_| calendar.text("METHOD") == "REQUEST")
			.filter(|asked| {
				["UID", "DTSTAMP", "DTSTART", "DTEND"]
					.iter()
					.all(|name| asked.has(name))
			})
		else {
			return Err(DavRefusal(400, "cal:valid-scheduling-message"));
		};
		let own = format!("mailto:{}", CalDavMock::ADDRESS);
		if asked.get("ORGANIZER").is_none_or(|one| one.value != own) {
			return Err(DavRefusal(403, "cal:valid-organizer"));
		}
		let answers = asked
			.all("ATTENDEE")
			.map(|person| {
				let who = &person.value;
				let answer = match *who
					== format!("mailto:{}", CalDavMock::SEEN)
				{
					true => {
						let at = |time| Timestamp::parse_rfc3339(time).unwrap();
						let busy = Self::write_busy(&[TimeRange {
							since: at("2027-03-01T04:00:00Z"),
							until: at("2027-03-01T05:00:00Z"),
						}]);
						format!(
							"<cal:request-status>2.0;Success\
							 </cal:request-status><cal:calendar-data>{busy}\
							 </cal:calendar-data>"
						)
					}
					false => "<cal:request-status>3.7;Invalid calendar user\
					          </cal:request-status>"
						.into(),
				};
				format!(
					"<cal:response><cal:recipient><href>{who}</href>\
					 </cal:recipient>{answer}</cal:response>"
				)
			})
			.collect::<String>();
		CalDavMock::xml(
			200,
			&format!(
				"<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n\
				 <cal:schedule-response xmlns=\"DAV:\" \
				 xmlns:cal=\"urn:ietf:params:xml:ns:caldav\">{answers}\
				 </cal:schedule-response>"
			),
		)
		.xok()
	}

	// ---- writing ----

	/// What [RFC 4791 §5.3.2.1](https://www.rfc-editor.org/rfc/rfc4791#section-5.3.2.1)
	/// asks of a file, and [§4.1](https://www.rfc-editor.org/rfc/rfc4791#section-4.1).
	fn put(
		&mut self,
		parts: &RequestParts,
		name: &str,
		body: &str,
	) -> DavReply {
		let media = parts.headers.first_raw("content-type").unwrap_or_default();
		if !media.starts_with("text/calendar") {
			return Err(DavRefusal(403, "cal:supported-calendar-data"));
		}
		// one may ask for a condition, as RFC 6585 §3 has it
		if !["if-match", "if-none-match"]
			.iter()
			.any(|name| parts.headers.contains_raw(name))
		{
			return Err(DavRefusal(428, ""));
		}
		self.check(parts, name)?;
		// a `403`, or a `409` where the user may resolve it (RFC 4791 §1.3)
		if let Some((status, condition)) = self.refusing {
			return Err(DavRefusal(status, condition));
		}
		// 1. iCalendar
		const INVALID: DavRefusal = DavRefusal(403, "cal:valid-calendar-data");
		let is_folded = body.ends_with("\r\n")
			&& body
				.split_terminator("\r\n")
				.all(|line| line.len() <= 75 && !line.contains('\n'));
		let calendar = IcalComponent::parse(body).map_err(|_| INVALID)?;
		let events = calendar.children("VEVENT").collect::<Vec<_>>();
		let has = |component: &IcalComponent, names: &[&str]| {
			names.iter().all(|name| component.all(name).count() == 1)
		};
		let zones = calendar
			.children("VTIMEZONE")
			.map(|zone| zone.text("TZID"))
			.collect::<Vec<_>>();
		let is_valid = is_folded
			&& !events.is_empty()
			&& has(&calendar, &["VERSION", "PRODID"])
			&& events.iter().all(|event| {
				has(event, &["UID", "DTSTAMP", "DTSTART"])
					&& !(event.has("DTEND") && event.has("DURATION"))
					&& ["DTSTART", "DTEND", "EXDATE", "RECURRENCE-ID"]
						.iter()
						.flat_map(|name| event.all(name))
						.filter_map(|time| time.param("TZID"))
						.all(|zone| zones.contains(&zone))
			});
		if !is_valid {
			return Err(INVALID);
		}
		// 2. one event, whose occurrences are written as it is
		let uid = events[0].text("UID");
		let is_of_day = |event: &IcalComponent, name: &str| {
			event.get(name).map(|time| time.value.len() == 8)
		};
		let master = events.iter().find(|event| !event.has("RECURRENCE-ID"));
		let is_one = events.iter().all(|event| event.text("UID") == uid)
			&& master.is_none_or(|master| {
				let of_day = is_of_day(master, "DTSTART");
				is_of_day(master, "EXDATE").is_none_or(|is| Some(is) == of_day)
					&& events.iter().all(|event| {
						is_of_day(event, "RECURRENCE-ID")
							.is_none_or(|is| Some(is) == of_day)
					})
			}) && !calendar.has("METHOD");
		if !is_one {
			return Err(DavRefusal(403, "cal:valid-calendar-object-resource"));
		}
		let is_taken = self.files.iter().any(|file| {
			file.name != name && file.text.contains(&format!("UID:{uid}\r\n"))
		});
		if is_taken {
			return Err(DavRefusal(403, "cal:no-uid-conflict"));
		}
		// 3. and who may change what of it
		let held = self.file(name).ok().map(|file| file.text.clone());
		let mut text = body.to_string();
		if self.schedules {
			self.check_people(&events, held.as_deref())?;
			text = Self::sent(calendar.clone()).write();
		}
		self.keep(name, &text);
		self.tell(&text);
		let status = match held {
			Some(_) => StatusCode::NO_CONTENT,
			None => StatusCode::new(201),
		};
		Response::from_status(status).xok()
	}

	/// Whoever organizes an event changes it. Whoever is asked to it answers,
	/// says whether it takes their time and takes occurrences out, and makes no
	/// new version of it
	/// ([RFC 6638 §3.2.2.1](https://www.rfc-editor.org/rfc/rfc6638#section-3.2.2.1)).
	fn check_people(
		&self,
		events: &[&IcalComponent],
		held: Option<&str>,
	) -> Result<(), DavRefusal> {
		let own = format!("mailto:{}", CalDavMock::ADDRESS);
		for event in events {
			let organizer = event.get("ORGANIZER").map(|one| &one.value);
			if organizer == Some(&own) {
				continue;
			}
			let held = held
				.and_then(|text| IcalComponent::parse(text).ok())
				.unwrap_or_default();
			let held = held.children("VEVENT").collect::<Vec<_>>();
			let is_new = event.has("ATTENDEE") && organizer.is_none();
			if is_new {
				return Err(DavRefusal(403, "cal:valid-organizer"));
			}
			if organizer.is_none() {
				continue;
			}
			let rest = |event: &IcalComponent| {
				let mut event = event.clone();
				event.properties.retain(|one| {
					one.value != own
						&& !["DTSTAMP", "LAST-MODIFIED", "TRANSP", "EXDATE"]
							.contains(&one.name.as_str())
				});
				event
			};
			// but for when it is, as a new occurrence differs from its series
			let of_series = |event: &IcalComponent| {
				let mut event = rest(event);
				event.properties.retain(|one| {
					!["RECURRENCE-ID", "DTSTART", "DTEND", "RRULE"]
						.contains(&one.name.as_str())
				});
				event
			};
			let value = |name: &str| event.get(name).map(|one| &one.value);
			let is_held = held.iter().any(|held| rest(held) == rest(event))
				|| (event.has("RECURRENCE-ID")
					&& value("RECURRENCE-ID") == value("DTSTART")
					&& held.iter().any(|held| {
						held.has("RRULE") && of_series(held) == of_series(event)
					}));
			if !is_held {
				return Err(DavRefusal(
					403,
					"cal:allowed-attendee-scheduling-object-change",
				));
			}
		}
		Ok(())
	}

	/// With what came of sending it to each
	/// ([RFC 6638 §3.2.9](https://www.rfc-editor.org/rfc/rfc6638#section-3.2.9)).
	fn sent(mut calendar: IcalComponent) -> IcalComponent {
		let own = format!("mailto:{}", CalDavMock::ADDRESS);
		for event in &mut calendar.components {
			let is_own = event
				.get("ORGANIZER")
				.is_some_and(|organizer| organizer.value == own);
			for person in &mut event.properties {
				if is_own && person.name == "ATTENDEE" && person.value != own {
					person.set_param("SCHEDULE-STATUS", "1.1");
				}
			}
		}
		calendar
	}

	fn tell(&mut self, text: &str) {
		let own = format!("mailto:{}", CalDavMock::ADDRESS);
		if !self.schedules {
			return;
		}
		let calendar = IcalComponent::parse(text).unwrap();
		let event = calendar.children("VEVENT").next().unwrap();
		match event.get("ORGANIZER") {
			Some(organizer) if organizer.value == own => self.told.extend(
				event
					.all("ATTENDEE")
					.map(|person| person.value.clone())
					.filter(|person| *person != own),
			),
			Some(organizer) => self.told.push(organizer.value.clone()),
			None => {}
		}
	}
}

impl VendorMock for CalDavMock {
	fn install(&self, app: &mut App) { app.add_plugins(CalDavPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.starts_with(Self::SIGNED_IN));
			if !is_known {
				return this
					.refuse(
						&Request::from_parts(parts, body),
						MockRefusal::LapsedToken,
					)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let body = core::str::from_utf8(&body)?;
			this.state()
				.reply(&parts, body)
				.unwrap_or_else(Self::refused)
				.xok()
		})
	}

	/// By HTTP itself, a password being good for everything or nothing.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let is_sync = *request.method() == HttpMethod::Report
			&& request.headers().first_raw("depth") == Some("0");
		match refusal {
			MockRefusal::LapsedToken => {
				let mut refused = Self::refused(DavRefusal(401, ""));
				refused
					.headers_mut()
					.set_raw("www-authenticate", "Basic realm=\"calendars\"");
				refused
			}
			// RFC 3744 §7.1.1
			MockRefusal::Forbidden => {
				Self::refused(DavRefusal(403, "need-privileges"))
			}
			MockRefusal::Throttled { wait } => {
				let mut refused = Self::refused(DavRefusal(429, ""));
				refused
					.headers_mut()
					.set_raw("retry-after", wait.as_secs().to_string());
				refused
			}
			MockRefusal::NotFound => Self::refused(DavRefusal(404, "")),
			MockRefusal::CursorExpired if is_sync => {
				Self::refused(DavRefusal(403, "valid-sync-token"))
			}
			MockRefusal::Unavailable => Self::refused(DavRefusal(503, "")),
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut state = self.state();
		let name = "guest.ics";
		match event {
			MockEvent::Arrives { .. } => {
				let name = format!("new{}", state.written);
				let lines = "DTSTART;VALUE=DATE:20270401";
				state.keep(&format!("{name}.ics"), &Self::file(&name, lines));
			}
			MockEvent::Changes { .. } => {
				let text = state.file(name).ok().unwrap().text.clone();
				state.keep(name, &text.replace("The guest", "Renamed"));
			}
			MockEvent::Vanishes { .. } => state.drop_file(name),
		}
	}
}

/// Run `test` with the calendars, their account and its tag declaring `tag`
/// too.
async fn with_scene<Fut>(
	mock: &CalDavMock,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let schedules = mock.state().schedules;
	with_account(mock, schedules, tag, test).await;
}

async fn with_account<Fut>(
	mock: &CalDavMock,
	schedules: bool,
	tag: &str,
	test: impl 'static + FnOnce(MockScene) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<CalDavAccount bx:ref="home" name="home" secret="HOME_CALENDAR"
	user="{}" server="https://{}" schedules={schedules}/>
<Router>
	<CalDav account=$entity:home {tag}/>
</Router>
"#,
		CalDavMock::ADDRESS,
		CalDavMock::HOST
	);
	MockTransport::new(mock.clone())
		.run(&scene, test)
		.await
		.unwrap();
}

/// At a server that sends no invitations.
#[beet::test(timeout_ms = 30_000)]
async fn conforms() {
	with_scene(&CalDavMock::new(false), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = CalDavMock::ids();
		Calendars::run(calendars, scene.mock.clone(), ids).await
	})
	.await;
}

/// At one that sends them.
#[beet::test(timeout_ms = 30_000)]
async fn conforms_where_it_schedules() {
	with_scene(&CalDavMock::new(true), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let ids = CalDavMock::ids();
		Calendars::run(calendars, scene.mock.clone(), ids).await
	})
	.await;
}

const WATCH: &str = r#"calendars=["garden"] watch=["calendar-events"]"#;

#[beet::test(timeout_ms = 30_000)]
async fn its_feed_conforms() {
	with_scene(&CalDavMock::new(false), WATCH, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// More changes than are told at once are all told, each once.
#[beet::test]
async fn tells_what_changes() {
	with_scene(&CalDavMock::new(false), WATCH, |scene| async move {
		let feed = scene.feed("calendar-events").await?;
		feed.pass().await?.landed.xpect_eq(0);
		let resource = || feed.resource();
		for event in [
			MockEvent::Arrives {
				resource: resource(),
			},
			MockEvent::Arrives {
				resource: resource(),
			},
			MockEvent::Changes {
				resource: resource(),
			},
			MockEvent::Arrives {
				resource: resource(),
			},
			MockEvent::Vanishes {
				resource: resource(),
			},
		] {
			scene.mock.happen(event);
		}
		for _ in 0..2 {
			feed.pass().await?.landed.xpect_eq(4);
		}
		OK
	})
	.await;
}

/// Calendars alone, at the host the first says they are at.
#[beet::test]
async fn finds_the_calendars() {
	with_scene(&CalDavMock::new(true), "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		calendars
			.list()
			.await?
			.iter()
			.map(|one| {
				format!("{} {} {} {:?}", one.id, one.name, one.zone, one.access)
			})
			.collect::<Vec<_>>()
			.join(", ")
			.as_str()
			.xpect_eq(
				"garden Garden & shed Australia/Sydney Write, \
				 roster roster Australia/Sydney Read",
			);
		OK
	})
	.await;
}

/// What it does not know is left as it was, a series that moves takes what
/// differs in it along, and what was taken out stays out.
#[beet::test]
async fn keeps_what_others_wrote() {
	let mock = CalDavMock::new(false);
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let garden = || CalendarId::parse("garden").unwrap();
		let id = |id: &str| CalendarEventId::parse(id).unwrap();
		let update = async |event: &str, update: EventUpdate| {
			calendars
				.update(garden(), id(event), update, None, Notice::Silent)
				.await
		};
		// 1. one is called otherwise and is late, and another is off
		let sydney = || TimeZoneId::parse(CalDavMock::ZONE).unwrap();
		let time = |local: &str| ZonedTime::from_local(local, sydney());
		update("class.ics@20270223T230000Z", EventUpdate {
			title: Some("Exam".into()),
			..default()
		})
		.await?;
		update("class.ics@20270228T230000Z", EventUpdate {
			span: EventSpan::Times(TimeSpan::new(
				time("2027-03-01T15:00")?,
				time("2027-03-01T16:00")?,
			)?)
			.xsome(),
			..default()
		})
		.await?;
		let off = id("class.ics@20270302T230000Z");
		calendars
			.remove(garden(), off, None, Notice::Silent)
			.await?;
		// 2. all of it goes an hour later
		update("class.ics", EventUpdate {
			title: Some("Lesson".into()),
			span: EventSpan::Times(TimeSpan::new(
				time("2027-02-22T11:00")?,
				time("2027-02-22T12:00")?,
			)?)
			.xsome(),
			..default()
		})
		.await?;
		let during = TimeRange::new(
			time("2027-02-22T00:00")?.at,
			time("2027-03-05T00:00")?.at,
		)?;
		let found = calendars.events(garden(), during, None).await?.items;
		found
			.iter()
			.filter(|event| event.series.is_some())
			.map(|event| {
				let EventSpan::Times(span) = &event.span else {
					panic!("{event:?}");
				};
				let start = span.start.format_local().unwrap();
				format!("{} {} {start}", event.id, event.title)
			})
			.collect::<Vec<_>>()
			.join("\n")
			.as_str()
			.xpect_eq(
				"class.ics@20270222T000000Z Lesson 2027-02-22T11:00:00\n\
				 class.ics@20270224T000000Z Exam 2027-02-24T11:00:00\n\
				 class.ics@20270301T000000Z Lesson 2027-03-01T15:00:00",
			);
		// 3. an occurrence there never was, or is no more
		for gone in ["class.ics@20270303T000000Z", "class.ics@20270223T000000Z"]
		{
			update(gone, EventUpdate {
				title: Some("Ghost".into()),
				..default()
			})
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("there is no event");
		}
		// 4. whole days have no such hours to keep
		let day = Date::parse("2027-02-22")?;
		update("class.ics", EventUpdate {
			span: Some(EventSpan::Days(DateRange::days(day, day)?)),
			..default()
		})
		.await
		.unwrap_err()
		.to_string()
		.xpect_contains("remove it and create another");
		let state = seen.state();
		let text = &state.file("class.ics").ok().unwrap().text;
		text.matches("X-GARDEN-BED;SHAPE=\"round:ish\":7")
			.count()
			.xpect_eq(3);
		text.matches("TRIGGER:-PT15M").count().xpect_eq(3);
		OK
	})
	.await;
}

/// A write refused with a `409` for what it holds is neither one made before
/// nor one over a changed event.
#[beet::test]
async fn takes_no_refusal_for_a_write() {
	let mock = CalDavMock::new(false);
	mock.state().refusing = Some((409, "cal:max-resource-size"));
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let garden = || CalendarId::parse("garden").unwrap();
		let day = Date::parse("2027-07-05")?;
		let event = NewEvent {
			title: "Harvest".into(),
			description: String::new(),
			location: String::new(),
			span: EventSpan::Days(DateRange::days(day, day)?),
			is_busy: true,
			attendees: Vec::new(),
			repeats: None,
		};
		calendars
			.create(garden(), event, Notice::Silent, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("max-resource-size");
		let mulch = CalendarEventId::parse("mulch.ics")?;
		let revision = calendars
			.event(garden(), mulch.clone())
			.await?
			.and_then(|event| event.revision);
		let update = EventUpdate {
			title: Some("Dig".into()),
			..default()
		};
		calendars
			.update(garden(), mulch, update, revision, Notice::Silent)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("max-resource-size");
		OK
	})
	.await;
}

/// Whoever is asked to an event of somebody else's may take an occurrence out
/// of it and say that it takes no time (RFC 6638 §3.2.2.1), neither of which
/// makes a new version of it.
#[beet::test]
async fn changes_what_an_attendee_may() {
	let mock = CalDavMock::new(true);
	let lines = format!(
		"DTSTART;TZID={zone}:20270302T100000\n\
		 DTEND;TZID={zone}:20270302T110000\n\
		 RRULE:FREQ=WEEKLY;COUNT=3;BYDAY=TU\n\
		 ORGANIZER:mailto:{robin}\n\
		 ATTENDEE;PARTSTAT=ACCEPTED:mailto:{ann}",
		zone = CalDavMock::ZONE,
		robin = CalDavMock::SEEN,
		ann = CalDavMock::ADDRESS
	);
	mock.state()
		.keep("club.ics", &CalDavMock::file("club", &lines));
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let garden = || CalendarId::parse("garden").unwrap();
		let occurrence = CalendarEventId::parse("club.ics@20270308T230000Z")?;
		calendars
			.remove(garden(), occurrence, None, Notice::Send)
			.await?;
		let update = EventUpdate {
			is_busy: Some(false),
			..default()
		};
		let guest = CalendarEventId::parse("guest.ics")?;
		calendars
			.update(garden(), guest, update, None, Notice::Send)
			.await?
			.is_busy
			.xpect_false();
		let state = seen.state();
		for (name, line) in
			[("club.ics", "EXDATE"), ("guest.ics", "TRANSP:TRANSPARENT")]
		{
			let text = &state.file(name).ok().unwrap().text;
			text.contains(line).xpect_true();
			text.contains("SEQUENCE").xpect_false();
		}
		OK
	})
	.await;
}

/// What another program writes meanwhile is not written over, unless it goes on
/// and on.
#[beet::test]
async fn writes_over_nobody() {
	let mock = CalDavMock::new(false);
	let seen = mock.clone();
	with_scene(&mock, "", |scene| async move {
		let calendars = scene.handle::<Calendars>().await?;
		let update = async |title: &str| {
			let update = EventUpdate {
				title: Some(title.into()),
				..default()
			};
			let calendar = CalendarId::parse("garden")?;
			let id = CalendarEventId::parse("mulch.ics")?;
			calendars
				.update(calendar, id, update, None, Notice::Silent)
				.await
		};
		seen.state().meddles = 2;
		update("Dig").await?.title.xpect_eq("Dig");
		let text = seen.state().file("mulch.ics").ok().unwrap().text.clone();
		for bed in ["X-GARDEN-BED:0", "X-GARDEN-BED:1", "SUMMARY:Dig"] {
			text.matches(bed).count().xpect_eq(1);
		}
		seen.state().meddles = 100;
		update("Weed").await.unwrap_err();
		OK
	})
	.await;
}

/// Nobody is told but by asking, and nobody is left untold who was to be.
#[beet::test]
async fn tells_whom_it_is_asked_to() {
	for schedules in [false, true] {
		let mock = CalDavMock::new(schedules);
		let seen = mock.clone();
		with_scene(&mock, "", move |scene| async move {
			let calendars = scene.handle::<Calendars>().await?;
			let ids = CalDavMock::ids();
			let update = async |title: &str, notice| {
				let update = EventUpdate {
					title: Some(title.into()),
					..default()
				};
				let id = ids.attended.clone();
				calendars
					.update(ids.calendar.clone(), id, update, None, notice)
					.await
			};
			let (has, lacks) = match schedules {
				true => (Notice::Send, Notice::Silent),
				false => (Notice::Silent, Notice::Send),
			};
			// 1. a notice it cannot give, though the update names nobody
			let refused = update("Picnic", lacks).await.unwrap_err();
			refused.downcast_ref::<Unsupported>().unwrap();
			let event = ids.attended.clone();
			calendars
				.remove(ids.calendar.clone(), event, None, lacks)
				.await
				.unwrap_err()
				.downcast_ref::<Unsupported>()
				.unwrap();
			seen.state().told.is_empty().xpect_true();
			// 2. one it can
			update("Picnic", has).await?.title.xpect_eq("Picnic");
			let told = match schedules {
				true => vec![format!("mailto:{}", CalDavMock::SEEN)],
				false => Vec::new(),
			};
			seen.state().told.clone().xpect_eq(told);
			OK
		})
		.await;
	}
}

/// An account that says otherwise of its server writes to nobody.
#[beet::test]
async fn refuses_a_server_unlike_its_account() {
	for schedules in [false, true] {
		let mock = CalDavMock::new(!schedules);
		let seen = mock.clone();
		with_account(&mock, schedules, "", move |scene| async move {
			let calendars = scene.handle::<Calendars>().await?;
			let ids = CalDavMock::ids();
			calendars
				.update(
					ids.calendar,
					ids.attended,
					EventUpdate {
						title: Some("Picnic".into()),
						..default()
					},
					None,
					match schedules {
						true => Notice::Send,
						false => Notice::Silent,
					},
				)
				.await
				.unwrap_err()
				.to_string()
				.xpect_contains(&format!("`schedules={}`", !schedules));
			seen.state().told.is_empty().xpect_true();
			OK
		})
		.await;
	}
}

/// A server that answers of little at once, or has no word for busy, gives the
/// same events and the same times.
#[beet::test]
async fn asks_for_less_where_it_must() {
	let mut found = Vec::new();
	for is_poor in [false, true] {
		let mock = CalDavMock::new(false);
		if is_poor {
			let mut state = mock.state();
			state.most_days = 12;
			state.has_free_busy = false;
			state.trips = true;
		}
		let kept = Arc::new(Mutex::new(None));
		let keep = kept.clone();
		with_scene(&mock, "", move |scene| async move {
			let calendars = scene.handle::<Calendars>().await?;
			let ids = CalDavMock::ids();
			let mut events = Vec::new();
			let mut page = None;
			loop {
				let calendar = ids.calendar.clone();
				let found =
					calendars.events(calendar, ids.during, page).await?;
				events.extend(found.items);
				page = found.next;
				if page.is_none() {
					break;
				}
			}
			let busy = calendars.busy(ids.calendar, ids.during).await?.times;
			*keep.lock().unwrap() = Some((events, busy));
			OK
		})
		.await;
		found.push(kept.lock().unwrap().take().unwrap());
	}
	found[0].0.len().xpect_eq(CalDavMock::ids().events.len());
	(found[0] == found[1]).xpect_true();
}
