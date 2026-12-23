//! What Cliniko answers, by
//! [its schema](https://docs.api.cliniko.com/_bundle/openapi.yaml), only the
//! fields read here.
//!
//! A patient's record and an appointment's hold what a practice knows of
//! somebody's health. None of it is named here, so none is parsed.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Another record, named by its address, ie
/// `https://api.au1.cliniko.com/v1/patients/1`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRef {
	links: WireLinks,
}

#[derive(Debug, Clone, Deserialize)]
struct WireLinks {
	#[serde(rename = "self")]
	this: SmolStr,
}

impl WireLinks {
	/// The last segments of the address, the id and what it is an id of.
	fn split(&self) -> Option<(&str, &str)> {
		let (rest, id) = self.this.rsplit_once('/')?;
		let kind = rest.rsplit('/').next()?;
		let is_id =
			!id.is_empty() && id.chars().all(|char| char.is_ascii_digit());
		is_id.then_some((kind, id))
	}
}

impl WireRef {
	pub fn id(&self) -> Result<&str> {
		self.links
			.split()
			.map(|(_, id)| id)
			.ok_or_else(|| bevyhow!("`{}` names no record", self.links.this))
	}
}

/// Whose key it is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireUser {
	pub id: SmolStr,
	first_name: SmolStr,
	last_name: SmolStr,
	/// `null` for one Cliniko knows no such name of.
	#[serde(default)]
	time_zone_identifier: Option<SmolStr>,
}

impl WireUser {
	pub fn name(&self) -> SmolStr {
		format!("{} {}", self.first_name, self.last_name)
			.trim()
			.into()
	}
}

/// A clinic of the practice.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBusiness {
	pub id: SmolStr,
	#[serde(default)]
	time_zone_identifier: Option<SmolStr>,
	#[serde(default)]
	pub archived_at: Option<SmolStr>,
}

/// The time zone of each clinic, and of whoever is asking, which stands in for
/// a clinic that names none.
#[derive(Debug, Clone)]
pub(crate) struct Places {
	pub user: TimeZoneId,
	pub businesses: Vec<(WireBusiness, TimeZoneId)>,
}

impl Places {
	pub fn new(user: WireUser, businesses: Vec<WireBusiness>) -> Result<Self> {
		let user = match &user.time_zone_identifier {
			Some(zone) => TimeZoneId::parse(zone)?,
			None => TimeZoneId::parse("UTC")?,
		};
		Self {
			businesses: businesses
				.into_iter()
				.map(|business| {
					let zone = match &business.time_zone_identifier {
						Some(zone) => TimeZoneId::parse(zone)?,
						None => user.clone(),
					};
					(business, zone).xok()
				})
				.collect::<Result<_>>()?,
			user,
		}
		.xok()
	}

	pub fn zone(&self, business: &str) -> &TimeZoneId {
		self.businesses
			.iter()
			.find(|(held, _)| held.id == business)
			.map(|(_, zone)| zone)
			.unwrap_or(&self.user)
	}

	/// The first moment of `days` anywhere, and the first after them.
	pub fn range(&self, days: DateRange) -> Result<(Timestamp, Timestamp)> {
		let (first, last) = days.to_days()?;
		let mut range = Self::range_in(first, last, &self.user)?;
		for (_, zone) in &self.businesses {
			let (since, until) = Self::range_in(first, last, zone)?;
			range = (range.0.min(since), range.1.max(until));
		}
		range.xok()
	}

	fn range_in(
		first: Date,
		last: Date,
		zone: &TimeZoneId,
	) -> Result<(Timestamp, Timestamp)> {
		(
			ZonedTime::start_of_day(first, zone.clone())?.at,
			ZonedTime::start_of_day(last.add_days(1), zone.clone())?.at,
		)
			.xok()
	}

	/// Whether it is one of `days` by the clock of `business` at `time`.
	pub fn is_within(
		&self,
		business: &str,
		time: Timestamp,
		days: DateRange,
	) -> Result<bool> {
		let (first, last) = days.to_days()?;
		let (since, until) = Self::range_in(first, last, self.zone(business))?;
		(since..until).contains(&time).xok()
	}
}

