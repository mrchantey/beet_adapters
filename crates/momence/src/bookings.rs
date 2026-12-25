//! Who a [`MomenceClient`]'s studio has booked, a booking being one member's
//! place: at a class, or in an appointment.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A booking as it was found.
pub(crate) enum FoundBooking {
	Appointment {
		member: i64,
		reservation: WireReservation,
	},
	Place {
		class: WireSession,
		place: WirePlace,
	},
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
			Some(("appointments", page)) => Self::Appointments(page.parse()?),
			Some(("classes", page)) => Self::Classes(page.parse()?),
			_ => bevybail!("`{}` is no page of bookings", page.as_str()),
		}
		.xok()
	}

	fn write(self) -> PageCursor {
		PageCursor::new(match self {
			Self::Appointments(page) => format!("appointments-{page}"),
			Self::Classes(page) => format!("classes-{page}"),
		})
	}
}

impl BookingProvider for MomenceClient {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::Answer => {
				Some("no call of Momence's answers a request")
			}
			BookingAbility::Reschedule => Some(
				"no call moves an appointment, and a place at one class is \
				 none at another: cancel it and add them to that",
			),
			BookingAbility::KnownGuests => Some(
				"a member is added to a class by `momence/add`, and no call \
				 books an appointment",
			),
			BookingAbility::RefuseClashes => {
				Some("no page says that a full class refuses a member")
			}
			BookingAbility::Keyed => Some("it takes no key"),
			BookingAbility::CloseNights => Some("it sells no nights"),
			BookingAbility::Cancel | BookingAbility::ChooseNotice => None,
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
			let (first, last) = days.to_days()?;
			let (items, next) = match ListPage::read(page.as_ref())? {
				ListPage::Appointments(page) => {
					let (found, next) = this
						.page::<WireReservation>(
							"list appointments",
							this.appointments(first, last)?,
							page,
							Self::MOST,
						)
						.await?;
					let mut bookings = Vec::new();
					for mut reservation in found {
						let day = this.day(reservation.starts_at)?;
						if !(first..=last).contains(&day) {
							continue;
						}
						let attendees = core::mem::take(
							&mut reservation.appointment_attendees,
						);
						for attendee in WireAttendee::standing(attendees) {
							let Some(member) = attendee.member_id else {
								continue;
							};
							bookings.push(
								reservation.read(member, &attendee, &this)?,
							);
						}
					}
					let next = next
						.map_or(ListPage::Classes(0), ListPage::Appointments);
					(bookings, Some(next))
				}
				ListPage::Classes(page) => {
					let (found, next) = this
						.page::<WireSession>(
							"list classes",
							this.sessions(first, last)?,
							page,
							CLASSES,
						)
						.await?;
					let mut bookings = Vec::new();
					for class in found {
						let day = this.day(class.starts_at)?;
						if class.is_series() || !(first..=last).contains(&day) {
							continue;
						}
						for place in this.places(class.id).await? {
							bookings.push(place.read(&class, &this)?);
						}
					}
					(bookings, next.map(ListPage::Classes))
				}
			};
			Paged {
				items,
				next: next.map(ListPage::write),
			}
			.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			let found = this.find_booking("get booking", &booking).await?;
			match found {
				Some(FoundBooking::Place { class, place }) => {
					place.read(&class, &this)?.xsome().xok()
				}
				Some(FoundBooking::Appointment {
					member,
					reservation,
				}) => {
					let Some(attendee) = &reservation.member else {
						return None.xok();
					};
					let mut booking =
						reservation.read(member, attendee, &this)?;
					// an appointment names its member and says no more of them
					if let Some(member) = this.find_member(member).await? {
						booking.guest = member.guest()?;
					}
					booking.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	/// A place at a class alone, never as a late one, which may cost the
	/// member. Momence takes no reason, and is told outright to give nothing
	/// back.
	///
	/// A booking of several tickets is refused, no page saying whose the others
	/// are or what becomes of them.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel booking";
			let path = Self::place_path(action, &booking, "", "canceled")?;
			let request = Request::delete(path).with_json_body(&json!({
				"refund": false,
				"disableNotifications":
					cancellation.notice == Some(Notice::Silent),
				"isLateCancellation": false,
			}))?;
			this.settle(action, &booking, request, |class, place| {
				if place.status(class) == BookingStatus::Canceled {
					return true.xok();
				}
				match place.tickets_bought.is_some_and(|count| count > 1) {
					true => Err(BookingError::Shared.into()),
					false => false.xok(),
				}
			})
			.await
		})
	}
}

