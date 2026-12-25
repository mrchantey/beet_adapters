//! 18. Appointments: selling a time with somebody.
//!
//! The booking, its guest and its errors are [`Bookings`]' own.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

pub trait AppointmentProvider: BookingProvider {
	/// Those needing payment first left out.
	fn services(&self) -> Reply<Vec<Service>>;
	/// However few days the product answers at once.
	fn open_slots(
		&self,
		service: ServiceId,
		days: DateRange,
	) -> Reply<Vec<OpenSlot>>;
	fn book(
		&self,
		appointment: NewAppointment,
		token: CallToken,
	) -> Reply<Booking>;
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Service {
	pub id: ServiceId,
	pub name: SmolStr,
	pub duration: Duration,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct OpenSlot {
	pub service: ServiceId,
	pub span: TimeSpan,
	pub with: Vec<PractitionerId>,
	/// 1 for a private appointment.
	pub places_left: u32,
	/// What the product needs to book it, good for minutes.
	pub reference: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct NewAppointment {
	pub slot: OpenSlot,
	pub guest: BookFor,
	pub note: String,
	pub notice: Option<Notice>,
}

contract_handle! {
	/// The appointments a business sells.
	pub struct Appointments(AppointmentProvider, BookingAbility);
	fn services() -> Vec<Service>;
	fn open_slots(service: ServiceId, days: DateRange) -> Vec<OpenSlot>;
}

impl Appointments {
	/// Book, then read the day back for clashes.
	pub async fn book(
		&self,
		appointment: NewAppointment,
		token: CallToken,
	) -> Result<Booked> {
		if let BookFor::Known(_) = &appointment.guest {
			self.require(BookingAbility::KnownGuests)?;
		}
		if appointment.notice.is_some() {
			self.require(BookingAbility::ChooseNotice)?;
		}
		let slot = appointment.slot.clone();
		let provider = self.provider.clone();
		let reader: Arc<dyn BookingProvider> = self.provider.clone();
		let booking = CallReceipts::once(
			self.receipts.as_ref(),
			"appointments/book",
			token,
			appointment.clone(),
			move |token| provider.book(appointment, token),
			|booking: &Booking| vec![booking.id.as_str().into()],
			move |ids| Booking::again(reader, ids),
		)
		.await?;
		// a day either side, the slot's own day being its zone's and not UTC's
		let days = DateRange::days(
			Date::from(slot.span.start.at).add_days(-1),
			Date::from(slot.span.end.at).add_days(1),
		)?;
		let clashes = match Booking::within(self.provider.clone(), days).await {
			Ok(others) => Some(Self::clashes(&booking, &slot, &others)),
			Err(err) => {
				warn!("booked, and the day would not be read back: {err}");
				None
			}
		};
		Booked { booking, clashes }.xok()
	}

	/// The `others` needing a practitioner of `booking` at the same time. Those
	/// sharing a class it joined are none.
	fn clashes(
		booking: &Booking,
		slot: &OpenSlot,
		others: &[Booking],
	) -> Vec<BookingId> {
		others
			.iter()
			.filter(|other| {
				other.id != booking.id && other.status.holds_space()
			})
			.filter(|other| {
				let Reserved::Appointment {
					service,
					span,
					with,
				} = &other.reserved
				else {
					return false;
				};
				let overlaps = span.start.at < slot.span.end.at
					&& slot.span.start.at < span.end.at;
				let same_class = slot.places_left > 1
					&& *service == slot.service
					&& *span == slot.span;
				// nobody named on either side is anybody
				let same_person = with.is_empty()
					|| slot.with.is_empty()
					|| with.iter().any(|person| slot.with.contains(person));
				overlaps && same_person && !same_class
			})
			.map(|other| other.id.clone())
			.collect()
	}
}

// ---- verbs ----

impl Contract for Appointments {
	const PREFIX: &'static str = "appointments";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<AppointmentsServices>("appointments/services"),
			Verb::read::<AppointmentsSlots>("appointments/slots"),
			Verb::shared::<AppointmentsBook>("appointments/book")
				.shows(describe_appointment),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// What can be booked without paying first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AppointmentsServices(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let services = Appointments::of(&cx.caller).await?.services().await?;
	MediaBytes::serialize(MediaType::Json, &services)
}

/// The times a service is open for.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AppointmentsSlots(
	/// The service's id.
	#[param(path)]
	service: SmolStr,
	/// The first and last day, ie `2026-12-24/2026-12-31`.
	#[param]
	days: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let slots = Appointments::of(&cx.caller)
		.await?
		.open_slots(ServiceId::parse(&service)?, DateRange::parse(&days)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &slots)
}

/// What [`AppointmentsBook`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppointmentsBookInput {
	/// Its slot as `appointments/slots` answered it.
	pub appointment: NewAppointment,
	/// Names this act, so asking again books once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Book an appointment, and name any other it overlaps.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AppointmentsBook(
	cx: ActionContext<AppointmentsBookInput>,
) -> Result<MediaBytes> {
	let appointments = Appointments::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let booked = appointments.book(cx.input.appointment, token).await?;
	MediaBytes::serialize(MediaType::Json, &booked)
}

/// The service a call would book by name, when and for whom, for whoever is
/// asked to consent to it.
async fn describe_appointment(cx: ActionContext<Request>) -> Result<String> {
	let AppointmentsBookInput { appointment, .. } =
		cx.input.body.into_json().await?;
	let NewAppointment { slot, guest, .. } = appointment;
	let service = Appointments::of(&cx.caller)
		.await?
		.services()
		.await?
		.into_iter()
		.find(|service| service.id == slot.service)
		.ok_or_else(|| bevyhow!("there is no service `{}`", slot.service))?;
	format!(
		"`{}`, {}, for {}",
		service.name,
		EventSpan::Times(slot.span).line()?,
		guest.line()
	)
	.xok()
}

#[cfg(test)]
mod test {
	use super::*;

