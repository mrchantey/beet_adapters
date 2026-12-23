//! What a [`CalendlyDesk`] can be booked for, a service being an event type.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl AppointmentProvider for CalendlyDesk {
	fn services(&self) -> Reply<Vec<Service>> {
		let this = self.clone();
		Box::pin(async move {
			let user = this.user().await?;
			let mut services = Vec::new();
			let mut page = None;
			loop {
				let request = Request::get("event_types")
					.with_param("user", &user.uri.0)
					.with_param("active", "true");
				let answer = this
					.read::<WirePage<WireEventType>>(
						"list event types",
						WirePage::<WireEventType>::request(
							request,
							WirePage::<WireEventType>::MOST,
							page.as_ref(),
						),
					)
					.await?;
				page = answer.next();
				for kind in answer.collection {
					if kind.is_for_sale() {
						services.push(kind.read()?);
					}
				}
				if page.is_none() {
					return services.xok();
				}
			}
		})
	}

	/// Asked for a month at a time, the most Calendly answers, from now on.
	fn open_slots(
		&self,
		service: ServiceId,
		days: DateRange,
	) -> Reply<Vec<OpenSlot>> {
		/// A day short of the 31 allowed, one of them being longer where a
		/// clock is put back.
		const DAYS: i64 = 30;
		/// Calendly takes no time already past, and a request takes a moment.
		const SOON: Duration = Duration::from_secs(60);
		let this = self.clone();
		Box::pin(async move {
			let action = "list open times";
			let kind = this.event_type(action, &service).await?;
			let zone = this.user().await?.zone()?;
			let (mut first, last) = days.to_days()?;
			let now = Timestamp::now() + SOON;
			let start = |day| {
				ZonedTime::start_of_day(day, zone.clone()).map(|day| day.at)
			};
			let mut slots = Vec::new();
			while first <= last {
				let after = first.add_days(DAYS).min(last.add_days(1));
				let (since, until) = (start(first)?.max(now), start(after)?);
				first = after;
				if since >= until {
					continue;
				}
				let request = Request::get("event_type_available_times")
					.with_param("event_type", &kind.uri.0)
					.with_param("start_time", &since.format_iso8601())
					.with_param("end_time", &until.format_iso8601());
				let answer =
					this.read::<WirePage<WireTime>>(action, request).await?;
				for time in answer.collection {
					let starts = WireEvent::time(&time.start_time)?;
					// one on the seam of two asks is the later's
					if time.status == "available"
						&& (since..until).contains(&starts)
					{
						slots.push(kind.open_slot(&service, time, &zone)?);
					}
				}
			}
			slots.sort_by_key(|slot| slot.span.start.at);
			slots.xok()
		})
	}

	fn book(
		&self,
		appointment: NewAppointment,
		_token: CallToken,
	) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "book a meeting";
			let NewAppointment {
				slot, guest, note, ..
			} = appointment;
			let BookFor::New { name, email, phone } = guest else {
				bevybail!("a known guest is refused before this");
			};
			// 1. what the event type wants of an invitee
			let kind = this.event_type(action, &slot.service).await?;
			let mut body = json!({
				"event_type": kind.uri.0,
				"start_time": slot.reference,
				"invitee": {
					"name": name,
					"email": email,
					"timezone": slot.span.start.zone.as_str(),
				},
			});
			let phone = phone.as_deref();
			if let Some(phone) = phone {
				body["invitee"]["text_reminder_number"] = json!(phone);
			}
			if let Some(location) = kind.location(action, phone)? {
				body["location"] = location;
			}
			let answers = kind.answers(action, &note, phone)?;
			if !answers.is_empty() {
				body["questions_and_answers"] = json!(answers);
			}
			// 2. booked, the event type being there and so only its time not
			// found: `https://developer.calendly.com/docs/scheduling-api/schedule-events-with-ai-agents`
			let request = Request::post("invitees").with_json_body(&body)?;
			let resend = Resend::Once {
				look: "look for the guest among the meetings, by \
				       `bookings/list` of that day",
			};
			let invitee = match this.api.send(action, request, resend).await {
				Ok(reply) => {
					reply.json::<WireResource<WireInvitee>>()?.resource
				}
				Err(err)
					if Self::refusal(&err).is_some_and(|refusal| {
						refusal.kind == ApiFailureKind::NotFound
					}) =>
				{
					return Err(BookingError::Taken.into());
				}
				Err(err) => return Err(err),
			};
			// 3. who of a team it fell to, which failing to read undoes nothing
			let with = match slot.with.is_empty() {
				false => slot.with,
				true => this.hosts(&invitee).await.unwrap_or_else(|err| {
					warn!("booked, and with whom would not be read: {err}");
					default()
				}),
			};
			Booking {
				id: invitee.id()?,
				status: invitee.status(None),
				reserved: Reserved::Appointment {
					service: slot.service,
					span: slot.span,
					with,
				},
				guest: invitee.guest(),
				channel: None,
				total: invitee.total()?,
			}
			.xok()
		})
	}
}

