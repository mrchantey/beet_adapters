//! What Mindbody answers, by
//! [its schema](https://api.mindbodyonline.com/public/v6/swagger/doc), only the
//! fields read here.
//!
//! A client's record holds their birthday, their card and what staff wrote of
//! them. None of it is named here, so none is parsed.
use crate::product::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A record that is listed, a page of them held as `RECORDS`.
pub(crate) trait WireListed: DeserializeOwned {
	const RECORDS: &'static str;
}

/// The business.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSite {
	pub id: i64,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(default)]
	time_zone: Option<SmolStr>,
}

impl WireSite {
	/// The business `site`, which is all of its own that is asked for.
	pub async fn read(api: &ApiClient, site: i64) -> Result<Self> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Sites {
			sites: Vec<WireSite>,
		}
		const ACTION: &str = "get site";
		let request = Request::get("site/sites")
			.with_param("request.siteIds", &site.to_string());
		api.send(ACTION, request, Resend::Safe)
			.await?
			.json::<Sites>()?
			.sites
			.into_iter()
			.find(|held| held.id == site)
			.ok_or_else(|| {
				MindbodyDesk::failure(
					ACTION,
					ApiFailureKind::NotFound,
					format!("the key reaches no site `{site}`"),
				)
			})
	}

	/// Where it is, no page saying how that is written.
	pub fn zone(&self) -> Result<TimeZoneId> {
		let zone = self.time_zone.as_deref().unwrap_or_default();
		TimeZoneId::parse(zone).map_err(|_| {
			bevyhow!(
				"the business says its time zone is `{zone}`, which is no name \
				 known here: give the tag's `zone`, ie `Australia/Sydney`"
			)
		})
	}
}

/// How Mindbody writes a time.
pub(crate) struct WireTime;

impl WireTime {
	/// The time `text` says, by the clock of the business unless it says
	/// another. A visit's is documented as UTC and says so.
	pub fn read(text: &str, zone: &TimeZoneId) -> Result<ZonedTime> {
		match Timestamp::parse_rfc3339(text) {
			Some(time) => ZonedTime::new(time, zone.clone()).xok(),
			None => ZonedTime::from_local(text, zone.clone()),
		}
	}

	/// `time` by the clock of the business.
	pub fn write(time: &ZonedTime, zone: &TimeZoneId) -> Result<String> {
		ZonedTime::new(time.at, zone.clone()).format_local()
	}

	pub fn span(start: &str, end: &str, zone: &TimeZoneId) -> Result<TimeSpan> {
		TimeSpan::new(Self::read(start, zone)?, Self::read(end, zone)?)
	}
}

/// Something of a business's named by its id alone.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireNamed {
	pub id: i64,
}

/// Time one client has with one member of staff.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAppointment {
	pub id: i64,
	#[serde(default)]
	pub status: Option<SmolStr>,
	pub start_date_time: SmolStr,
	pub end_date_time: SmolStr,
	#[serde(default)]
	pub session_type_id: Option<i64>,
	#[serde(default)]
	pub staff_id: Option<i64>,
	#[serde(default)]
	pub client_id: Option<SmolStr>,
	#[serde(default)]
	is_waitlist: Option<bool>,
}

impl WireListed for WireAppointment {
	const RECORDS: &'static str = "Appointments";
}

impl WireAppointment {
	/// Whether they only wait for a time, so hold none.
	pub fn is_waiting(&self) -> bool { self.is_waitlist == Some(true) }

	/// By the statuses `Appointment` lists.
	pub fn status(&self) -> BookingStatus {
		match self.status.as_deref() {
			Some("None" | "Booked" | "Confirmed") | None => {
				BookingStatus::Confirmed
			}
			Some("Requested") => BookingStatus::Requested { until: None },
			Some("Arrived") => BookingStatus::Started,
			Some("Completed") => BookingStatus::Finished,
			Some("NoShow") => BookingStatus::NoShow,
			Some("Cancelled" | "LateCancelled") => BookingStatus::Canceled,
			Some(other) => BookingStatus::Unknown(other.into()),
		}
	}

	pub fn read(
		&self,
		client: Option<&WireClient>,
		zone: &TimeZoneId,
	) -> Result<Booking> {
		Booking {
			id: BookingRef::Appointment(self.id).id()?,
			status: self.status(),
			reserved: Reserved::Appointment {
				service: WireSessionType::service(self.session_type_id)?,
				span: WireTime::span(
					&self.start_date_time,
					&self.end_date_time,
					zone,
				)?,
				with: practitioners(self.staff_id)?,
			},
			guest: guest(client, self.client_id.as_deref())?,
			channel: None,
			total: None,
		}
		.xok()
	}
}

