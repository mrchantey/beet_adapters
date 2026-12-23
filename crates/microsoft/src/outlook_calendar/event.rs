//! An event as Graph writes it, and as the contract has it.
use super::recurrence::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl OutlookEvent {
	/// Every property an event is read by.
	pub const FIELDS: &'static str = "id,iCalUId,changeKey,seriesMasterId,\
		transactionId,subject,body,location,start,end,originalStartTimeZone,\
		originalEndTimeZone,isAllDay,isCancelled,isOrganizer,showAs,\
		isOnlineMeeting,onlineMeeting,onlineMeetingUrl,recurrence,\
		responseStatus,attendees";
	/// What tells only when it is.
	pub const TIMES: &'static str = "id,start,end,originalStartTimeZone,\
		originalEndTimeZone,isAllDay,isCancelled,showAs";
	/// Begins what Teams writes in the body of a meeting held there, how to
	/// join it
	/// ([Online meetings](https://learn.microsoft.com/en-us/graph/outlook-calendar-online-meetings)).
	const JOINING: &'static str = "________________________________________";

	pub fn is_canceled(&self) -> bool { self.is_cancelled == Some(true) }
	pub fn is_online(&self) -> bool { self.is_online_meeting == Some(true) }
	/// Whether it takes up its time.
	pub fn is_busy(&self) -> bool {
		!self.is_canceled() && Self::is_taken(self.show_as.as_deref())
	}

	/// Whether `status`, a `showAs`, takes up its time: working elsewhere does
	/// not, as Outlook's own `availabilityView` has it
	/// ([getSchedule](https://learn.microsoft.com/en-us/graph/api/calendar-getschedule)).
	/// Its case says nothing, `getSchedule` being shown answering `Busy`
	/// ([Get free/busy schedule](https://learn.microsoft.com/en-us/graph/outlook-get-free-busy-schedule)).
	pub fn is_taken(status: Option<&str>) -> bool {
		!status.is_some_and(|status| {
			["free", "workingElsewhere"]
				.iter()
				.any(|free| status.eq_ignore_ascii_case(free))
		})
	}

	/// Whether writing it tells anybody: Outlook does where its owner called
	/// it and somebody else is invited.
	pub fn tells(&self) -> bool {
		self.is_organizer != Some(false)
			&& self.attendees.as_ref().is_some_and(|all| !all.is_empty())
	}

	/// Whether reading its time takes the mailbox's zone, one it was written in
	/// being unknown.
	pub fn lacks_zone(&self) -> bool {
		[&self.original_start_time_zone, &self.original_end_time_zone]
			.into_iter()
			.any(|zone| Self::zone(zone).is_none())
	}

	/// The owner's own answer to somebody else's invitation, which their
	/// attendee does not say.
	fn own_answer(&self) -> Option<AttendeeResponse> {
		let is_invited = self.is_organizer == Some(false)
			&& self.attendees.as_ref().is_some_and(|all| !all.is_empty());
		is_invited
			.then(|| self.response_status.as_ref()?.response())
			.flatten()
			.filter(|answer| *answer != AttendeeResponse::Waiting)
	}

	/// Whether reading its attendees takes knowing which its owner is.
	pub fn lacks_owner(&self) -> bool { self.own_answer().is_some() }

	fn zone(name: &Option<SmolStr>) -> Option<TimeZoneId> {
		WindowsZone::read(name.as_deref()?)
	}

	/// `zone` is the mailbox's own, `owner` the address of whose calendar it is
	/// in, each asked for only where it [`lacks`](Self::lacks_zone) it.
	pub fn into_event(
		self,
		zone: &TimeZoneId,
		owner: Option<&str>,
	) -> Result<CalendarEvent> {
		let span = self.span(zone)?;
		let own = self.own_answer();
		let is_online = self.is_online();
		let mut attendees = self
			.attendees
			.iter()
			.flatten()
			.filter_map(OutlookAttendee::attendee)
			.collect::<Vec<_>>();
		if let (Some(answer), Some(owner)) = (own, owner) {
			for attendee in &mut attendees {
				if attendee.address.eq_ignore_ascii_case(owner) {
					attendee.response = answer.clone();
				}
			}
		}
		CalendarEvent {
			id: CalendarEventId::parse(&self.id)?,
			series: self
				.series_master_id
				.as_deref()
				.map(CalendarEventId::parse)
				.transpose()?,
			status: match (self.is_canceled(), self.show_as.as_deref()) {
				(true, _) => EventStatus::Canceled,
				(false, Some("tentative")) => EventStatus::Tentative,
				(false, _) => EventStatus::Confirmed,
			},
			is_busy: self.is_busy(),
			repeats: self.recurrence.as_ref().map(OutlookRecurrence::read),
			uid: self.ical_uid,
			title: self.subject.unwrap_or_default(),
			description: self
				.body
				.and_then(|body| body.content)
				.map(|text| Self::words(&text, is_online))
				.unwrap_or_default(),
			location: self
				.location
				.and_then(|place| place.display_name)
				.unwrap_or_default(),
			span,
			attendees,
			join_url: self
				.online_meeting
				.and_then(|meeting| meeting.join_url)
				.or(self.online_meeting_url)
				.and_then(|url| Url::parse_absolute(&url).ok()),
			revision: self
				.change_key
				.as_deref()
				.map(EventRevision::parse)
				.transpose()?,
		}
		.xok()
	}

	/// The end Graph writes is excluded, so whole days end the day before.
	pub fn span(&self, zone: &TimeZoneId) -> Result<EventSpan> {
		let (Some(start), Some(end)) = (&self.start, &self.end) else {
			bevybail!("Outlook says no time for the event `{}`", self.id);
		};
		let written = |name| Self::zone(name).unwrap_or_else(|| zone.clone());
		let start_zone = written(&self.original_start_time_zone);
		if self.is_all_day == Some(true) {
			let first = start.day(&start_zone)?;
			let last = end.day(&start_zone)?.add_days(-1);
			// one that ends as it begins is of that day
			return EventSpan::Days(DateRange::days(first, last.max(first))?)
				.xok();
		}
		let end_zone = written(&self.original_end_time_zone);
		EventSpan::Times(TimeSpan::new(
			ZonedTime::new(start.instant()?, start_zone),
			ZonedTime::new(end.instant()?, end_zone),
		)?)
		.xok()
	}

	/// What somebody wrote of it, but for how to join where it is online.
	fn words(text: &str, is_online: bool) -> String {
		let text = text.replace("\r\n", "\n");
		let words = match is_online {
			true => text.split(Self::JOINING).next().unwrap_or_default(),
			false => &text,
		};
		words.trim_end().to_string()
	}

	/// The fields that make `event`, but for its times.
	pub fn write(event: &NewEvent) -> Json {
		json!({
			"subject": event.title,
			"body": Self::body(&event.description),
			"location": {"displayName": event.location},
			"showAs": Self::show_as(event.is_busy),
			"attendees": event
				.attendees
				.iter()
				.map(OutlookAttendee::write)
				.collect::<Vec<_>>(),
		})
	}

	/// The fields `update` changes, but for its times, its description and its
	/// attendees, which go by what the event is now.
	pub fn write_update(update: &EventUpdate) -> Json {
		let mut json = json!({});
		if let Some(title) = &update.title {
			json["subject"] = title.as_str().into();
		}
		if let Some(location) = &update.location {
			json["location"] = json!({"displayName": location});
		}
		if let Some(is_busy) = update.is_busy {
			json["showAs"] = Self::show_as(is_busy).into();
		}
		json
	}

	fn show_as(is_busy: bool) -> &'static str {
		match is_busy {
			true => "busy",
			false => "free",
		}
	}

	pub fn body(description: &str) -> Json {
		json!({"contentType": "text", "content": description})
	}

	/// `description` before how to join, as `html` has it, for a meeting would
	/// no longer be online without
	/// ([Update event](https://learn.microsoft.com/en-us/graph/api/event-update)).
	pub fn online_body(description: &str, html: &str) -> Json {
		let Some(joining) = html.find(Self::JOINING) else {
			return Self::body(description);
		};
		// from the element its line is in
		let joining = html[..joining].rfind("<div").unwrap_or(joining);
		let words =
			html_ext::escape_xml_text(description).replace('\n', "<br>");
		json!({
			"contentType": "html",
			"content": format!("<html><body>{words}{}", &html[joining..]),
		})
	}

	/// The attendees once `update` has invited and uninvited, the rest as they
	/// were. `None` where that changes nothing.
	pub fn invited(
		&self,
		update: &EventUpdate,
	) -> Option<Vec<OutlookAttendee>> {
		let known = self.attendees.clone().unwrap_or_default();
		let mut attendees = known.clone();
		attendees.retain(|one| {
			!update.uninvite.iter().any(|address| one.is_at(address))
		});
		for attendee in &update.invite {
			if !attendees.iter().any(|one| one.is_at(&attendee.address)) {
				attendees.push(OutlookAttendee::write(attendee));
			}
		}
		(attendees != known).then_some(attendees)
	}
}

