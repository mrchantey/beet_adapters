//! Who a [`ClinikoDesk`] has booked, a booking being one patient's place: an
//! appointment of their own, or theirs at a class.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A booking as it was found, `attendee` being whose place it is at a class.
pub(crate) struct FoundBooking {
	pub booking: WireBooking,
	pub attendee: Option<WireAttendee>,
	pub patient: Option<WirePatient>,
	pub places: Places,
}

impl FoundBooking {
	pub fn read(&self) -> Result<Booking> {
		self.booking.read(
			self.attendee.as_ref(),
			self.patient.as_ref(),
			&self.places,
		)
	}
}

impl BookingProvider for ClinikoDesk {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::Answer => Some(
				"an appointment stands as it is made, and no call accepts or \
				 declines one",
			),
			BookingAbility::ChooseNotice => Some(
				"Cliniko writes to a patient by its own settings and theirs, \
				 and no call takes a choice",
			),
			BookingAbility::RefuseClashes => Some(
				"nothing says it refuses a time already taken, its `conflicts` \
				 being read once an appointment is made",
			),
			BookingAbility::Keyed => Some("no write takes an idempotency key"),
			BookingAbility::CloseNights => Some("it sells no nights"),
			BookingAbility::Reschedule
			| BookingAbility::Cancel
			| BookingAbility::KnownGuests => None,
		}
	}

	/// A page of Cliniko's own, each class on it being a booking for everybody
	/// at it, and a block none.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what starts then, on the clock of any clinic
			let places = this.places().await?;
			let (since, until) = places.range(days)?;
			let listing = Listing::new("bookings")
				.with(format!("starts_at:>={}", WireBooking::text(since)))
				.with(format!("starts_at:<{}", WireBooking::text(until)))
				.with(Listing::CANCELED);
			let found = this
				.page::<WireBooking>("list bookings", &listing, page.as_ref())
				.await?;
			// 2. and on its own
			let mut held = Vec::new();
			for booking in found.items {
				let is_within = places.is_within(
					booking.business()?,
					booking.start()?,
					days,
				)?;
				if is_within && !booking.is_removed() {
					held.push(booking);
				}
			}
			// 3. who has a place at each
			let held = this.places_at(held).await?;
			let patients = this.patients(&held).await?;
			let items = held
				.iter()
				.map(|(booking, attendee)| {
					let patient = Self::patient_of(booking, attendee.as_ref())?;
					let patient = patient.and_then(|id| {
						patients.iter().find(|patient| patient.id == id)
					});
					booking.read(attendee.as_ref(), patient, &places)
				})
				.collect::<Result<Vec<_>>>()?;
			Paged {
				items,
				next: found.next,
			}
			.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			this.find_booking("get booking", &booking)
				.await?
				.map(|found| found.read())
				.transpose()
		})
	}

	/// An appointment alone, since moving a class moves everybody at it.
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
			if found.attendee.is_some() {
				return Err(refuse(
					"it is a place at a class, and moving the class would move \
					 everybody at it: cancel it, and book another",
				));
			}
			if found.read()?.status == BookingStatus::Canceled {
				return Err(refuse("it is canceled: book another"));
			}
			// 2. moved
			let request = Request::patch(format!(
				"individual_appointments/{}",
				found.booking.id
			))
			.with_json_body(&json!({
				"starts_at": WireBooking::text(span.start.at),
				"ends_at": WireBooking::text(span.end.at),
			}))?;
			let look = Resend::Once {
				look: "read the booking, or move it again",
			};
			let booking = this
				.api
				.send(action, request, look)
				.await?
				.json::<WireBooking>()?;
			FoundBooking { booking, ..found }.read()
		})
	}

	/// Their place alone, at a class. Those a repeating appointment is followed
	/// by stand.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		/// Any other reason than Cliniko's own five.
		const OTHER: u32 = 50;
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel booking";
			let is_off = |found: &FoundBooking| {
				(found.read()?.status == BookingStatus::Canceled)
					.xok::<BevyError>()
			};
			let found = this.need_booking(action, &booking).await?;
			if is_off(&found)? {
				return OK;
			}
			let path = match &found.attendee {
				Some(attendee) => format!("attendees/{}/cancel", attendee.id),
				None => {
					let id = &found.booking.id;
					format!("individual_appointments/{id}/cancel")
				}
			};
			let request = Request::patch(path).with_json_body(&json!({
				"cancellation_reason": OTHER,
				"cancellation_note": cancellation.reason,
				"apply_to_repeats": false,
			}))?;
			match this.api.send(action, request, Resend::Safe).await {
				Ok(_) => OK,
				// sent again after a lost reply, and refused as done already
				Err(err)
					if matches!(
						Self::refusal(&err),
						Some(
							ApiFailureKind::NotFound | ApiFailureKind::Invalid
						)
					) =>
				{
					let found = this.find_booking(action, &booking).await?;
					match found.as_ref().map(is_off).transpose()? {
						Some(true) => OK,
						_ => Err(err),
					}
				}
				Err(err) => Err(err),
			}
		})
	}
}

