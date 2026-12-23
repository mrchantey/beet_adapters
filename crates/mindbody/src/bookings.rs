//! Who a [`MindbodyDesk`] has booked, a booking being one client's place: an
//! appointment of their own, or theirs at a class.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A booking as it was found, `visit` being whose place it is at a class.
pub(crate) enum FoundBooking {
	Appointment(WireAppointment),
	Class { class: WireClass, visit: WireVisit },
}

/// Which of the two listings a page is of, and how far into it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ListPage {
	Appointments(usize),
	Classes(usize),
}

impl ListPage {
	fn read(page: Option<&PageCursor>) -> Result<Self> {
		let Some(page) = page else {
			return Self::Appointments(0).xok();
		};
		match page.as_str().split_once('-') {
			Some(("appointments", offset)) => {
				Self::Appointments(offset.parse()?)
			}
			Some(("classes", offset)) => Self::Classes(offset.parse()?),
			_ => bevybail!("`{}` is no page of bookings", page.as_str()),
		}
		.xok()
	}

	fn write(self) -> PageCursor {
		PageCursor::new(match self {
			Self::Appointments(offset) => format!("appointments-{offset}"),
			Self::Classes(offset) => format!("classes-{offset}"),
		})
	}
}

impl BookingProvider for MindbodyDesk {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::RefuseClashes => Some(
				"nothing says it refuses staff a time already taken, and some \
				 are allowed two at once",
			),
			BookingAbility::Keyed => Some(
				"it drops an identical booking sent in quick succession, and \
				 takes no key",
			),
			BookingAbility::CloseNights => Some("it sells no nights"),
			BookingAbility::Answer
			| BookingAbility::Reschedule
			| BookingAbility::Cancel
			| BookingAbility::ChooseNotice
			| BookingAbility::KnownGuests => None,
		}
	}

	/// Appointments, then the classes, who is at each asked for by itself and
	/// so fewer to a page.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		/// How many classes a page is of.
		const CLASSES: usize = 20;
		let this = self.clone();
		Box::pin(async move {
			let page = ListPage::read(page.as_ref())?;
			let zone = this.zone().await?;
			let (first, last) = days.to_days()?;
			// 1. what starts then
			let (held, next) = match page {
				ListPage::Appointments(offset) => {
					let (found, next) = this
						.page::<WireAppointment>(
							"list appointments",
							Self::appointments_between(first, last),
							offset,
							Self::MOST,
						)
						.await?;
					let next = next.map(ListPage::Appointments);
					let held = found.into_iter().map(FoundBooking::Appointment);
					(
						held.collect::<Vec<_>>(),
						Some(next.unwrap_or(ListPage::Classes(0))),
					)
				}
				ListPage::Classes(offset) => {
					let (found, next) = this
						.page::<WireClass>(
							"list classes",
							Self::classes_between(first, last),
							offset,
							CLASSES,
						)
						.await?;
					let held = this.places_at(found).await?;
					(held, next.map(ListPage::Classes))
				}
			};
			// 2. that is on one of the days, a list being by whole ones
			let mut within = Vec::new();
			for found in held {
				let day = found.start(&zone)?.date()?;
				if !found.is_waiting() && (first..=last).contains(&day) {
					within.push(found);
				}
			}
			// 3. and whose it is
			let clients = this.clients(&within).await?;
			Paged {
				items: within
					.iter()
					.map(|found| found.read(&clients, &zone))
					.collect::<Result<_>>()?,
				next: next.map(ListPage::write),
			}
			.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			let Some(found) =
				this.find_booking("get booking", &booking).await?
			else {
				return None.xok();
			};
			let zone = this.zone().await?;
			let found = [found];
			let clients = this.clients(&found).await?;
			found[0].read(&clients, &zone)?.xsome().xok()
		})
	}

	/// A request is an appointment alone, a class taking whoever fits.
	fn answer(
		&self,
		booking: BookingId,
		answer: RequestAnswer,
	) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "answer request";
			let found = this.need_booking(action, &booking).await?;
			let FoundBooking::Appointment(appointment) = &found else {
				return Err(Self::failure(
					action,
					ApiFailureKind::Invalid,
					"a place at a class is no request",
				));
			};
			let is_answered = !matches!(
				appointment.status(),
				BookingStatus::Requested { .. }
			);
			if is_answered {
				return Err(Self::failure(
					action,
					ApiFailureKind::Conflict,
					"it is no request, or is one answered already",
				));
			}
			let execute = match answer {
				RequestAnswer::Accept => "confirm",
				RequestAnswer::Decline => "cancel",
			};
			let change = json!({
				"AppointmentId": appointment.id,
				"Execute": execute,
			});
			this.change(action, found, change).await
		})
	}

	/// An appointment alone, a class being moved with everybody at it.
	fn reschedule(&self, booking: BookingId, to: EventSpan) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "move appointment";
			let refuse = |message: &str| {
				Self::failure(action, ApiFailureKind::Invalid, message)
			};
			// 1. as it stands
			let EventSpan::Times(span) = to else {
				return Err(refuse("an appointment is moved to a time"));
			};
			let found = this.need_booking(action, &booking).await?;
			let FoundBooking::Appointment(appointment) = &found else {
				return Err(refuse(
					"it is a place at a class, and moving the class would move \
					 everybody at it: cancel it, and book another",
				));
			};
			if appointment.status() == BookingStatus::Canceled {
				return Err(refuse("it is canceled: book another"));
			}
			// 2. moved
			let zone = this.zone().await?;
			let change = json!({
				"AppointmentId": appointment.id,
				"StartDateTime": WireTime::write(&span.start, &zone)?,
				"EndDateTime": WireTime::write(&span.end, &zone)?,
			});
			this.change(action, found, change).await
		})
	}

	/// Never as a late one, which may cost the client. Mindbody takes no
	/// reason.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel booking";
			let sends = cancellation.notice == Some(Notice::Send);
			// 1. as it stands
			let found = this.need_booking(action, &booking).await?;
			if found.is_off() {
				return OK;
			}
			let (path, body) = match &found {
				FoundBooking::Appointment(appointment) => (
					"appointment/updateappointment",
					json!({
						"AppointmentId": appointment.id,
						"Execute": "cancel",
						"SendEmail": sends,
					}),
				),
				FoundBooking::Class { class, visit } => (
					"class/removeclientfromclass",
					json!({
						"ClassId": class.id,
						"ClientId": visit.client_id,
						"VisitId": visit.id,
						"LateCancel": false,
						"SendEmail": sends,
					}),
				),
			};
			// 2. off, however often it was sent
			let request = Request::post(path).with_json_body(&body)?;
			let Err(err) = this.api.send(action, request, Resend::Safe).await
			else {
				return OK;
			};
			let is_refused = matches!(
				Self::refusal(&err),
				Some(
					ApiFailureKind::NotFound
						| ApiFailureKind::Invalid
						| ApiFailureKind::Conflict
				)
			);
			let is_done = is_refused
				&& this
					.find_booking(action, &booking)
					.await?
					.is_none_or(|found| found.is_off());
			match is_done {
				true => OK,
				false => Err(err),
			}
		})
	}
}