impl OutlookMoment {
	const MIDNIGHT: &'static str = "T00:00:00";

	pub fn instant(&self) -> Result<Timestamp> {
		let zone = WindowsZone::read(&self.time_zone).ok_or_else(|| {
			bevyhow!("Outlook gives a time in a zone nobody knows")
		})?;
		ZonedTime::from_local(&self.date_time, zone)?.at.xok()
	}

	/// The day that begins at this midnight. Whether Graph answers the midnight
	/// itself or its instant in UTC no page says, and either tells: the instant
	/// is midnight in UTC only where `zone` is.
	fn day(&self, zone: &TimeZoneId) -> Result<Date> {
		match self.date_time.split_once(Self::MIDNIGHT) {
			Some((day, _)) => Date::parse(day),
			None => ZonedTime::new(self.instant()?, zone.clone()).date(),
		}
	}

	/// `span` as the properties that hold it, whole days being those of the
	/// Windows zone `days_in`.
	pub fn write(span: &EventSpan, days_in: &str) -> Result<Json> {
		match span {
			EventSpan::Days(days) => {
				let (first, last) = days.to_days()?;
				let day = |date: Date| {
					json!({
						"dateTime": format!("{date}{}", Self::MIDNIGHT),
						"timeZone": days_in,
					})
				};
				json!({
					"isAllDay": true,
					"start": day(first),
					"end": day(last.add_days(1)),
				})
			}
			EventSpan::Times(span) => {
				let time = |time: &ZonedTime| {
					json!({
						"dateTime": time.format_local()?,
						"timeZone": WindowsZone::write(&time.zone, time.at)?,
					})
					.xok::<BevyError>()
				};
				json!({
					"isAllDay": false,
					"start": time(&span.start)?,
					"end": time(&span.end)?,
				})
			}
		}
		.xok()
	}
}