/// One time a class is held, and who is at it where that was asked for.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireClass {
	pub id: i64,
	pub start_date_time: SmolStr,
	pub end_date_time: SmolStr,
	#[serde(default)]
	pub last_modified_date_time: Option<SmolStr>,
	#[serde(default)]
	pub max_capacity: Option<i64>,
	#[serde(default)]
	pub total_booked: Option<i64>,
	#[serde(default)]
	pub total_signed_in: Option<i64>,
	#[serde(default)]
	pub is_canceled: Option<bool>,
	#[serde(default)]
	class_description: Option<WireDescription>,
	#[serde(default)]
	pub staff: Option<WireNamed>,
	#[serde(default)]
	pub visits: Option<Vec<WireVisit>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireDescription {
	#[serde(default)]
	session_type: Option<WireNamed>,
}

impl WireListed for WireClass {
	const RECORDS: &'static str = "Classes";
}

impl WireClass {
	pub fn is_off(&self) -> bool { self.is_canceled == Some(true) }

	/// How many more it holds, none where it says no number.
	pub fn places_left(&self) -> u32 {
		let left = self.max_capacity.unwrap_or_default()
			- self.total_booked.unwrap_or_default();
		left.max(0) as u32
	}

	pub fn service(&self) -> Result<ServiceId> {
		WireSessionType::service(
			self.class_description
				.as_ref()
				.and_then(|class| class.session_type.as_ref())
				.map(|kind| kind.id),
		)
	}

	pub fn span(&self, zone: &TimeZoneId) -> Result<TimeSpan> {
		WireTime::span(&self.start_date_time, &self.end_date_time, zone)
	}

	/// Who teaches it.
	pub fn with(&self) -> Result<Vec<PractitionerId>> {
		practitioners(self.staff.as_ref().map(|staff| staff.id))
	}
}

/// One client's place at a [`WireClass`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireVisit {
	pub id: i64,
	#[serde(default)]
	pub client_id: Option<SmolStr>,
	#[serde(default)]
	pub late_cancelled: Option<bool>,
	#[serde(default)]
	pub signed_in: Option<bool>,
	#[serde(default)]
	pub missed: Option<bool>,
}

impl WireVisit {
	fn status(&self, class: &WireClass, span: &TimeSpan) -> BookingStatus {
		let is_off = class.is_off() || self.late_cancelled == Some(true);
		let is_over = span.end.at <= Timestamp::now();
		match (self.signed_in, self.missed) {
			_ if is_off => BookingStatus::Canceled,
			(_, Some(true)) => BookingStatus::NoShow,
			(Some(true), _) if is_over => BookingStatus::Finished,
			(Some(true), _) => BookingStatus::Started,
			_ => BookingStatus::Confirmed,
		}
	}

	/// Their place at `class`.
	pub fn read(
		&self,
		class: &WireClass,
		client: Option<&WireClient>,
		zone: &TimeZoneId,
	) -> Result<Booking> {
		let span = class.span(zone)?;
		Booking {
			id: BookingRef::Class {
				class: class.id,
				visit: self.id,
			}
			.id()?,
			status: self.status(class, &span),
			reserved: Reserved::Appointment {
				service: class.service()?,
				span,
				with: class.with()?,
			},
			guest: guest(client, self.client_id.as_deref())?,
			channel: None,
			total: None,
		}
		.xok()
	}
}

/// What a [`BookingId`] of Mindbody's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BookingRef {
	Appointment(i64),
	/// A place at a class, whose own id says nothing of which class.
	Class {
		class: i64,
		visit: i64,
	},
}

impl BookingRef {
	pub fn id(&self) -> Result<BookingId> {
		BookingId::parse(&match self {
			Self::Appointment(id) => id.to_string(),
			Self::Class { class, visit } => format!("{class}:{visit}"),
		})
	}

	/// `None` for one that is none of Mindbody's.
	pub fn parse(booking: &BookingId) -> Option<Self> {
		match booking.as_str().split_once(':') {
			Some((class, visit)) => Self::Class {
				class: class.parse().ok()?,
				visit: visit.parse().ok()?,
			},
			None => Self::Appointment(booking.as_str().parse().ok()?),
		}
		.xsome()
	}
}

/// Somebody the business knows, as far as it takes to reach them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireClient {
	pub id: SmolStr,
	#[serde(default)]
	pub first_name: Option<SmolStr>,
	#[serde(default)]
	pub last_name: Option<SmolStr>,
	#[serde(default)]
	pub email: Option<SmolStr>,
	#[serde(default)]
	mobile_phone: Option<SmolStr>,
	#[serde(default)]
	home_phone: Option<SmolStr>,
	#[serde(default)]
	work_phone: Option<SmolStr>,
}

impl WireListed for WireClient {
	const RECORDS: &'static str = "Clients";
}