impl FoundBooking {
	fn is_waiting(&self) -> bool {
		matches!(self, Self::Appointment(held) if held.is_waiting())
	}

	/// Whether its time is free again.
	fn is_off(&self) -> bool {
		match self {
			Self::Appointment(held) => held.status() == BookingStatus::Canceled,
			Self::Class { class, visit } => {
				class.is_off() || visit.late_cancelled == Some(true)
			}
		}
	}

	fn start(&self, zone: &TimeZoneId) -> Result<ZonedTime> {
		let start = match self {
			Self::Appointment(held) => &held.start_date_time,
			Self::Class { class, .. } => &class.start_date_time,
		};
		WireTime::read(start, zone)
	}

	fn client_id(&self) -> Option<&SmolStr> {
		match self {
			Self::Appointment(held) => held.client_id.as_ref(),
			Self::Class { visit, .. } => visit.client_id.as_ref(),
		}
	}

	fn read(
		&self,
		clients: &[WireClient],
		zone: &TimeZoneId,
	) -> Result<Booking> {
		let client = self
			.client_id()
			.and_then(|id| clients.iter().find(|client| client.id == *id));
		match self {
			Self::Appointment(held) => held.read(client, zone),
			Self::Class { class, visit } => visit.read(class, client, zone),
		}
	}
}

impl MindbodyDesk {
	/// What a lost reply leaves to be done.
	pub const LOOK: Resend = Resend::Once {
		look: "look for the client by `bookings/list` of that day",
	};