impl CalendlyDesk {
	async fn event_type(
		&self,
		action: &'static str,
		service: &ServiceId,
	) -> Result<WireEventType> {
		let request = Request::get(format!("event_types/{service}"));
		self.read::<WireResource<WireEventType>>(action, request)
			.await?
			.resource
			.xok()
	}

	async fn hosts(
		&self,
		invitee: &WireInvitee,
	) -> Result<Vec<PractitionerId>> {
		let request =
			Request::get(format!("scheduled_events/{}", invitee.event.id()?));
		self.read::<WireResource<WireEvent>>("get the meeting", request)
			.await?
			.resource
			.hosts()
	}
}

impl WireEventType {
	fn open_slot(
		&self,
		service: &ServiceId,
		time: WireTime,
		zone: &TimeZoneId,
	) -> Result<OpenSlot> {
		let start = WireEvent::time(&time.start_time)?;
		let end = start + self.duration();
		OpenSlot {
			service: service.clone(),
			span: TimeSpan::new(
				ZonedTime::new(start, zone.clone()),
				ZonedTime::new(end, zone.clone()),
			)?,
			with: self.host()?.into_iter().collect(),
			places_left: time.invitees_remaining as u32,
			reference: time.start_time,
		}
		.xok()
	}

	/// Where it is to be held: the first of the host's places that needs
	/// nothing of the invitee but a phone number, `None` where Calendly takes
	/// none.
	fn location(
		&self,
		action: &'static str,
		phone: Option<&str>,
	) -> Result<Option<Json>> {
		let places = self.locations.as_deref().unwrap_or_default();
		if places.is_empty()
			|| self.pooling_type.as_deref() == Some("round_robin")
		{
			return None.xok();
		}
		places
			.iter()
			.find_map(|place| {
				let kind = place.kind.as_deref()?;
				match kind {
					"ask_invitee" => None,
					"outbound_call" => phone.map(
						|phone| json!({ "kind": kind, "location": phone }),
					),
					"physical" | "custom" => place.location.as_ref().map(
						|place| json!({ "kind": kind, "location": place }),
					),
					_ => Some(json!({ "kind": kind })),
				}
			})
			.map(Some)
			.ok_or_else(|| {
				CalendlyDesk::failure(
					action,
					ApiFailureKind::Invalid,
					"it is held where the invitee says, or by calling them: \
					 give a phone number, or book it at its own page",
				)
			})
	}

	/// The `note` and `phone` as answers to what the event type asks, refused
	/// where either would be dropped or a question it needs left open.
	fn answers(
		&self,
		action: &'static str,
		note: &str,
		phone: Option<&str>,
	) -> Result<Vec<Json>> {
		let asked = self
			.custom_questions
			.iter()
			.filter(|question| question.enabled)
			.collect::<Vec<_>>();
		// 1. the question a note answers: one that needs it, else the widest
		let of_kind = |kind: &str| {
			asked.iter().find(|question| question.kind == kind).copied()
		};
		let noted = asked
			.iter()
			.find(|question| {
				question.required
					&& matches!(question.kind.as_str(), "text" | "string")
			})
			.copied()
			.or_else(|| of_kind("text"))
			.or_else(|| of_kind("string"));
		if !note.is_empty() && noted.is_none() {
			return Err(Unsupported {
				product: Calendly::ID,
				ability: "note".into(),
				tried: "a note answers a question of the event type's, and \
				        this one asks none in words",
			}
			.into());
		}
		// 2. each with its answer
		let mut answers = Vec::new();
		let mut open = Vec::new();
		for question in asked {
			let answer = match question.kind.as_str() {
				_ if noted.is_some_and(|noted| {
					noted.position == question.position
				}) =>
				{
					Some(note).filter(|note| !note.is_empty())
				}
				"phone_number" => phone,
				_ => None,
			};
			match answer {
				Some(answer) => answers.push(json!({
					"question": question.name,
					"answer": answer,
					"position": question.position,
				})),
				None if question.required => {
					open.push(format!("`{}`", question.name));
				}
				None => {}
			}
		}
		match open.is_empty() {
			true => answers.xok(),
			false => Err(CalendlyDesk::failure(
				action,
				ApiFailureKind::Invalid,
				format!(
					"it asks what this booking does not answer: {}. The note \
					 answers a question in words, the guest's phone one for a \
					 number, and no other is answered from here",
					open.join(", ")
				),
			)),
		}
	}
}
