//! What Calendly answers, by
//! [its schema](https://developer.calendly.com/openapi/calendly-api.yaml).
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// How Calendly names one thing to another, a whole address, ie
/// `https://api.calendly.com/users/AAAAAAAAAAAAAAAA`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub(crate) struct WireUri(pub SmolStr);

impl WireUri {
	/// Its last segment, which is how a path names it.
	pub fn id(&self) -> Result<&str> {
		self.0
			.rsplit('/')
			.next()
			.filter(|id| !id.is_empty())
			.ok_or_else(|| bevyhow!("`{}` names nothing", self.0))
	}
}

#[derive(Deserialize)]
pub(crate) struct WireResource<T> {
	pub resource: T,
}

/// A page of a list.
#[derive(Deserialize)]
pub(crate) struct WirePage<T> {
	pub collection: Vec<T>,
	#[serde(default)]
	pagination: Option<WirePagination>,
}

#[derive(Deserialize)]
struct WirePagination {
	next_page_token: Option<SmolStr>,
}

impl<T> WirePage<T> {
	/// How many a page may hold, the most Calendly allows.
	pub const MOST: usize = 100;

	/// What `request` asks, `count` of it from `page`.
	pub fn request(
		request: Request,
		count: usize,
		page: Option<&PageCursor>,
	) -> Request {
		let request = request.with_param("count", &count.to_string());
		match page {
			Some(page) => request.with_param("page_token", page.as_str()),
			None => request,
		}
	}

	pub fn next(&self) -> Option<PageCursor> {
		self.pagination
			.as_ref()
			.and_then(|page| page.next_page_token.clone())
			.map(PageCursor::new)
	}
}

/// Whose token it is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireUser {
	pub uri: WireUri,
	pub name: SmolStr,
	pub timezone: SmolStr,
	pub current_organization: WireUri,
}

impl WireUser {
	pub fn zone(&self) -> Result<TimeZoneId> {
		TimeZoneId::parse(&self.timezone)
	}
}

/// An event type, which is what an invitee picks a time of.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEventType {
	pub uri: WireUri,
	#[serde(default)]
	pub name: Option<SmolStr>,
	/// In minutes.
	duration: f64,
	#[serde(default)]
	pub is_paid: bool,
	/// `instant`, or `poll` for one whose invitees vote on a time.
	#[serde(default)]
	pub booking_method: Option<SmolStr>,
	#[serde(default)]
	pub deleted_at: Option<SmolStr>,
	/// `round_robin` where its hosts take turns.
	#[serde(default)]
	pub pooling_type: Option<SmolStr>,
	#[serde(default)]
	pub locations: Option<Vec<WireLocation>>,
	#[serde(default)]
	pub custom_questions: Vec<WireQuestion>,
	#[serde(default)]
	profile: Option<WireProfile>,
}

/// Where it is held, as the host configured it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireLocation {
	#[serde(default)]
	pub kind: Option<SmolStr>,
	#[serde(default)]
	pub location: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireQuestion {
	pub name: String,
	/// `string`, `text`, `phone_number`, `single_select` or `multi_select`.
	#[serde(rename = "type")]
	pub kind: SmolStr,
	pub position: i64,
	pub enabled: bool,
	pub required: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct WireProfile {
	#[serde(rename = "type")]
	kind: SmolStr,
	owner: WireUri,
}

impl WireEventType {
	/// How long one lasts.
	pub fn duration(&self) -> Duration {
		Duration::from_secs((self.duration.max(0.) * 60.).round() as u64)
	}

	/// Who holds it, `None` for a team's, which any of it may.
	pub fn host(&self) -> Result<Option<PractitionerId>> {
		self.profile
			.as_ref()
			.filter(|profile| profile.kind == "User")
			.map(|profile| PractitionerId::parse(profile.owner.id()?))
			.transpose()
	}

	/// Whether an invitee may book one here at all, paying being a page of
	/// Calendly's own.
	pub fn is_for_sale(&self) -> bool {
		!self.is_paid
			&& self.deleted_at.is_none()
			&& self.booking_method.as_deref() != Some("poll")
	}

	pub fn read(self) -> Result<Service> {
		let id = ServiceId::parse(self.uri.id()?)?;
		Service {
			duration: self.duration(),
			name: self.name.unwrap_or_else(|| id.as_str().into()),
			id,
		}
		.xok()
	}
}

/// A time an event type may be booked at.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTime {
	pub status: SmolStr,
	pub invitees_remaining: f64,
	/// Sent back as it was, to book it.
	pub start_time: SmolStr,
}