impl ClinikoDesk {
	/// Each of `bookings` with whose place it is, an appointment's own patient
	/// or each at a class, one canceled too. A block is nobody's.
	pub async fn places_at(
		&self,
		bookings: Vec<WireBooking>,
	) -> Result<Vec<(WireBooking, Option<WireAttendee>)>> {
		let classes = bookings
			.iter()
			.filter(|booking| booking.kind() == WireKind::Group)
			.map(|booking| booking.id.clone())
			.collect();
		let attendees = self
			.all_of::<WireAttendee>(
				"list attendees",
				Listing::new("attendees").with(Listing::CANCELED),
				"booking_id",
				classes,
			)
			.await?;
		let mut places = Vec::new();
		for booking in bookings {
			match booking.kind() {
				WireKind::Block => {}
				WireKind::Individual => places.push((booking, None)),
				WireKind::Group => {
					for attendee in &attendees {
						if attendee.booking.id()? == booking.id
							&& !attendee.is_removed()
						{
							places.push((
								booking.clone(),
								Some(attendee.clone()),
							));
						}
					}
				}
			}
		}
		places.xok()
	}

	fn patient_of<'a>(
		booking: &'a WireBooking,
		attendee: Option<&'a WireAttendee>,
	) -> Result<Option<&'a str>> {
		match attendee {
			Some(attendee) => Some(&attendee.patient),
			None => booking.patient.as_ref(),
		}
		.map(WireRef::id)
		.transpose()
	}

	/// Whoever has each of `places`, one put away since too.
	async fn patients(
		&self,
		places: &[(WireBooking, Option<WireAttendee>)],
	) -> Result<Vec<WirePatient>> {
		let mut ids = Vec::new();
		for (booking, attendee) in places {
			let id = Self::patient_of(booking, attendee.as_ref())?;
			ids.extend(id.map(SmolStr::new));
		}
		self.all_of(
			"list patients",
			Listing::new("patients").with(Listing::ARCHIVED),
			"id",
			ids,
		)
		.await
	}

	/// The booking `booking` names, `None` where there is none.
	pub async fn find_booking(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<Option<FoundBooking>> {
		let ask = |path: String| {
			Request::get(path).with_param("q[]", Listing::CANCELED)
		};
		let Some((id, place)) = WireAttendee::split(booking) else {
			return None.xok();
		};
		// 1. what fills the time
		let found =
			self.find::<WireBooking>(action, ask(format!("bookings/{id}")));
		let Some(booking) =
			found.await?.filter(|booking| !booking.is_removed())
		else {
			return None.xok();
		};
		// 2. and whose place it is
		let attendee = match (booking.kind(), place) {
			(WireKind::Individual, None) => None,
			(WireKind::Group, Some(place)) => {
				let path = format!("attendees/{place}");
				let found =
					self.find::<WireAttendee>(action, ask(path)).await?;
				match found {
					Some(attendee)
						if attendee.booking.id()? == booking.id
							&& !attendee.is_removed() =>
					{
						Some(attendee)
					}
					_ => return None.xok(),
				}
			}
			_ => return None.xok(),
		};
		// 3. who and where they are
		let held = [(booking, attendee)];
		let patient = self.patients(&held).await?.pop();
		let [(booking, attendee)] = held;
		FoundBooking {
			booking,
			attendee,
			patient,
			places: self.places().await?,
		}
		.xsome()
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
}