/// What fills a time: one patient's appointment, a class, or a block nobody can
/// book.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBooking {
	pub id: SmolStr,
	links: WireLinks,
	starts_at: SmolStr,
	ends_at: SmolStr,
	updated_at: SmolStr,
	business: WireRef,
	#[serde(default)]
	practitioner: Option<WireRef>,
	#[serde(default)]
	appointment_type: Option<WireRef>,
	/// Whom an appointment is with, a class having many.
	#[serde(default)]
	pub patient: Option<WireRef>,
	#[serde(default)]
	pub max_attendees: Option<i64>,
	#[serde(default)]
	cancelled_at: Option<SmolStr>,
	#[serde(default)]
	archived_at: Option<SmolStr>,
	#[serde(default)]
	deleted_at: Option<SmolStr>,
	#[serde(default)]
	did_not_arrive: Option<bool>,
	#[serde(default)]
	patient_arrived: Option<bool>,
}

/// What a [`WireBooking`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WireKind {
	/// Held for one patient.
	Individual,
	/// Held for each of its attendees.
	Group,
	/// Nobody's.
	Block,
}

impl WireBooking {
	pub fn kind(&self) -> WireKind {
		match self.links.split() {
			Some(("individual_appointments", _)) => WireKind::Individual,
			Some(("group_appointments", _)) => WireKind::Group,
			_ => WireKind::Block,
		}
	}

	pub fn start(&self) -> Result<Timestamp> { Self::time(&self.starts_at) }

	pub fn updated(&self) -> Result<Timestamp> { Self::time(&self.updated_at) }

	/// Taken off the calendar, which is not to be canceled.
	pub fn is_removed(&self) -> bool {
		self.archived_at.is_some() || self.deleted_at.is_some()
	}

	pub fn business(&self) -> Result<&str> { self.business.id() }

	pub fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no time of Cliniko's"))
	}

	/// A time as Cliniko writes one, to the second before it.
	pub fn text(time: Timestamp) -> String {
		format!("{}Z", &time.format_iso8601()[..19])
	}

	/// Where it stands, for one patient's place at it.
	fn status(&self, attendee: Option<&WireAttendee>) -> Result<BookingStatus> {
		let is_over = Self::time(&self.ends_at)? <= Timestamp::now();
		let (is_off, has_come) = match attendee {
			Some(attendee) => {
				// `false` may be how everybody begins
				let has_come = attendee.arrived.filter(|come| *come || is_over);
				(attendee.cancelled_at.is_some(), has_come)
			}
			None => {
				let has_come = match self.did_not_arrive {
					Some(true) => Some(false),
					_ => self.patient_arrived.filter(|come| *come),
				};
				(self.cancelled_at.is_some(), has_come)
			}
		};
		match has_come {
			_ if is_off => BookingStatus::Canceled,
			None => BookingStatus::Confirmed,
			Some(false) => BookingStatus::NoShow,
			Some(true) if is_over => BookingStatus::Finished,
			Some(true) => BookingStatus::Started,
		}
		.xok()
	}

	/// The place of `patient` at it, theirs being `attendee`'s at a class.
	pub fn read(
		&self,
		attendee: Option<&WireAttendee>,
		patient: Option<&WirePatient>,
		places: &Places,
	) -> Result<Booking> {
		let zone = places.zone(self.business()?);
		let service = self.appointment_type.as_ref().ok_or_else(|| {
			bevyhow!("the booking `{}` names no appointment type", self.id)
		})?;
		Booking {
			id: WireAttendee::booking_id(self, attendee)?,
			status: self.status(attendee)?,
			reserved: Reserved::Appointment {
				service: ServiceId::parse(service.id()?)?,
				span: TimeSpan::new(
					ZonedTime::new(self.start()?, zone.clone()),
					ZonedTime::new(Self::time(&self.ends_at)?, zone.clone()),
				)?,
				with: self
					.practitioner
					.iter()
					.map(|person| PractitionerId::parse(person.id()?))
					.collect::<Result<_>>()?,
			},
			guest: match patient {
				Some(patient) => patient.guest()?,
				None => default(),
			},
			channel: None,
			total: None,
		}
		.xok()
	}
}

