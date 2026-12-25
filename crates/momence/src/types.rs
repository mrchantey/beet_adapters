//! What Momence answers, by its
//! [reference](https://api.docs.momence.com/reference), only the fields read
//! here.
//!
//! A member's own fields and what staff wrote of them, a class's link and
//! password, and a declined card are none of them named here, so none is
//! parsed.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A page of any listing.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub pagination: WirePagination,
	pub payload: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePagination {
	pub total_count: usize,
}

/// Something of a studio's named by its id.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNamed {
	pub id: i64,
	#[serde(default)]
	pub name: SmolStr,
}

/// Who teaches.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTeacher {
	pub id: i64,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
}

impl WireTeacher {
	pub fn name(&self) -> Option<SmolStr> {
		full_name(&self.first_name, &self.last_name)
	}

	fn practitioner(&self) -> Result<PractitionerId> {
		PractitionerId::parse(&self.id.to_string())
	}
}

/// Text that says something.
pub(crate) fn said(text: Option<SmolStr>) -> Option<SmolStr> {
	text.filter(|text| !text.trim().is_empty())
}

fn full_name(
	first: &Option<SmolStr>,
	last: &Option<SmolStr>,
) -> Option<SmolStr> {
	let name = [first, last]
		.into_iter()
		.cloned()
		.filter_map(said)
		.collect::<Vec<_>>()
		.join(" ");
	said(Some(name.into()))
}

/// One time a class or an event is held, as it is
/// [listed](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsessions)
/// and as it is
/// [read](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsession).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSession {
	pub id: i64,
	#[serde(default)]
	pub name: SmolStr,
	/// Listed alone.
	#[serde(rename = "type", default)]
	pub kind: Option<SmolStr>,
	#[serde(with = "timestamp_iso8601")]
	pub starts_at: Timestamp,
	#[serde(with = "timestamp_iso8601")]
	pub ends_at: Timestamp,
	#[serde(default)]
	pub capacity: Option<u32>,
	#[serde(default)]
	pub booking_count: Option<u32>,
	/// Read alone, as is the next.
	#[serde(default)]
	pub waitlist_capacity: Option<u32>,
	#[serde(default)]
	pub waitlist_booking_count: Option<u32>,
	#[serde(default)]
	pub teacher: Option<WireTeacher>,
	#[serde(default)]
	pub in_person_location: Option<WireNamed>,
	#[serde(default)]
	pub is_cancelled: bool,
	#[serde(default)]
	pub is_draft: bool,
}

impl WireSession {
	/// Whether it is a whole term or course rather than one time of it, each of
	/// which is listed by itself.
	pub fn is_series(&self) -> bool {
		matches!(self.kind.as_deref(), Some("semester" | "course"))
	}

	pub fn is_over(&self) -> bool { self.ends_at <= Timestamp::now() }

	fn reserved(&self, client: &MomenceClient) -> Result<Reserved> {
		Reserved::Appointment {
			service: ServiceId::parse(&format!("class:{}", self.id))?,
			span: client.span(self.starts_at, self.ends_at)?,
			with: self
				.teacher
				.iter()
				.map(WireTeacher::practitioner)
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}

/// One member's place at a [`WireSession`], by
/// [its bookings](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_getsessionbookings).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePlace {
	pub id: i64,
	pub member: WireMember,
	#[serde(default)]
	pub checked_in: bool,
	#[serde(default)]
	pub cancelled_at: Option<SmolStr>,
	/// How many tickets it holds, which no page explains.
	#[serde(default)]
	pub tickets_bought: Option<u32>,
}

impl WirePlace {
	/// How long after a class whoever never came is told of as a
	/// [no-show](https://api.docs.momence.com/reference/webhooks-reference).
	const MISSED: Duration = Duration::from_secs(2 * 60 * 60);

	pub fn status(&self, class: &WireSession) -> BookingStatus {
		let is_missed = class.ends_at + Self::MISSED <= Timestamp::now();
		if class.is_cancelled || self.cancelled_at.is_some() {
			return BookingStatus::Canceled;
		}
		match self.checked_in {
			true if class.is_over() => BookingStatus::Finished,
			true => BookingStatus::Started,
			false if is_missed => BookingStatus::NoShow,
			false => BookingStatus::Confirmed,
		}
	}

	pub fn read(
		&self,
		class: &WireSession,
		client: &MomenceClient,
	) -> Result<Booking> {
		Booking {
			id: BookingRef::Place {
				class: class.id,
				booking: self.id,
			}
			.id()?,
			status: self.status(class),
			reserved: class.reserved(client)?,
			guest: self.member.guest()?,
			channel: None,
			total: None,
		}
		.xok()
	}
}

/// Somebody the studio knows, as far as it takes to reach them, by
/// [Get member](https://api.docs.momence.com/reference/apiv2hostmemberscontroller_get).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireMember {
	pub id: i64,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
	#[serde(default)]
	pub email: Option<SmolStr>,
	#[serde(default)]
	pub phone_number: Option<SmolStr>,
}

impl WireMember {
	pub fn name(&self) -> Option<SmolStr> {
		full_name(&self.first_name, &self.last_name)
	}

	pub fn guest(&self) -> Result<Guest> {
		Guest {
			contact: Some(ContactId::parse(&self.id.to_string())?),
			name: self.name(),
			email: said(self.email.clone()),
			phone: said(self.phone_number.clone()),
		}
		.xok()
	}
}

