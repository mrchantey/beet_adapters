//! What a [`ClinikoDesk`] can be booked for, a service being an appointment
//! type.
use crate::bookings::*;
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What a slot is booked by, kept in its [`reference`](OpenSlot::reference).
#[derive(Debug, Clone, PartialEq)]
enum SlotRef {
	/// Somebody's own time, at a clinic.
	Time {
		business: SmolStr,
		practitioner: SmolStr,
	},
	/// A place at a class already on the calendar.
	Class { booking: SmolStr },
}

impl SlotRef {
	fn text(&self) -> SmolStr {
		match self {
			Self::Time {
				business,
				practitioner,
			} => format!("time:{business}:{practitioner}"),
			Self::Class { booking } => format!("class:{booking}"),
		}
		.into()
	}

	fn parse(text: &str) -> Result<Self> {
		let is_id = |id: &str| {
			!id.is_empty() && id.chars().all(|char| char.is_ascii_digit())
		};
		match text.split(':').collect::<Vec<_>>().as_slice() {
			["time", business, practitioner]
				if is_id(business) && is_id(practitioner) =>
			{
				Self::Time {
					business: SmolStr::new(business),
					practitioner: SmolStr::new(practitioner),
				}
			}
			["class", booking] if is_id(booking) => Self::Class {
				booking: SmolStr::new(booking),
			},
			_ => bevybail!(
				"`{text}` is no open time of Cliniko's: send a slot back as \
				 it was answered"
			),
		}
		.xok()
	}
}

impl AppointmentProvider for ClinikoDesk {
	/// Those the practice sells online, being the only ones whose open times
	/// Cliniko answers.
	fn services(&self) -> Reply<Vec<Service>> {
		let this = self.clone();
		Box::pin(async move {
			this.all::<WireType>(
				"list appointment types",
				Listing::new("appointment_types"),
			)
			.await?
			.into_iter()
			.filter(WireType::is_for_sale)
			.map(|kind| {
				Service {
					id: ServiceId::parse(&kind.id)?,
					duration: kind.duration(),
					name: kind.name,
				}
				.xok()
			})
			.collect()
		})
	}

	fn open_slots(
		&self,
		service: ServiceId,
		days: DateRange,
	) -> Reply<Vec<OpenSlot>> {
		let this = self.clone();
		Box::pin(async move {
			let kind = this
				.read::<WireType>(
					"get appointment type",
					Request::get(format!("appointment_types/{service}")),
				)
				.await?;
			let places = this.places().await?;
			let mut slots = match kind.is_class() {
				true => this.class_slots(&service, days, &places).await?,
				false => {
					this.time_slots(&kind, &service, days, &places).await?
				}
			};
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
			let NewAppointment {
				slot, guest, note, ..
			} = appointment;
			// 1. what is read is read before anything is written
			let reference = SlotRef::parse(&slot.reference)?;
			let places = this.places().await?;
			let class = match &reference {
				SlotRef::Time { .. } => None,
				SlotRef::Class { booking } => {
					this.open_class(booking).await?.xsome()
				}
			};
			// 2. whom it is for
			let is_new = matches!(guest, BookFor::New { .. });
			let patient = this.patient(guest).await?;
			// 3. their appointment, or their place at a class
			let booked = match (reference, class) {
				(_, Some(class)) => {
					this.join(class, &patient, &note, places).await
				}
				(
					SlotRef::Time {
						business,
						practitioner,
					},
					_,
				) => {
					this.make(
						&slot,
						&business,
						&practitioner,
						&patient,
						&note,
						places,
					)
					.await
				}
				(SlotRef::Class { .. }, None) => {
					bevybail!("a class is read before it is joined")
				}
			};
			match booked {
				Err(err) if is_new => Err(Self::recorded(err, &patient)),
				booked => booked,
			}
		})
	}
}