	/// Every appointment on the days from `first` through `last`.
	pub fn appointments_between(first: Date, last: Date) -> Request {
		Request::get("appointment/staffappointments")
			.with_param("request.startDate", &first.to_string())
			.with_param("request.endDate", &last.to_string())
	}

	/// Every class on the days from `first` through `last`, one canceled too.
	pub fn classes_between(first: Date, last: Date) -> Request {
		Request::get("class/classes")
			.with_param("request.startDateTime", &first.to_string())
			.with_param("request.endDateTime", &last.to_string())
	}

	/// The class `id` with everybody at it, one who left late among them.
	pub async fn class(
		&self,
		action: &'static str,
		id: i64,
	) -> Result<Option<WireClass>> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Visits {
			#[serde(default)]
			class: Option<WireClass>,
		}
		let request = Request::get("class/classvisits")
			.with_param("request.classID", &id.to_string());
		match self.read::<Visits>(action, request).await {
			Ok(found) => found.class.filter(|class| class.id == id).xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Each place at each of `classes`, one left late among them.
	async fn places_at(
		&self,
		classes: Vec<WireClass>,
	) -> Result<Vec<FoundBooking>> {
		let mut places = Vec::new();
		for class in classes {
			let Some(mut class) = self.class("list visits", class.id).await?
			else {
				continue;
			};
			for visit in class.visits.take().unwrap_or_default() {
				places.push(FoundBooking::Class {
					class: class.clone(),
					visit,
				});
			}
		}
		places.xok()
	}

	/// Whoever has each of `found`, one since put away too.
	async fn clients(&self, found: &[FoundBooking]) -> Result<Vec<WireClient>> {
		/// How many may be asked for at once.
		const MOST: usize = 20;
		let mut ids = found
			.iter()
			.filter_map(FoundBooking::client_id)
			.collect::<Vec<_>>();
		ids.sort();
		ids.dedup();
		let mut clients = Vec::new();
		for ids in ids.chunks(MOST) {
			let request = ids.iter().fold(
				Request::get("client/clients")
					.with_param("request.includeInactive", "true"),
				|request, id| request.with_param("request.clientIDs", id),
			);
			clients
				.extend(self.all::<WireClient>("list clients", request).await?);
		}
		clients.xok()
	}

	/// The booking `booking` names, `None` where there is none.
	pub async fn find_booking(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<Option<FoundBooking>> {
		match BookingRef::parse(booking) {
			None => None,
			Some(BookingRef::Appointment(id)) => {
				// the days default to today, and nothing says an id sets them
				// aside
				let ever = Date::from_civil(2000, 1, 1)?;
				let request = Self::appointments_between(
					ever,
					Date::from_civil(2100, 1, 1)?,
				)
				.with_param("request.appointmentIds", &id.to_string());
				let listed = self.all::<WireAppointment>(action, request).await;
				let found = match listed {
					Err(err)
						if Self::refusal(&err)
							== Some(ApiFailureKind::NotFound) =>
					{
						Vec::new()
					}
					listed => listed?,
				};
				found
					.into_iter()
					.find(|held| held.id == id && !held.is_waiting())
					.map(FoundBooking::Appointment)
			}
			Some(BookingRef::Class { class, visit }) => {
				self.class(action, class).await?.and_then(|mut class| {
					let visit = class
						.visits
						.take()
						.unwrap_or_default()
						.into_iter()
						.find(|held| held.id == visit)?;
					FoundBooking::Class { class, visit }.xsome()
				})
			}
		}
		.xok()
	}

	async fn need_booking(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<FoundBooking> {
		self.find_booking(action, booking).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no booking `{booking}`"),
			)
		})
	}

	/// Change the appointment `found`, answering it as it then stands. What
	/// is read is read first, so that a change made is never lost to it.
	async fn change(
		&self,
		action: &'static str,
		found: FoundBooking,
		change: serde_json::Value,
	) -> Result<Booking> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Changed {
			appointment: WireAppointment,
		}
		let zone = self.zone().await?;
		let clients = self.clients(&[found]).await?;
		let request = Request::post("appointment/updateappointment")
			.with_json_body(&change)?;
		let look = Resend::Once {
			look: "read the booking",
		};
		let changed = self
			.api
			.send(action, request, look)
			.await?
			.json::<Changed>()?;
		FoundBooking::Appointment(changed.appointment).read(&clients, &zone)
	}
}