/// A meeting, held for each of its invitees together.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvent {
	pub uri: WireUri,
	pub status: SmolStr,
	pub start_time: SmolStr,
	pub end_time: SmolStr,
	pub event_type: WireUri,
	pub invitees_counter: WireCounter,
	#[serde(default)]
	pub event_memberships: Vec<WireHost>,
	pub updated_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCounter {
	pub active: f64,
	pub limit: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireHost {
	pub user: WireUri,
}

impl WireEvent {
	pub const CANCELED: &'static str = "canceled";

	pub fn start(&self) -> Result<Timestamp> { Self::time(&self.start_time) }

	pub fn updated(&self) -> Result<Timestamp> { Self::time(&self.updated_at) }

	/// Whether others may join it.
	pub fn is_shared(&self) -> bool { self.invitees_counter.limit > 1. }

	/// A time as Calendly writes one, to the microsecond.
	pub fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no time of Calendly's"))
	}

	/// Its times as a clock in `zone` has them.
	pub fn span(&self, zone: &TimeZoneId) -> Result<TimeSpan> {
		TimeSpan::new(
			ZonedTime::new(self.start()?, zone.clone()),
			ZonedTime::new(Self::time(&self.end_time)?, zone.clone()),
		)
	}

	pub fn hosts(&self) -> Result<Vec<PractitionerId>> {
		self.event_memberships
			.iter()
			.map(|host| PractitionerId::parse(host.user.id()?))
			.collect()
	}
}

/// One person's place at a [`WireEvent`], which is a booking here.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireInvitee {
	pub uri: WireUri,
	pub email: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
	pub status: SmolStr,
	/// The meeting it is a place at.
	pub event: WireUri,
	#[serde(default)]
	pub text_reminder_number: Option<SmolStr>,
	#[serde(default)]
	pub payment: Option<WirePayment>,
	/// `null` unless they never came.
	#[serde(default)]
	pub no_show: Option<WireNoShow>,
	pub updated_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePayment {
	amount: Decimal,
	currency: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireNoShow {}

impl WireInvitee {
	/// Between the two parts of a [`BookingId`], in no id of Calendly's.
	const BETWEEN: char = ':';

	/// The meeting and the place at it, since Calendly finds the second by the
	/// first.
	pub fn id(&self) -> Result<BookingId> {
		BookingId::parse(&format!(
			"{}{}{}",
			self.event.id()?,
			Self::BETWEEN,
			self.uri.id()?
		))
	}

	/// The two parts of an [`id`](Self::id), `None` for one of neither.
	pub fn split(booking: &BookingId) -> Option<(&str, &str)> {
		booking
			.as_str()
			.split_once(Self::BETWEEN)
			.filter(|(event, invitee)| !event.is_empty() && !invitee.is_empty())
	}

	/// When this place at `event` last changed. One called off may move the
	/// time of a meeting held for them alone, and nobody says it moves theirs.
	pub fn changed(&self, event: &WireEvent) -> Result<Timestamp> {
		let changed = WireEvent::time(&self.updated_at)?;
		match event.is_shared() {
			true => changed,
			false => changed.max(event.updated()?),
		}
		.xok()
	}

	/// Where it stands, a meeting called off being so for everyone at it.
	pub fn status(&self, event: Option<&WireEvent>) -> BookingStatus {
		let is_off = self.status == WireEvent::CANCELED
			|| event.is_some_and(|event| event.status == WireEvent::CANCELED);
		match self.status.as_str() {
			_ if is_off => BookingStatus::Canceled,
			_ if self.no_show.is_some() => BookingStatus::NoShow,
			"active" => BookingStatus::Confirmed,
			other => BookingStatus::Unknown(other.into()),
		}
	}

	pub fn guest(&self) -> Guest {
		Guest {
			contact: None,
			name: self.name.clone().filter(|name| !name.is_empty()),
			email: Some(self.email.clone()),
			phone: self.text_reminder_number.clone(),
		}
	}

	pub fn total(&self) -> Result<Option<Money>> {
		self.payment
			.as_ref()
			.map(|payment| {
				payment.amount.to_money(Currency::parse(&payment.currency)?)
			})
			.transpose()
	}

	/// Their place at `event`, its times as a clock in `zone` has them.
	pub fn read(self, event: &WireEvent, zone: &TimeZoneId) -> Result<Booking> {
		Booking {
			id: self.id()?,
			status: self.status(Some(event)),
			reserved: Reserved::Appointment {
				service: ServiceId::parse(event.event_type.id()?)?,
				span: event.span(zone)?,
				with: event.hosts()?,
			},
			guest: self.guest(),
			channel: None,
			total: self.total()?,
		}
		.xok()
	}
}