impl ClinikoDesk {
	/// The places left at each class of `service`.
	async fn class_slots(
		&self,
		service: &ServiceId,
		days: DateRange,
		places: &Places,
	) -> Result<Vec<OpenSlot>> {
		// 1. each still to come
		let now = Timestamp::now();
		let (since, until) = places.range(days)?;
		let listing = Listing::new("group_appointments")
			.any("appointment_type_id", &[service.as_str().into()])
			.with(format!("starts_at:>={}", WireBooking::text(since.max(now))))
			.with(format!("starts_at:<{}", WireBooking::text(until)));
		let classes = self
			.all::<WireBooking>("list classes", listing)
			.await?
			.into_iter()
			.filter(|class| !class.is_removed())
			.collect::<Vec<_>>();
		// 2. and how many are at it
		let taken = self
			.all_of::<WireAttendee>(
				"list attendees",
				Listing::new("attendees"),
				"booking_id",
				classes.iter().map(|class| class.id.clone()).collect(),
			)
			.await?;
		let mut slots = Vec::new();
		for class in classes {
			let is_within =
				places.is_within(class.business()?, class.start()?, days)?;
			let left = Self::places_left(&class, &taken)?;
			if !is_within || left == 0 || class.start()? <= now {
				continue;
			}
			let Reserved::Appointment {
				service,
				span,
				with,
			} = class.read(None, None, places)?.reserved
			else {
				bevybail!("a class is an appointment");
			};
			slots.push(OpenSlot {
				service,
				span,
				with,
				places_left: left,
				reference: SlotRef::Class { booking: class.id }.text(),
			});
		}
		slots.xok()
	}

	/// How many more `class` holds than those of `attendees` at it.
	fn places_left(
		class: &WireBooking,
		attendees: &[WireAttendee],
	) -> Result<u32> {
		let mut left = class.max_attendees.unwrap_or_default();
		for attendee in attendees {
			let is_at = attendee.booking.id()? == class.id;
			left -= i64::from(is_at && !attendee.is_off());
		}
		(left.max(0) as u32).xok()
	}

	/// The times each practitioner is free for `kind`, at each clinic.
	async fn time_slots(
		&self,
		kind: &WireType,
		service: &ServiceId,
		days: DateRange,
		places: &Places,
	) -> Result<Vec<OpenSlot>> {
		/// How many days Cliniko answers at once.
		const DAYS: i64 = 7;
		const PEOPLE: &str = "list practitioners";
		let action = "list open times";
		let give = self
			.all::<WirePractitioner>(
				PEOPLE,
				Listing::at(
					format!("appointment_types/{service}/practitioners"),
					"practitioners",
				),
			)
			.await?;
		let (first, last) = days.to_days()?;
		let now = Timestamp::now();
		let today =
			|zone: &TimeZoneId| ZonedTime::new(now, zone.clone()).date();
		let mut slots = Vec::new();
		for (business, zone) in &places.businesses {
			if business.archived_at.is_some() {
				continue;
			}
			// 1. who gives it there
			let here = self
				.all::<WirePractitioner>(
					PEOPLE,
					Listing::at(
						format!("businesses/{}/practitioners", business.id),
						"practitioners",
					),
				)
				.await?;
			// 2. nothing says by whose clock a day is, so where two differ a day
			// either side is asked for too, and none already past
			let margin = i64::from(*zone != places.user);
			let open = first
				.add_days(-margin)
				.max(today(zone)?)
				.max(today(&places.user)?);
			let end = last.add_days(margin);
			for person in give
				.iter()
				.filter(|one| here.iter().any(|other| other.id == one.id))
			{
				let path = format!(
					"businesses/{}/practitioners/{}/appointment_types/\
					 {service}/available_times",
					business.id, person.id
				);
				let mut from = open;
				while from <= end {
					// 3. a week at a time
					let to = from.add_days(DAYS - 1).min(end);
					let listing = Listing::at(path.as_str(), "available_times")
						.between(from, to);
					from = to.add_days(1);
					for time in self.all::<WireTime>(action, listing).await? {
						let start = WireBooking::time(&time.appointment_start)?;
						if start <= now
							|| !places.is_within(&business.id, start, days)?
						{
							continue;
						}
						slots.push(OpenSlot {
							service: service.clone(),
							span: TimeSpan::new(
								ZonedTime::new(start, zone.clone()),
								ZonedTime::new(
									start + kind.duration(),
									zone.clone(),
								),
							)?,
							with: vec![PractitionerId::parse(&person.id)?],
							places_left: 1,
							reference: SlotRef::Time {
								business: business.id.clone(),
								practitioner: person.id.clone(),
							}
							.text(),
						});
					}
				}
			}
		}
		slots.xok()
	}