/// One patient's place at a [`WireBooking`].
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAttendee {
	pub id: SmolStr,
	pub booking: WireRef,
	pub patient: WireRef,
	updated_at: SmolStr,
	#[serde(default)]
	arrived: Option<bool>,
	#[serde(default)]
	cancelled_at: Option<SmolStr>,
	#[serde(default)]
	archived_at: Option<SmolStr>,
	#[serde(default)]
	deleted_at: Option<SmolStr>,
}

impl WireAttendee {
	/// Between the two parts of the [`BookingId`] of a place at a class.
	const BETWEEN: char = ':';

	/// The appointment's own id, or the class's and the place's, since the
	/// second says nothing of when.
	pub fn booking_id(
		booking: &WireBooking,
		attendee: Option<&Self>,
	) -> Result<BookingId> {
		match attendee {
			Some(attendee) => BookingId::parse(&format!(
				"{}{}{}",
				booking.id,
				Self::BETWEEN,
				attendee.id
			)),
			None => BookingId::parse(&booking.id),
		}
	}

	/// The two parts of a [`booking_id`](Self::booking_id), `None` for one that
	/// is none of Cliniko's.
	pub fn split(booking: &BookingId) -> Option<(&str, Option<&str>)> {
		let is_id = |id: &str| {
			!id.is_empty() && id.chars().all(|char| char.is_ascii_digit())
		};
		let (booking, attendee) =
			match booking.as_str().split_once(Self::BETWEEN) {
				Some((booking, attendee)) => (booking, Some(attendee)),
				None => (booking.as_str(), None),
			};
		(is_id(booking) && attendee.is_none_or(is_id))
			.then_some((booking, attendee))
	}

	pub fn updated(&self) -> Result<Timestamp> {
		WireBooking::time(&self.updated_at)
	}

	/// Whether their place is free again.
	pub fn is_off(&self) -> bool { self.cancelled_at.is_some() }

	pub fn is_removed(&self) -> bool {
		self.archived_at.is_some() || self.deleted_at.is_some()
	}
}

/// Somebody the practice treats, as far as it takes to reach them.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePatient {
	pub id: SmolStr,
	#[serde(default)]
	first_name: SmolStr,
	#[serde(default)]
	last_name: SmolStr,
	#[serde(default)]
	email: Option<SmolStr>,
	#[serde(default)]
	patient_phone_numbers: Option<Vec<WirePhone>>,
}

#[derive(Debug, Clone, Deserialize)]
struct WirePhone {
	number: SmolStr,
}

impl WirePatient {
	pub fn guest(&self) -> Result<Guest> {
		let name = format!("{} {}", self.first_name, self.last_name);
		let is_some = |text: &SmolStr| !text.is_empty();
		Guest {
			contact: Some(ContactId::parse(&self.id)?),
			name: Some(SmolStr::new(name.trim())).filter(is_some),
			email: self.email.clone().filter(is_some),
			phone: self
				.patient_phone_numbers
				.iter()
				.flatten()
				.map(|phone| phone.number.clone())
				.find(is_some),
		}
		.xok()
	}
}

/// A kind of appointment, which is what a patient picks a time of.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireType {
	pub id: SmolStr,
	pub name: SmolStr,
	duration_in_minutes: u64,
	pub max_attendees: i64,
	#[serde(default)]
	show_in_online_bookings: Option<bool>,
	#[serde(default)]
	online_payments_enabled: Option<bool>,
	#[serde(default)]
	online_payments_mode: Option<SmolStr>,
}

impl WireType {
	pub fn duration(&self) -> Duration {
		Duration::from_secs(self.duration_in_minutes * 60)
	}

	/// Whether several come at once.
	pub fn is_class(&self) -> bool { self.max_attendees > 1 }

	/// Whether the practice sells it to anybody, with nothing to pay first.
	pub fn is_for_sale(&self) -> bool {
		let is_paid_first = self.online_payments_enabled == Some(true)
			&& self.online_payments_mode.as_deref() != Some("optional");
		self.show_in_online_bookings == Some(true) && !is_paid_first
	}
}

/// Somebody who gives appointments.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePractitioner {
	pub id: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTime {
	pub appointment_start: SmolStr,
}
