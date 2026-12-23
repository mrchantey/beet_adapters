//! The reservations of a [`CloudbedsProperty`].
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl BookingProvider for CloudbedsProperty {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::KnownGuests => Some(
				"`postReservation` takes a guest's name and address and never \
				 the id of one",
			),
			BookingAbility::RefuseClashes => Some(
				"nothing documented refuses a reservation of nights already \
				 taken",
			),
			BookingAbility::Keyed => Some("no write takes an idempotency key"),
			_ => None,
		}
	}

	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			let (first, last) = days.to_days()?;
			let request = Request::get("getReservations")
				.with_param("propertyID", &this.property_id().await?)
				.with_param("checkInFrom", &first.to_string())
				.with_param("checkInTo", &last.to_string())
				.with_param("includeAllRooms", "true")
				.with_param("includeGuestsDetails", "true");
			let (request, number) =
				WireList::<WireReservation>::page(request, page.as_ref())?;
			this.read::<WireList<WireReservation>>("list reservations", request)
				.await?
				.paged(number, |held| held.read(None).map(Some))
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find("get reservation", &booking).await? {
				Some(held) => {
					held.read(this.currency().await?.xsome())?.xsome()
				}
				None => None,
			}
			.xok()
		})
	}

	fn answer(
		&self,
		booking: BookingId,
		answer: RequestAnswer,
	) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "answer reservation";
			let status = match answer {
				RequestAnswer::Accept => WireReservation::CONFIRMED,
				RequestAnswer::Decline => WireReservation::CANCELED,
			};
			let held = this.held(action, &booking).await?;
			// what it was answered before is answered again
			if held.status == status {
				return held.read(this.currency().await?.xsome());
			}
			if held.status != WireReservation::REQUESTED {
				return Err(Self::failure(
					action,
					ApiFailureKind::Conflict,
					format!("it is `{}`, and waits for no answer", held.status),
				));
			}
			if let (RequestAnswer::Decline, Some(channel)) =
				(answer, held.channel())
			{
				return Err(BookingError::MadeElsewhere { channel }.into());
			}
			this.change(action, &booking, vec![(
				"status".into(),
				status.into(),
			)])
			.await
		})
	}

	/// Every room moves together, each priced anew at the rate it was booked
	/// at, which unnamed would become its type's base rate.
	fn reschedule(&self, booking: BookingId, to: EventSpan) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "reschedule reservation";
			let refused = |message: &str| {
				Self::failure(action, ApiFailureKind::Invalid, message)
			};
			let EventSpan::Days(nights) = to else {
				return Err(refused("a stay is moved to nights, not times"));
			};
			let (first, last) = nights.to_days()?;
			// 1. what may be moved here
			let held = this.held(action, &booking).await?;
			if let Some(channel) = held.channel() {
				return Err(BookingError::MadeElsewhere { channel }.into());
			}
			if held.status == WireReservation::CANCELED {
				return Err(Self::failure(
					action,
					ApiFailureKind::Conflict,
					"it is canceled",
				));
			}
			let rooms = held.rooms();
			let Some(room) = rooms.first() else {
				return Err(refused("it holds no room"));
			};
			let together = room.nights()?;
			for room in &rooms {
				if room.nights()? != together {
					return Err(refused(
						"its rooms are not all for the same nights, so each \
						 is moved in Cloudbeds",
					));
				}
			}
			// 2. each room whole, since one is sent so or not at all
			let rates = this.room_rates(action, &booking).await?;
			let mut fields = Vec::new();
			for (index, room) in rooms.iter().enumerate() {
				let Some(rate) = rates.get(&room.sub_reservation_id) else {
					return Err(refused(
						"Cloudbeds names no rate for a room of it, and moved \
						 so it would be priced at the base rate",
					));
				};
				for (name, value) in [
					("subReservationID", room.sub_reservation_id.0.clone()),
					("roomTypeID", room.room_type_id.0.clone()),
					("checkinDate", first.to_string().into()),
					("checkoutDate", last.add_days(1).to_string().into()),
					("adults", room.adults.0.clone()),
					("children", room.children.0.clone()),
					("rateID", rate.0.clone()),
				] {
					fields.push((
						format!("rooms[{index}][{name}]"),
						value.to_string(),
					));
				}
			}
			this.change(action, &booking, fields).await
		})
	}

	/// The reason is kept as a note, there being no field for one.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel reservation";
			let held = this.held(action, &booking).await?;
			if held.status == WireReservation::CANCELED {
				return OK;
			}
			if let Some(channel) = held.channel() {
				return Err(BookingError::MadeElsewhere { channel }.into());
			}
			// 1. the reason, so that a refused one leaves nothing half done
			if !cancellation.reason.is_empty() {
				let fields = vec![
					("reservationID".into(), booking.to_string()),
					(
						"reservationNote".into(),
						format!("Canceling: {}", cancellation.reason),
					),
				];
				// written twice, it is only read twice
				this.write::<WireDone>(
					"note why a reservation is canceled",
					Request::post("postReservationNote"),
					fields,
					Resend::Safe,
				)
				.await?;
			}
			// 2. canceled, writing to nobody unless told to
			let mut fields =
				vec![("status".into(), WireReservation::CANCELED.into())];
			if let Some(notice) = cancellation.notice {
				let is_told = notice == Notice::Send;
				fields.push((
					"sendStatusChangeEmail".into(),
					is_told.to_string(),
				));
			}
			this.change(action, &booking, fields).await?;
			OK
		})
	}
}

impl CloudbedsProperty {
	/// `None` where there is none.
	async fn find(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<Option<WireReservation>> {
		let request = Request::get("getReservation")
			.with_param("propertyID", &self.property_id().await?)
			.with_param("reservationID", booking.as_str());
		match self.read::<WireOne<WireReservation>>(action, request).await {
			Ok(answer) => answer.data.xok(),
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The rate each room is booked at, by its sub reservation, which
	/// `getReservation` does not tell.
	async fn room_rates(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<HashMap<WireText, WireText>> {
		let request = Request::get("getReservationsWithRateDetails")
			.with_param("propertyID", &self.property_id().await?)
			.with_param("reservationID", booking.as_str());
		self.read::<WireList<WireChangedReservation>>(action, request)
			.await?
			.data
			.into_iter()
			.filter(|held| held.reservation_id.0 == booking.as_str())
			.flat_map(|held| held.rooms)
			.filter_map(|room| Some((room.sub_reservation_id, room.rate_id?)))
			.filter(|(_, rate)| !rate.0.is_empty())
			.collect::<HashMap<_, _>>()
			.xok()
	}

	/// The reservation an act is of, an error where there is none.
	async fn held(
		&self,
		action: &'static str,
		booking: &BookingId,
	) -> Result<WireReservation> {
		self.find(action, booking).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no reservation `{booking}`"),
			)
		})
	}

	/// Write `fields` over a reservation, each of them what it is to be, so
	/// the same twice is the same once.
	async fn change(
		&self,
		action: &'static str,
		booking: &BookingId,
		mut fields: Vec<(String, String)>,
	) -> Result<Booking> {
		// asked for first, after which only the write can fail
		let currency = self.currency().await?;
		fields.push(("reservationID".into(), booking.to_string()));
		let answer = self
			.write::<WireOne<WireReservation>>(
				action,
				Request::put("putReservation"),
				fields,
				Resend::Safe,
			)
			.await?;
		match answer.data {
			Some(held) => held,
			None => self.held(action, booking).await?,
		}
		.read(currency.xsome())
	}
}
