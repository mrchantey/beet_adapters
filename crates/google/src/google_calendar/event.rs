//! An event as Google writes it, and as the contract has it.
use super::api::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl GoogleEvent {
	/// Deleted, or an occurrence taken out of its series.
	pub fn is_canceled(&self) -> bool {
		self.status.as_deref() == Some("cancelled")
	}

	/// Whether a time of it is in a zone it does not say, or that is unknown.
	pub fn lacks_zone(&self) -> bool {
		[&self.start, &self.end]
			.into_iter()
			.flatten()
			.any(GoogleMoment::lacks_zone)
	}

	/// `zone` is its calendar's own.
	pub fn into_event(self, zone: &TimeZoneId) -> Result<CalendarEvent> {
		let span = self.span(zone)?;
		let repeats = self.repeats(&span);
		let status = match self.status.as_deref() {
			None | Some("confirmed") => EventStatus::Confirmed,
			Some("tentative") => EventStatus::Tentative,
			Some("cancelled") => EventStatus::Canceled,
			Some(status) => EventStatus::Unknown(status.into()),
		};
		CalendarEvent {
			id: CalendarEventId::parse(&self.id)?,
			series: self
				.recurring_event_id
				.as_deref()
				.map(CalendarEventId::parse)
				.transpose()?,
			uid: self.ical_uid,
			title: self.summary.unwrap_or_default(),
			description: self.description.unwrap_or_default(),
			location: self.location.unwrap_or_default(),
			span,
			status,
			is_busy: self.transparency.as_deref() != Some("transparent"),
			attendees: self
				.attendees
				.iter()
				.filter_map(GoogleAttendee::attendee)
				.collect(),
			join_url: self
				.hangout_link
				.or_else(|| self.conference_data?.join_url())
				.and_then(|url| Url::parse(&url).ok()),
			repeats,
			revision: self
				.etag
				.as_deref()
				.map(EventRevision::parse)
				.transpose()?,
		}
		.xok()
	}

	/// The end Google writes is excluded, so whole days end the day before.
	fn span(&self, zone: &TimeZoneId) -> Result<EventSpan> {
		let (Some(start), Some(end)) = (&self.start, &self.end) else {
			bevybail!("Google says no time for the event `{}`", self.id);
		};
		match (&start.date, &end.date) {
			(Some(first), Some(end)) => {
				let first = Date::parse(first)?;
				let last = Date::parse(end)?.add_days(-1);
				// one that ends as it begins is of that day
				EventSpan::Days(DateRange::days(first, last.max(first))?)
			}
			_ => EventSpan::Times(TimeSpan::new(
				start.time(zone)?,
				end.time(zone)?,
			)?),
		}
		.xok()
	}

	fn repeats(&self, first: &EventSpan) -> Option<Repeats> {
		if self.recurrence.is_empty() {
			return None;
		}
		let rule = match self.recurrence.as_slice() {
			[line] => line
				.strip_prefix("RRULE:")
				.and_then(|rule| Recurrence::parse_rrule(rule, first)),
			// an exception or a date added is more than a rule says
			_ => None,
		};
		match rule {
			Some(rule) => Repeats::Rule(rule),
			None => Repeats::Other(self.recurrence.join("\n").into()),
		}
		.xsome()
	}

	/// The fields of `Event` that make `event`.
	pub fn write(event: &NewEvent) -> Result<Json> {
		let (start, end) = GoogleMoment::write(&event.span)?;
		let mut json = json!({
			"summary": event.title,
			"description": event.description,
			"location": event.location,
			"start": start,
			"end": end,
			"transparency": Self::transparency(event.is_busy),
			"attendees": event
				.attendees
				.iter()
				.map(GoogleAttendee::write)
				.collect::<Vec<_>>(),
		});
		if let Some(rule) = &event.repeats {
			let rule = format!("RRULE:{}", rule.to_rrule(&event.span)?);
			json["recurrence"] = json!([rule]);
		}
		json.xok()
	}

	/// The fields `update` changes, its attendees but for.
	pub fn write_update(update: &EventUpdate) -> Result<Json> {
		let mut json = json!({});
		for (field, value) in [
			("summary", &update.title),
			("description", &update.description),
			("location", &update.location),
		] {
			if let Some(value) = value {
				json[field] = value.as_str().into();
			}
		}
		if let Some(is_busy) = update.is_busy {
			json["transparency"] = Self::transparency(is_busy).into();
		}
		if let Some(span) = &update.span {
			let (start, end) = GoogleMoment::write(span)?;
			(json["start"], json["end"]) = (start, end);
		}
		json.xok()
	}

	fn transparency(is_busy: bool) -> &'static str {
		match is_busy {
			true => "opaque",
			false => "transparent",
		}
	}

	/// The attendees once `update` has invited and uninvited, the rest as they
	/// were. `None` where that changes nothing.
	pub fn invited(&self, update: &EventUpdate) -> Option<Vec<GoogleAttendee>> {
		let mut attendees = self.attendees.clone();
		attendees.retain(|known| {
			!update.uninvite.iter().any(|address| known.is_at(address))
		});
		for attendee in &update.invite {
			if !attendees.iter().any(|one| one.is_at(&attendee.address)) {
				attendees.push(GoogleAttendee::write(attendee));
			}
		}
		(attendees != self.attendees).then_some(attendees)
	}
}