	/// The class `id`, which has a place left.
	async fn open_class(&self, id: &SmolStr) -> Result<WireBooking> {
		let class = self
			.read::<WireBooking>(
				"get class",
				Request::get(format!("group_appointments/{id}")),
			)
			.await?;
		let attendees = self
			.all::<WireAttendee>(
				"list attendees",
				Listing::new("attendees")
					.any("booking_id", core::slice::from_ref(id)),
			)
			.await?;
		match Self::places_left(&class, &attendees)? {
			0 => Err(BookingError::Taken.into()),
			_ => class.xok(),
		}
	}

	/// The record of `guest`, a new one made for somebody new, whoever else
	/// has their name or address.
	async fn patient(&self, guest: BookFor) -> Result<WirePatient> {
		match guest {
			BookFor::Known(contact) => {
				self.read(
					"get patient",
					Request::get(format!("patients/{contact}")),
				)
				.await
			}
			BookFor::New { name, email, phone } => {
				/// The most characters a first name holds.
				const FIRST_MOST: usize = 50;
				// Cliniko keeps the two apart, and says so where it needs both
				let name = name.trim();
				let (first, last) = name
					.rmatch_indices(char::is_whitespace)
					.map(|(space, _)| {
						(name[..space].trim_end(), name[space..].trim_start())
					})
					.find(|(first, _)| first.chars().count() <= FIRST_MOST)
					.unwrap_or((name, ""));
				let mut body = json!({
					"first_name": first,
					"last_name": last,
					"email": email,
				});
				if let Some(phone) = phone {
					body["patient_phone_numbers"] =
						json!([{ "number": phone, "phone_type": "Mobile" }]);
				}
				let look = Resend::Once {
					look: "look for them among the patients in Cliniko",
				};
				self.api
					.send(
						"create patient",
						Request::post("patients").with_json_body(&body)?,
						look,
					)
					.await?
					.json()
			}
		}
	}

	async fn make(
		&self,
		slot: &OpenSlot,
		business: &str,
		practitioner: &str,
		patient: &WirePatient,
		note: &str,
		places: Places,
	) -> Result<Booking> {
		let mut body = json!({
			"appointment_type_id": slot.service,
			"business_id": business,
			"practitioner_id": practitioner,
			"patient_id": patient.id,
			"starts_at": WireBooking::text(slot.span.start.at),
			"ends_at": WireBooking::text(slot.span.end.at),
		});
		if !note.is_empty() {
			body["notes"] = json!(note);
		}
		let booking = self
			.api
			.send(
				"book appointment",
				Request::post("individual_appointments")
					.with_json_body(&body)?,
				Self::LOOK,
			)
			.await?
			.json()?;
		FoundBooking {
			booking,
			attendee: None,
			patient: Some(patient.clone()),
			places,
		}
		.read()
	}

	async fn join(
		&self,
		class: WireBooking,
		patient: &WirePatient,
		note: &str,
		places: Places,
	) -> Result<Booking> {
		let mut body = json!({
			"booking_id": class.id,
			"patient_id": patient.id,
		});
		if !note.is_empty() {
			body["notes"] = json!(note);
		}
		let attendee = self
			.api
			.send(
				"book a place",
				Request::post("attendees").with_json_body(&body)?,
				Self::LOOK,
			)
			.await?
			.json()?;
		FoundBooking {
			booking: class,
			attendee: Some(attendee),
			patient: Some(patient.clone()),
			places,
		}
		.read()
	}

	const LOOK: Resend = Resend::Once {
		look: "look for the guest by `bookings/list` of that day",
	};

	/// `err`, and that `patient` has a record made for this which stays.
	fn recorded(err: BevyError, patient: &WirePatient) -> BevyError {
		let Some(refused) = err.downcast_ref::<ApiError>() else {
			return err;
		};
		let mut refused = refused.clone();
		refused.failure.message.push_str(&format!(
			". A patient record was made for them, so to try again book for \
			 the known contact `{}`",
			patient.id
		));
		refused.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A path is made of it, so only what was answered is taken back.
	#[beet::test]
	fn takes_back_its_own_slots() {
		for slot in [
			SlotRef::Time {
				business: "12".into(),
				practitioner: "3".into(),
			},
			SlotRef::Class {
				booking: "45".into(),
			},
		] {
			SlotRef::parse(&slot.text()).unwrap().xpect_eq(slot);
		}
		for text in ["", "time:1", "time:1:../users", "class:", "class:1:2"] {
			SlotRef::parse(text).xpect_err();
		}
	}
}