impl MomenceClient {
	/// Every appointment on the days from `first` through `last`, with
	/// everybody it is or was for
	/// ([Get all appointment reservations](https://api.docs.momence.com/reference/apiv2hostappointmentscontroller_gethostappointmentreservations)).
	pub(crate) fn appointments(
		&self,
		first: Date,
		last: Date,
	) -> Result<Request> {
		let request = Request::get("host/appointments/reservations")
			.with_param("includeCancelled", "true")
			.with_param("includeCancelledAttendees", "true")
			.xmap(|request| Self::sorted(request, "startsAt"));
		self.within(request, first, last)
	}

	/// Every class on the days from `first` through `last`, one canceled too
	/// ([Returns a list of sessions](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsessions)).
	pub(crate) fn sessions(&self, first: Date, last: Date) -> Result<Request> {
		let request = Request::get("host/sessions")
			.with_param("includeCancelled", "true")
			.xmap(|request| Self::sorted(request, "startsAt"));
		self.within(request, first, last)
	}

	/// The class `id`
	/// ([Returns a session detail](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsession)).
	pub(crate) async fn session(&self, id: i64) -> Result<Option<WireSession>> {
		self.find("get class", Request::get(format!("host/sessions/{id}")))
			.await
	}

	/// Each place at the class `id`, one given up too
	/// ([Returns a list of session bookings](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsessionbookings)).
	pub(crate) async fn places(&self, id: i64) -> Result<Vec<WirePlace>> {
		let request = Request::get(format!("host/sessions/{id}/bookings"))
			.with_param("includeCancelled", "true")
			.xmap(|request| Self::sorted(request, "createdAt"));
		self.all("list who is at a class", request).await
	}

	/// ([Get member](https://api.docs.momence.com/reference/apiv2hostmemberscontroller_get))
	pub(crate) async fn find_member(
		&self,
		id: i64,
	) -> Result<Option<WireMember>> {
		self.find("get member", Request::get(format!("host/members/{id}")))
			.await
	}

	/// The booking `booking` names, `None` where there is none. No call reads
	/// one by itself, so it is found among its class's or its member's.
	async fn find_booking(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<Option<FoundBooking>> {
		match BookingRef::parse(booking) {
			None => None.xok(),
			Some(BookingRef::Place { class, booking }) => {
				let Some(class) = self.session(class).await? else {
					return None.xok();
				};
				self.places(class.id)
					.await?
					.into_iter()
					.find(|place| place.id == booking)
					.map(|place| FoundBooking::Place { class, place })
					.xok()
			}
			Some(BookingRef::Appointment {
				member,
				reservation,
			}) => {
				let request =
					Request::get(format!("host/members/{member}/appointments"))
						.with_param("includeCancelled", "true")
						.xmap(|request| Self::sorted(request, "startsAt"));
				let held =
					match self.all::<WireReservation>(action, request).await {
						Err(err)
							if Self::refusal(&err)
								== Some(ApiFailureKind::NotFound) =>
						{
							Vec::new()
						}
						held => held?,
					};
				held.into_iter()
					.find(|held| held.id == reservation)
					.map(|reservation| FoundBooking::Appointment {
						member,
						reservation,
					})
					.xok()
			}
		}
	}

	/// The class `booking` is a place at, and the place.
	pub(crate) async fn need_place(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<(WireSession, WirePlace)> {
		match self.find_booking(action, booking).await? {
			Some(FoundBooking::Place { class, place }) => (class, place).xok(),
			_ => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no place at a class `{booking}`"),
			)),
		}
	}

	/// What the place `booking` names is changed at, `to` being beneath it.
	///
	/// # Errors
	/// Errors for an appointment, which is only read.
	pub(crate) fn place_path(
		action: &'static str,
		booking: &BookingId,
		to: &str,
		done: &str,
	) -> Result<String> {
		match BookingRef::parse(booking) {
			Some(BookingRef::Place { booking, .. }) => {
				format!("host/session-bookings/{booking}{to}").xok()
			}
			Some(BookingRef::Appointment { .. }) => Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!(
					"an appointment is only read by Momence's API: it is \
					 {done} in the dashboard"
				),
			)),
			None => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no booking `{booking}`"),
			)),
		}
	}

	/// Send `request`, after which the place `booking` names `is_done`,
	/// however often it is sent. Nothing is where it is so already, or where
	/// `is_done` errors, refusing the act.
	pub(crate) async fn settle(
		&self,
		action: &'static str,
		booking: &BookingId,
		request: Request,
		is_done: impl Fn(&WireSession, &WirePlace) -> Result<bool>,
	) -> Result {
		// 1. as it stands
		let (class, place) = self.need_place(action, booking).await?;
		if is_done(&class, &place)? {
			return OK;
		}
		// 2. a refusal may be of what an earlier send did, its reply lost
		let Err(err) = self.api.send(action, request, Resend::Safe).await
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
		if is_refused {
			let (class, place) = self.need_place(action, booking).await?;
			if is_done(&class, &place)? {
				return OK;
			}
		}
		Err(err)
	}
}
