//! An event as Zoom writes it, and as the contract has it.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl WireEvent {
	/// Deleted, or an occurrence taken out of its series.
	pub fn is_canceled(&self) -> bool {
		self.status.as_deref() == Some("cancelled")
	}

	pub fn is_series(&self) -> bool { !self.recurrence.is_empty() }

	/// Whether a time of it is in a zone it does not say, or that is unknown.
	pub fn lacks_zone(&self) -> bool {
		[&self.start, &self.end]
			.into_iter()
			.flatten()
			.any(WireMoment::lacks_zone)
	}

	/// `zone` is its calendar's own, and `series` what it is an occurrence of.
	pub fn into_event(
		self,
		zone: &TimeZoneId,
		series: Option<CalendarEventId>,
	) -> Result<CalendarEvent> {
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
			series,
			// said of an event asked for alone, and of none in a list
			uid: None,
			title: self.summary.unwrap_or_default(),
			description: self.description.unwrap_or_default(),
			location: self.location.unwrap_or_default(),
			span,
			status,
			is_busy: self.transparency.as_deref() != Some("transparent"),
			attendees: self
				.attendees
				.iter()
				.map(WireAttendee::attendee)
				.collect(),
			join_url: None,
			repeats,
			revision: self
				.updated
				.as_deref()
				.map(EventRevision::parse)
				.transpose()?,
		}
		.xok()
	}

	/// The end Zoom writes is excluded, so whole days end the day before.
	pub fn span(&self, zone: &TimeZoneId) -> Result<EventSpan> {
		let (start, end) = self.moments()?;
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

	fn moments(&self) -> Result<(&WireMoment, &WireMoment)> {
		match (&self.start, &self.end) {
			(Some(start), Some(end)) => (start, end).xok(),
			_ => bevybail!("Zoom says no time for the event `{}`", self.id),
		}
	}

	fn repeats(&self, first: &EventSpan) -> Option<Repeats> {
		if !self.is_series() {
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

	/// The fields that make `event`.
	pub fn write(event: &NewEvent) -> Result<Json> {
		let (start, end) = WireMoment::write(&event.span)?;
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
				.map(WireAttendee::write)
				.collect::<Vec<_>>(),
		});
		if let Some(rule) = &event.repeats {
			let rule = format!("RRULE:{}", rule.to_rrule(&event.span)?);
			json["recurrence"] = json!([rule]);
		}
		json.xok()
	}

	/// The fields `update` changes, `None` where it changes nothing. The times
	/// go with every one, as they were where they are not changed.
	pub fn write_update(&self, update: &EventUpdate) -> Result<Option<Json>> {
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
		if let Some(attendees) = self.invited(update) {
			json["attendees"] = serde_json::to_value(attendees)?;
		}
		let is_whole = json.as_object().is_some_and(|json| json.is_empty());
		if is_whole && update.span.is_none() {
			return None.xok();
		}
		self.at_its_time(json, update.span.as_ref())?.xsome().xok()
	}

	/// `json` with the start and end that every change must say.
	fn at_its_time(
		&self,
		mut json: Json,
		span: Option<&EventSpan>,
	) -> Result<Json> {
		let (start, end) = match span {
			Some(span) => WireMoment::write(span)?,
			None => {
				let (start, end) = self.moments()?;
				(start.clone(), end.clone())
			}
		};
		json["start"] = serde_json::to_value(start)?;
		json["end"] = serde_json::to_value(end)?;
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
	fn invited(&self, update: &EventUpdate) -> Option<Vec<WireAttendee>> {
		let mut attendees = self.attendees.clone();
		attendees.retain(|known| {
			!update.uninvite.iter().any(|address| known.is_at(address))
		});
		for attendee in &update.invite {
			if !attendees.iter().any(|one| one.is_at(&attendee.address)) {
				attendees.push(WireAttendee::write(attendee));
			}
		}
		(attendees != self.attendees).then_some(attendees)
	}

	/// The fields that give the answer of the attendee at `address`, the
	/// others' as they were. `None` where nobody there is invited.
	pub fn write_response(
		&self,
		address: &str,
		response: &AttendeeResponse,
	) -> Result<Option<Json>> {
		let mut attendees = self.attendees.clone();
		let Some(own) = attendees.iter_mut().find(|one| one.is_at(address))
		else {
			return None.xok();
		};
		own.response_status = WireAttendee::status(response).xsome();
		self.at_its_time(json!({ "attendees": attendees }), None)?
			.xsome()
			.xok()
	}

	/// What the attendee at `address` has answered.
	pub fn response_of(&self, address: &str) -> Option<AttendeeResponse> {
		self.attendees
			.iter()
			.find(|one| one.is_at(address))
			.map(|one| one.attendee().response)
	}
}

impl WireMoment {
	fn zone(&self) -> Option<TimeZoneId> {
		TimeZoneId::parse(self.time_zone.as_deref()?).ok()
	}

	fn lacks_zone(&self) -> bool {
		self.date.is_none() && self.zone().is_none()
	}

	fn time(&self, calendar: &TimeZoneId) -> Result<ZonedTime> {
		let zone = self.zone().unwrap_or_else(|| calendar.clone());
		self.date_time
			.as_deref()
			.and_then(Timestamp::parse_rfc3339)
			.map(|instant| ZonedTime::new(instant, zone))
			.ok_or_else(|| bevyhow!("Zoom gives a time that is not one"))
	}

	/// The start and end of `span`.
	fn write(span: &EventSpan) -> Result<(Self, Self)> {
		match span {
			EventSpan::Days(days) => {
				let (first, last) = days.to_days()?;
				let day = |date: Date| Self {
					date: Some(date.to_string().into()),
					date_time: None,
					time_zone: None,
				};
				(day(first), day(last.add_days(1)))
			}
			EventSpan::Times(span) => {
				let time = |time: &ZonedTime| {
					Self {
						date: None,
						date_time: Some(time.format_rfc3339()?.into()),
						time_zone: Some(time.zone.to_string().into()),
					}
					.xok::<BevyError>()
				};
				(time(&span.start)?, time(&span.end)?)
			}
		}
		.xok()
	}
}

impl WireAttendee {
	/// Whether it is the attendee at `address`, whose case says nothing.
	fn is_at(&self, address: &str) -> bool {
		self.email.eq_ignore_ascii_case(address)
	}

	fn attendee(&self) -> EventAttendee {
		EventAttendee {
			address: self.email.clone(),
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
	}

	fn write(attendee: &EventAttendee) -> Self {
		Self {
			email: attendee.address.clone(),
			display_name: attendee.name.clone(),
			optional: attendee.role == AttendeeRole::Optional,
			resource: attendee.role == AttendeeRole::Resource,
			response_status: Self::status(&attendee.response).xsome(),
			additional_guests: None,
		}
	}

	/// The word for `response`.
	fn status(response: &AttendeeResponse) -> SmolStr {
		match response {
			AttendeeResponse::Waiting => "needsAction".into(),
			AttendeeResponse::Accepted => "accepted".into(),
			AttendeeResponse::Tentative => "tentative".into(),
			AttendeeResponse::Declined => "declined".into(),
			AttendeeResponse::Unknown(status) => status.clone(),
		}
	}
}

impl WireCalendar {
	pub fn calendar(self) -> Result<Calendar> {
		Calendar {
			name: [self.summary_override, self.summary]
				.into_iter()
				.flatten()
				.find(|name| !name.is_empty())
				.unwrap_or_else(|| self.id.clone()),
			id: CalendarId::parse(&self.id)?,
			zone: ZoomClient::zone_of(self.time_zone.as_deref()),
			access: match self.access_role.as_str() {
				"freeBusyReader" => CalendarAccess::Busy,
				"reader" => CalendarAccess::Read,
				"writer" | "owner" => CalendarAccess::Write,
				_ => CalendarAccess::Unknown(self.access_role),
			},
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn event(json: Json) -> WireEvent { serde_json::from_value(json).unwrap() }

	/// Whole days end the day before, and what a rule cannot hold is given as
	/// it was written.
	#[beet::test]
	fn reads_whole_days() {
		let read = event(json!({
			"id": "0lyk1qjj", "summary": "Harvest",
			"start": {"date": "2027-03-01"}, "end": {"date": "2027-03-03"},
			"recurrence": [
				"RRULE:FREQ=WEEKLY;BYDAY=MO", "EXDATE;VALUE=DATE:20270308",
			],
		}))
		.into_event(&TimeZoneId::utc(), None)
		.unwrap();
		let day = |text| Date::parse(text).unwrap();
		read.span.xpect_eq(EventSpan::Days(
			DateRange::days(day("2027-03-01"), day("2027-03-02")).unwrap(),
		));
		read.repeats.unwrap().xpect_eq(Repeats::Other(
			"RRULE:FREQ=WEEKLY;BYDAY=MO\nEXDATE;VALUE=DATE:20270308".into(),
		));
		read.is_busy.xpect_true();
	}

	/// Everything Zoom says of the others is written back, and the times as
	/// they were said, no change being taken without them.
	#[beet::test]
	fn keeps_what_it_does_not_change() {
		let others = json!([{
			"email": "Robin@example.com", "displayName": "Robin",
			"optional": true, "resource": false,
			"responseStatus": "accepted", "additionalGuests": 1,
		}]);
		let start = json!({"dateTime": "2027-03-01T09:00:00+11:00"});
		let end = json!({"dateTime": "2027-03-01T10:00:00+11:00"});
		let event = event(json!({
			"id": "0lyk1qjj", "attendees": others, "start": start, "end": end,
		}));
		let update = |invite: &[&str], uninvite: &[&str]| {
			event
				.write_update(&EventUpdate {
					invite: invite
						.iter()
						.map(|address| EventAttendee {
							address: (*address).into(),
							name: None,
							role: AttendeeRole::Required,
							response: AttendeeResponse::Waiting,
						})
						.collect(),
					uninvite: uninvite
						.iter()
						.copied()
						.map(SmolStr::new)
						.collect(),
					..default()
				})
				.unwrap()
		};
		let written = update(&["wren@example.com"], &[]).unwrap();
		written["attendees"][0].xpect_eq(others[0].clone());
		written["start"].xpect_eq(start);
		written["end"].xpect_eq(end);
		update(&["robin@example.com"], &["wren@example.com"]).xpect_none();
		update(&[], &["ROBIN@example.com"]).unwrap()["attendees"]
			.xpect_eq(json!([]));
	}
}