impl OutlookResponse {
	fn response(&self) -> Option<AttendeeResponse> {
		match self.response.as_deref()? {
			"none" | "notResponded" => AttendeeResponse::Waiting,
			"accepted" | "organizer" => AttendeeResponse::Accepted,
			"tentativelyAccepted" => AttendeeResponse::Tentative,
			"declined" => AttendeeResponse::Declined,
			response => AttendeeResponse::Unknown(response.into()),
		}
		.xsome()
	}
}

impl OutlookAttendee {
	/// Whether it is the attendee at `address`, whose case says nothing.
	fn is_at(&self, address: &str) -> bool {
		self.email_address
			.address
			.as_ref()
			.is_some_and(|known| known.eq_ignore_ascii_case(address))
	}

	/// `None` for one with no address.
	fn attendee(&self) -> Option<EventAttendee> {
		let address = self.email_address.address.clone()?;
		EventAttendee {
			name: self
				.email_address
				.name
				.clone()
				.filter(|name| !name.is_empty() && *name != address),
			address,
			role: match self.role.as_deref() {
				None | Some("required") => AttendeeRole::Required,
				Some("optional") => AttendeeRole::Optional,
				Some("resource") => AttendeeRole::Resource,
				Some(role) => AttendeeRole::Unknown(role.into()),
			},
			response: self
				.status
				.as_ref()
				.and_then(OutlookResponse::response)
				.unwrap_or(AttendeeResponse::Waiting),
		}
		.xsome()
	}

	/// Their answer is theirs to give, so none is written.
	fn write(attendee: &EventAttendee) -> Self {
		Self {
			email_address: OutlookPerson {
				name: attendee.name.clone(),
				address: attendee.address.clone().xsome(),
			},
			role: match &attendee.role {
				AttendeeRole::Required => "required".into(),
				AttendeeRole::Optional => "optional".into(),
				AttendeeRole::Resource => "resource".into(),
				AttendeeRole::Unknown(role) => role.clone(),
			}
			.xsome(),
			status: None,
			rest: default(),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn event(json: Json) -> OutlookEvent {
		serde_json::from_value(json).unwrap()
	}

	/// The day is the same whichever way its midnight is answered.
	#[beet::test]
	fn reads_whole_days() {
		let day = |text| Date::parse(text).unwrap();
		let days = EventSpan::Days(
			DateRange::days(day("2027-03-02"), day("2027-03-03")).unwrap(),
		);
		for (zone, start, end) in [
			(
				"AUS Eastern Standard Time",
				"2027-03-02T00",
				"2027-03-04T00",
			),
			(
				"AUS Eastern Standard Time",
				"2027-03-01T13",
				"2027-03-03T13",
			),
			("Eastern Standard Time", "2027-03-02T05", "2027-03-04T05"),
			("GMT Standard Time", "2027-03-02T00", "2027-03-04T00"),
		] {
			let moment = |hour: &str| {
				json!({
					"dateTime": format!("{hour}:00:00.0000000"),
					"timeZone": "UTC",
				})
			};
			event(json!({
				"id": "AAk1", "isAllDay": true,
				"originalStartTimeZone": zone, "originalEndTimeZone": zone,
				"start": moment(start), "end": moment(end),
			}))
			.span(&TimeZoneId::utc())
			.unwrap()
			.xpect_eq(days.clone());
		}
	}

	/// Everything Graph says of the others is written back.
	#[beet::test]
	fn keeps_the_others_as_they_were() {
		let others = json!([{
			"emailAddress": {"name": "Robin", "address": "Robin@example.com"},
			"type": "required",
			"status": {"response": "accepted", "time": "2027-02-01T09:00:00Z"},
			"proposedNewTime": null,
		}]);
		let event = event(json!({"id": "AAk1", "attendees": others}));
		let wren = EventAttendee {
			address: "wren@example.com".into(),
			name: None,
			role: AttendeeRole::Optional,
			response: AttendeeResponse::Waiting,
		};
		let invited = event
			.invited(&EventUpdate {
				invite: vec![wren],
				..default()
			})
			.unwrap();
		let invited = serde_json::to_value(invited).unwrap();
		invited[0].clone().xpect_eq(others[0].clone());
		invited[1].clone().xpect_eq(json!({
			"emailAddress": {"address": "wren@example.com"}, "type": "optional",
		}));
	}
}