/// Time a member of staff keeps for one member or several, as
/// [all of them](https://api.docs.momence.com/reference/apiv2hostappointmentscontroller_gethostappointmentreservations)
/// are listed, and as
/// [one member's](https://api.docs.momence.com/reference/apiv2hostmembersappointmentscontroller_getappointmentreservations)
/// are.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireReservation {
	pub id: i64,
	#[serde(with = "timestamp_iso8601")]
	pub starts_at: Timestamp,
	#[serde(with = "timestamp_iso8601")]
	pub ends_at: Timestamp,
	#[serde(default)]
	pub cancelled_at: Option<SmolStr>,
	#[serde(default)]
	price_in_currency: Option<f64>,
	#[serde(default)]
	currency: Option<SmolStr>,
	service: WireNamed,
	#[serde(default)]
	teacher: Option<WireTeacher>,
	#[serde(default)]
	additional_teacher: Option<WireTeacher>,
	/// Everybody it is for, where all are listed.
	#[serde(default)]
	pub appointment_attendees: Vec<WireAttendee>,
	/// The one it was asked of, where one member's are.
	#[serde(default)]
	pub member: Option<WireAttendee>,
}

/// One member's part in a [`WireReservation`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAttendee {
	attendance_status: SmolStr,
	/// Named only where several are listed, `id` being the part's own.
	#[serde(default)]
	pub member_id: Option<i64>,
	#[serde(default)]
	first_name: Option<SmolStr>,
	#[serde(default)]
	last_name: Option<SmolStr>,
}

impl WireAttendee {
	/// Whether they are no longer to come.
	fn is_off(&self) -> bool { self.attendance_status == "cancelled" }

	/// Of a member who left and came back, the part that stands.
	pub fn standing(held: Vec<Self>) -> Vec<Self> {
		let mut standing = Vec::<Self>::new();
		for part in held {
			let same = standing
				.iter_mut()
				.find(|other| other.member_id == part.member_id);
			match same {
				Some(other) if other.is_off() => *other = part,
				Some(_) => {}
				None => standing.push(part),
			}
		}
		standing
	}
}

impl WireReservation {
	fn status(&self, attendee: &WireAttendee) -> BookingStatus {
		let is_over = self.ends_at <= Timestamp::now();
		match attendee.attendance_status.as_str() {
			_ if self.cancelled_at.is_some() => BookingStatus::Canceled,
			"cancelled" => BookingStatus::Canceled,
			"booked" => BookingStatus::Confirmed,
			"checkedIn" if is_over => BookingStatus::Finished,
			"checkedIn" => BookingStatus::Started,
			other => BookingStatus::Unknown(other.into()),
		}
	}

	/// `priceInCurrency`, no page saying whether that is one member's or all
	/// who share it. `None` in a currency no code here names, no page saying how
	/// one is written.
	fn total(&self) -> Result<Option<Money>> {
		let (Some(price), Some(currency)) =
			(self.price_in_currency, &self.currency)
		else {
			return None.xok();
		};
		let Ok(currency) = Currency::parse(currency.trim()) else {
			return None.xok();
		};
		let places = currency.decimal_digits() as usize;
		Money::parse_decimal(&format!("{price:.places$}"), currency)?
			.xsome()
			.xok()
	}

	/// The part of `member` in it, whom `attendee` is.
	pub fn read(
		&self,
		member: i64,
		attendee: &WireAttendee,
		client: &MomenceClient,
	) -> Result<Booking> {
		Booking {
			id: BookingRef::Appointment {
				member,
				reservation: self.id,
			}
			.id()?,
			status: self.status(attendee),
			reserved: Reserved::Appointment {
				service: ServiceId::parse(&format!(
					"service:{}",
					self.service.id
				))?,
				span: client.span(self.starts_at, self.ends_at)?,
				with: self
					.teacher
					.iter()
					.chain(&self.additional_teacher)
					.map(WireTeacher::practitioner)
					.collect::<Result<_>>()?,
			},
			guest: Guest {
				contact: Some(ContactId::parse(&member.to_string())?),
				name: full_name(&attendee.first_name, &attendee.last_name),
				..default()
			},
			channel: None,
			total: self.total()?,
		}
		.xok()
	}
}

/// What a [`BookingId`] of Momence's names, neither kind being read by an id of
/// its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BookingRef {
	/// One member's part in an appointment, found among theirs.
	Appointment { member: i64, reservation: i64 },
	/// A place at a class, found among those at it.
	Place { class: i64, booking: i64 },
}

impl BookingRef {
	pub fn id(&self) -> Result<BookingId> {
		BookingId::parse(&match self {
			Self::Appointment {
				member,
				reservation,
			} => format!("appointment-{member}-{reservation}"),
			Self::Place { class, booking } => format!("{class}:{booking}"),
		})
	}

	/// `None` for one that is none of Momence's.
	pub fn parse(booking: &BookingId) -> Option<Self> {
		let text = booking.as_str();
		if let Some((class, booking)) = text.split_once(':') {
			return Self::Place {
				class: class.parse().ok()?,
				booking: booking.parse().ok()?,
			}
			.xsome();
		}
		let (member, reservation) =
			text.strip_prefix("appointment-")?.split_once('-')?;
		Self::Appointment {
			member: member.parse().ok()?,
			reservation: reservation.parse().ok()?,
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A path is made of it.
	#[beet::test]
	fn names_what_is_booked() {
		for booking in [
			BookingRef::Appointment {
				member: 12,
				reservation: 7,
			},
			BookingRef::Place {
				class: 3,
				booking: 4,
			},
		] {
			BookingRef::parse(&booking.id().unwrap()).xpect_eq(Some(booking));
		}
		for text in ["12", "a", "1:b", "1:2:3", "appointment-1", "other-1-2"] {
			BookingRef::parse(&BookingId::parse(text).unwrap()).xpect_none();
		}
	}
}