impl GoogleMoment {
	fn zone(&self) -> Option<TimeZoneId> {
		TimeZoneId::parse(self.time_zone.as_deref()?).ok()
	}

	fn lacks_zone(&self) -> bool {
		self.date_time.is_some() && self.zone().is_none()
	}

	fn time(&self, calendar: &TimeZoneId) -> Result<ZonedTime> {
		let zone = self.zone().unwrap_or_else(|| calendar.clone());
		self.date_time
			.as_deref()
			.and_then(Timestamp::parse_rfc3339)
			.map(|instant| ZonedTime::new(instant, zone))
			.ok_or_else(|| bevyhow!("Google gives a time that is not one"))
	}

	/// The start and end of `span`, each saying what it is not, so an event of
	/// times may become one of days.
	fn write(span: &EventSpan) -> Result<(Json, Json)> {
		match span {
			EventSpan::Days(days) => {
				let (first, last) = days.to_days()?;
				let day = |date: Date| {
					json!({
						"date": date.to_string(),
						"dateTime": null,
						"timeZone": null,
					})
				};
				(day(first), day(last.add_days(1)))
			}
			EventSpan::Times(span) => {
				let time = |time: &ZonedTime| {
					json!({
						"date": null,
						"dateTime": time.format_rfc3339()?,
						"timeZone": time.zone.to_string(),
					})
					.xok::<BevyError>()
				};
				(time(&span.start)?, time(&span.end)?)
			}
		}
		.xok()
	}
}

impl GoogleAttendee {
	/// Whether it is the attendee at `address`, whose case says nothing.
	pub fn is_at(&self, address: &str) -> bool {
		self.email
			.as_ref()
			.is_some_and(|email| email.eq_ignore_ascii_case(address))
	}

	/// `None` for one with no address.
	fn attendee(&self) -> Option<EventAttendee> {
		EventAttendee {
			address: self.email.clone()?,
			name: self.display_name.clone(),
			role: match (self.resource, self.optional) {
				(true, _) => AttendeeRole::Resource,
				(false, true) => AttendeeRole::Optional,
				(false, false) => AttendeeRole::Required,
			},
			response: match self.response_status.as_deref() {
				None | Some("needsAction") => AttendeeResponse::Waiting,
				Some("accepted") => AttendeeResponse::Accepted,
				Some("tentative") => AttendeeResponse::Tentative,
				Some("declined") => AttendeeResponse::Declined,
				Some(status) => AttendeeResponse::Unknown(status.into()),
			},
		}
		.xsome()
	}

	fn write(attendee: &EventAttendee) -> Self {
		Self {
			email: attendee.address.clone().xsome(),
			display_name: attendee.name.clone(),
			optional: attendee.role == AttendeeRole::Optional,
			resource: attendee.role == AttendeeRole::Resource,
			is_self: false,
			response_status: Self::status(&attendee.response).xsome(),
			rest: default(),
		}
	}

	/// The word for `response`.
	pub fn status(response: &AttendeeResponse) -> SmolStr {
		match response {
			AttendeeResponse::Waiting => "needsAction".into(),
			AttendeeResponse::Accepted => "accepted".into(),
			AttendeeResponse::Tentative => "tentative".into(),
			AttendeeResponse::Declined => "declined".into(),
			AttendeeResponse::Unknown(status) => status.clone(),
		}
	}
}

impl GoogleConference {
	/// Where one joins by a browser, not by telephone.
	fn join_url(self) -> Option<SmolStr> {
		self.entry_points
			.into_iter()
			.find(|entry| entry.entry_point_type.as_deref() == Some("video"))?
			.uri
	}
}