	/// From `since` to `until` o'clock on an invented day.
	fn span(since: i64, until: i64) -> TimeSpan {
		let at = |hour: i64| ZonedTime {
			at: Timestamp::from_secs(1_800_000_000 + hour * 3600),
			zone: TimeZoneId::parse("Australia/Sydney").unwrap(),
		};
		TimeSpan {
			start: at(since),
			end: at(until),
		}
	}

	fn booking(id: &str, since: i64, until: i64, with: &str) -> Booking {
		Booking {
			id: BookingId::parse(id).unwrap(),
			status: BookingStatus::Confirmed,
			reserved: Reserved::Appointment {
				service: ServiceId::parse("checkup").unwrap(),
				span: span(since, until),
				with: vec![PractitionerId::parse(with).unwrap()],
			},
			guest: default(),
			channel: None,
			total: None,
		}
	}

	fn slot(places_left: u32) -> OpenSlot {
		OpenSlot {
			service: ServiceId::parse("checkup").unwrap(),
			span: span(9, 10),
			with: vec![PractitionerId::parse("ada").unwrap()],
			places_left,
			reference: "slot".into(),
		}
	}

	/// The same person at the same time, never another's, a neighboring hour or
	/// a canceled one.
	#[beet::test]
	fn finds_clashes() {
		let made = booking("made", 9, 10, "ada");
		let others = [
			made.clone(),
			booking("same", 9, 10, "ada"),
			booking("next", 10, 11, "ada"),
			booking("other", 9, 10, "grace"),
			Booking {
				status: BookingStatus::Canceled,
				..booking("off", 9, 10, "ada")
			},
		];
		Appointments::clashes(&made, &slot(1), &others)
			.xpect_eq(vec![BookingId::parse("same").unwrap()]);
		// a class is shared by those in it
		Appointments::clashes(&made, &slot(5), &others).xpect_empty();
	}
}