/// A client as a booking's guest, one that is not to be read being their id
/// alone.
fn guest(client: Option<&WireClient>, id: Option<&str>) -> Result<Guest> {
	let held = |text: &Option<SmolStr>| {
		text.clone().filter(|text| !text.trim().is_empty())
	};
	let Some(client) = client else {
		return Guest {
			contact: id.map(ContactId::parse).transpose()?,
			..default()
		}
		.xok();
	};
	let name = [&client.first_name, &client.last_name]
		.into_iter()
		.filter_map(held)
		.collect::<Vec<_>>()
		.join(" ");
	Guest {
		contact: Some(ContactId::parse(&client.id)?),
		name: Some(SmolStr::new(name)).filter(|name| !name.is_empty()),
		email: held(&client.email),
		phone: held(&client.mobile_phone)
			.or_else(|| held(&client.home_phone))
			.or_else(|| held(&client.work_phone)),
	}
	.xok()
}

fn practitioners(staff: Option<i64>) -> Result<Vec<PractitionerId>> {
	staff
		// nobody in particular
		.filter(|id| *id != 0)
		.map(|id| PractitionerId::parse(&id.to_string()))
		.into_iter()
		.collect()
}

/// A kind of session, which is what a client books.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireSessionType {
	pub id: i64,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(rename = "Type", default)]
	kind: Option<SmolStr>,
	#[serde(default)]
	default_time_length: Option<u64>,
	#[serde(default)]
	staff_time_length: Option<u64>,
}

impl WireListed for WireSessionType {
	const RECORDS: &'static str = "SessionTypes";
}

impl WireSessionType {
	/// One said to be of no kind reads as `0`.
	fn service(id: Option<i64>) -> Result<ServiceId> {
		ServiceId::parse(&id.unwrap_or_default().to_string())
	}

	/// Whether several come at once.
	pub fn is_class(&self) -> bool { self.kind.as_deref() == Some("Class") }

	/// Whether it can be booked here: a course is enrolled in, and the rest
	/// are no session with anybody.
	pub fn is_for_sale(&self) -> bool {
		self.is_class() || self.kind.as_deref() == Some("Appointment")
	}

	/// How long whoever gives it takes, else how long anybody does.
	pub fn duration(&self) -> Duration {
		let minutes = self
			.staff_time_length
			.filter(|minutes| *minutes > 0)
			.or(self.default_time_length)
			.unwrap_or_default();
		Duration::from_secs(minutes * 60)
	}
}

/// Time a member of staff has open for a [`WireSessionType`], in which one may
/// start until [`last_start`](Self::last_start).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireAvailability {
	pub start_date_time: SmolStr,
	pub end_date_time: SmolStr,
	#[serde(default)]
	pub bookable_end_date_time: Option<SmolStr>,
	#[serde(default)]
	pub staff: Option<WireNamed>,
	#[serde(default)]
	pub location: Option<WireNamed>,
	#[serde(default)]
	pub session_type: Option<WireSessionType>,
}

impl WireListed for WireAvailability {
	const RECORDS: &'static str = "Availabilities";
}

impl WireAvailability {
	/// The last moment one of `duration` may start.
	pub fn last_start(
		&self,
		duration: Duration,
		zone: &TimeZoneId,
	) -> Result<Timestamp> {
		match &self.bookable_end_date_time {
			Some(last) => WireTime::read(last, zone)?.at,
			None => {
				let end = WireTime::read(&self.end_date_time, zone)?.at;
				Timestamp::from_millis(
					end.millis() - duration.as_millis() as i64,
				)
			}
		}
		.xok()
	}
}

/// A time of day a session may start, ie `09:15:00`.
#[derive(Debug, Clone, Deserialize)]
#[serde(transparent)]
pub(crate) struct WireStart(pub SmolStr);

impl WireListed for WireStart {
	const RECORDS: &'static str = "ActiveSessionTimes";
}

#[cfg(test)]
mod test {
	use super::*;

	/// A path and a filter are made of it.
	#[beet::test]
	fn names_what_is_booked() {
		for booking in [BookingRef::Appointment(12), BookingRef::Class {
			class: 3,
			visit: 4,
		}] {
			BookingRef::parse(&booking.id().unwrap()).xpect_eq(Some(booking));
		}
		for text in ["a", "1:b", "1:2:3"] {
			BookingRef::parse(&BookingId::parse(text).unwrap()).xpect_none();
		}
	}

	#[beet::test]
	fn reads_either_clock() {
		let zone = TimeZoneId::parse("America/Los_Angeles").unwrap();
		for text in ["2040-01-05T09:00:00", "2040-01-05T17:00:00Z"] {
			WireTime::read(text, &zone)
				.unwrap()
				.format_rfc3339()
				.unwrap()
				.xpect_eq("2040-01-05T09:00:00-08:00");
		}
	}
}