impl GoogleCalendarEntry {
	pub fn calendar(self) -> Result<Calendar> {
		Calendar {
			name: self
				.summary_override
				.or(self.summary)
				.unwrap_or_else(|| self.id.clone()),
			id: CalendarId::parse(&self.id)?,
			zone: GoogleCalendarApi::zone_of(self.time_zone.as_deref()),
			access: match self.access_role.as_str() {
				"freeBusyReader" => CalendarAccess::Busy,
				"reader" => CalendarAccess::Read,
				"writerWithoutPrivateAccess" | "writer" | "owner" => {
					CalendarAccess::Write
				}
				_ => CalendarAccess::Unknown(self.access_role),
			},
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn event(json: Json) -> GoogleEvent {
		serde_json::from_value(json).unwrap()
	}

	fn read(json: Json) -> CalendarEvent {
		let zone = TimeZoneId::parse("Australia/Sydney").unwrap();
		event(json).into_event(&zone).unwrap()
	}

	/// Whole days end the day before, and what a rule cannot hold is given as
	/// it was written.
	#[beet::test]
	fn reads_an_event() {
		let read = read(json!({
			"id": "7cbh8rpc", "etag": "\"33\"", "summary": "Harvest",
			"start": {"date": "2027-03-01"}, "end": {"date": "2027-03-03"},
			"recurrence": [
				"RRULE:FREQ=WEEKLY;BYDAY=MO", "EXDATE;VALUE=DATE:20270308",
			],
			"attendees": [
				{"id": "1100"},
				{"email": "robin@example.com", "optional": true},
			],
			"conferenceData": {"entryPoints": [
				{"entryPointType": "phone", "uri": "tel:+15550100"},
				{"entryPointType": "video", "uri": "https://meet.example.com/a"},
			]},
		}));
		let day = |text| Date::parse(text).unwrap();
		read.span.xpect_eq(EventSpan::Days(
			DateRange::days(day("2027-03-01"), day("2027-03-02")).unwrap(),
		));
		read.repeats.unwrap().xpect_eq(Repeats::Other(
			"RRULE:FREQ=WEEKLY;BYDAY=MO\nEXDATE;VALUE=DATE:20270308".into(),
		));
		read.is_busy.xpect_true();
		read.attendees.len().xpect_eq(1);
		read.attendees[0]
			.role
			.clone()
			.xpect_eq(AttendeeRole::Optional);
		read.join_url
			.unwrap()
			.to_string()
			.as_str()
			.xpect_eq("https://meet.example.com/a");
	}

	/// A time is in its own zone, else in its calendar's.
	#[beet::test]
	fn reads_a_time() {
		let start = |zone: Json| {
			let json = json!({
				"id": "7cbh8rpc",
				"start": {
					"dateTime": "2027-03-01T09:00:00+11:00", "timeZone": zone,
				},
				"end": {"dateTime": "2027-03-01T09:00:00+11:00"},
			});
			let EventSpan::Times(span) = read(json).span else {
				panic!("it is of times");
			};
			span.start.format_local().unwrap()
		};
		start(json!(null)).as_str().xpect_eq("2027-03-01T09:00:00");
		start(json!("Mars/Olympus"))
			.as_str()
			.xpect_eq("2027-03-01T09:00:00");
		start(json!("Europe/Paris"))
			.as_str()
			.xpect_eq("2027-02-28T23:00:00");
	}

	/// Everything Google says of the others is written back.
	#[beet::test]
	fn keeps_the_others_as_they_were() {
		let others = json!([{
			"email": "Robin@example.com", "responseStatus": "accepted",
			"comment": "Bringing tea", "additionalGuests": 1,
		}]);
		let event = event(json!({"id": "7cbh8rpc", "attendees": others}));
		let update = |invite: &[&str], uninvite: &[&str]| EventUpdate {
			invite: invite
				.iter()
				.map(|address| EventAttendee {
					address: (*address).into(),
					name: None,
					role: AttendeeRole::Required,
					response: AttendeeResponse::Waiting,
				})
				.collect(),
			uninvite: uninvite.iter().copied().map(SmolStr::new).collect(),
			..default()
		};
		let invited = event.invited(&update(&["wren@example.com"], &[]));
		serde_json::to_value(&invited.unwrap()[..1])
			.unwrap()
			.xpect_eq(others);
		event
			.invited(&update(&["robin@example.com"], &["wren@example.com"]))
			.xpect_none();
		event
			.invited(&update(&[], &["ROBIN@example.com"]))
			.unwrap()
			.is_empty()
			.xpect_true();
	}
}
