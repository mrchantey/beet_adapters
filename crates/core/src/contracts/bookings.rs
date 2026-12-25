//! 17. Bookings: what a business has sold of its time or its rooms.
//!
//! A product lands [`Bookings`], and beside it [`Appointments`] or [`Stays`]
//! where it can sell, one provider type implementing both traits. What the
//! three share is here.
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use std::sync::Arc;

pub trait BookingProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str>;

	/// Bookings starting within `days`, canceled ones too, blocks and inquiries
	/// left out.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>>;
	fn get(&self, booking: BookingId) -> Reply<Option<Booking>>;

	// by ability

	/// Accept or decline a request, answering the booking to use from now on.
	fn answer(
		&self,
		_booking: BookingId,
		_answer: RequestAnswer,
	) -> Reply<Booking> {
		Unsupported::reply(self, BookingAbility::Answer)
	}
	/// The service or rooms unchanged. The last of a stay's [`EventSpan::Days`]
	/// is its last night, the guest leaving the day after.
	fn reschedule(
		&self,
		_booking: BookingId,
		_to: EventSpan,
	) -> Reply<Booking> {
		Unsupported::reply(self, BookingAbility::Reschedule)
	}
	/// Moves no money by itself.
	fn cancel(
		&self,
		_booking: BookingId,
		_cancellation: Cancellation,
	) -> Reply {
		Unsupported::reply(self, BookingAbility::Cancel)
	}
}

/// What not every product selling its time or its rooms has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum BookingAbility {
	Answer,
	Reschedule,
	Cancel,
	/// A `Some` notice is honored.
	ChooseNotice,
	/// [`BookFor::Known`].
	KnownGuests,
	/// The product itself refuses to sell a time twice.
	RefuseClashes,
	Keyed,
	/// [`NightsUpdate::on_sale`].
	CloseNights,
}

vendor_ids! {
	/// Also what a booking's thread is found by.
	pub struct BookingId;
	pub struct ServiceId;
	pub struct PractitionerId;
	/// A home, or a kind of room with several alike.
	pub struct UnitId;
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Booking {
	pub id: BookingId,
	pub status: BookingStatus,
	pub reserved: Reserved,
	pub guest: Guest,
	/// Where else it was made, ie `airbnb`, `None` for one made with the
	/// product itself.
	pub channel: Option<SmolStr>,
	pub total: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum BookingStatus {
	/// Waiting for the business to accept.
	Requested {
		#[serde(
			default,
			skip_serializing_if = "Option::is_none",
			with = "timestamp_iso8601::option"
		)]
		until: Option<Timestamp>,
	},
	Confirmed,
	Started,
	Finished,
	NoShow,
	Declined,
	Canceled,
	Unknown(SmolStr),
}

impl BookingStatus {
	/// Whether its time cannot be sold to another, true for `Unknown`.
	pub fn holds_space(&self) -> bool {
		!matches!(self, Self::Declined | Self::Canceled)
	}
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum Reserved {
	Appointment {
		service: ServiceId,
		span: TimeSpan,
		with: Vec<PractitionerId>,
	},
	/// One for each room.
	Stay {
		rooms: Vec<RoomStay>,
		adults: u32,
		children: u32,
	},
}

/// `nights` is from the first night through the last, the guest leaving the day
/// after it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct RoomStay {
	pub unit: UnitId,
	pub nights: DateRange,
}

/// A detail the product masks being `None`.
#[derive(Debug, Default, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Guest {
	pub contact: Option<ContactId>,
	pub name: Option<SmolStr>,
	pub email: Option<SmolStr>,
	pub phone: Option<SmolStr>,
}

/// Whom a new booking is for.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum BookFor {
	Known(ContactId),
	/// Never matched to a record by us.
	New {
		name: SmolStr,
		email: SmolStr,
		phone: Option<SmolStr>,
	},
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
pub enum RequestAnswer {
	Accept,
	Decline,
}

/// `None` leaves telling the guest to the product, which may well do it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Cancellation {
	pub reason: String,
	pub notice: Option<Notice>,
}

/// A booking just made, and any other it overlaps, never resolved here.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Booked {
	pub booking: Booking,
	/// `None` where the booking was made and the calendar then would not be
	/// read, so nobody knows.
	pub clashes: Option<Vec<BookingId>>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BookingError {
	/// Another has the slot or a night.
	#[error("another booking has that time")]
	Taken,
	/// Only that channel can change it.
	#[error("it was made on `{channel}`, and only there can it be changed")]
	MadeElsewhere { channel: SmolStr },
	/// Canceling would cancel other guests too.
	#[error("other guests share it, and canceling it would cancel theirs")]
	Shared,
	/// The nights not written, and why. The rest were.
	#[error("these nights were not written, the rest were: {refused:?}")]
	NightsRefused {
		refused: Vec<(UnitId, DateRange, String)>,
	},
}

contract_handle! {
	/// The bookings of one business.
	// `receipts` is for the acts of its two siblings, a booking being made there
	#[allow(dead_code)]
	pub struct Bookings(BookingProvider, BookingAbility);
	fn list(days: DateRange, page: Option<PageCursor>) -> Paged<Booking>;
	fn get(booking: BookingId) -> Option<Booking>;
	fn answer(booking: BookingId, answer: RequestAnswer) -> Booking, needs Answer;
	fn reschedule(booking: BookingId, to: EventSpan) -> Booking, needs Reschedule;
}

impl Bookings {
	/// [`BookingProvider::cancel`], refused where a notice is chosen and the
	/// product does not honor one.
	pub fn cancel(
		&self,
		booking: BookingId,
		cancellation: Cancellation,
	) -> Reply {
		let allowed = self.require(BookingAbility::Cancel).and_then(|()| {
			match cancellation.notice {
				Some(_) => self.require(BookingAbility::ChooseNotice),
				None => Ok(()),
			}
		});
		match allowed {
			Ok(()) => self.provider.cancel(booking, cancellation),
			Err(err) => Box::pin(async move { Err(err.into()) }),
		}
	}
}

impl Booking {
	/// Every booking of `provider` starting within `days`.
	pub(super) async fn within(
		provider: Arc<dyn BookingProvider>,
		days: DateRange,
	) -> Result<Vec<Self>> {
		let mut stream =
			Box::pin(Paged::stream(move |page| provider.list(days, page)));
		let mut bookings = Vec::new();
		while let Some(booking) = stream.next().await {
			bookings.push(booking?);
		}
		bookings.xok()
	}

	/// The booking a receipt names, read again.
	pub(super) fn again(
		provider: Arc<dyn BookingProvider>,
		ids: Vec<SmolStr>,
	) -> Reply<Self> {
		Box::pin(async move {
			let [id] = ids.as_slice() else {
				bevybail!("a booking's receipt holds one id, found {ids:?}");
			};
			provider.get(BookingId::parse(id)?).await?.ok_or_else(|| {
				bevyhow!("booking `{id}` was made and is no longer there")
			})
		})
	}
}

// ---- verbs ----

impl Contract for Bookings {
	const PREFIX: &'static str = "bookings";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<BookingsList>("bookings/list"),
			Verb::read::<BookingsGet>("bookings/get"),
			Verb::shared::<BookingsAnswer>("bookings/answer")
				.shows(describe_booking),
			Verb::shared::<BookingsReschedule>("bookings/reschedule")
				.shows(describe_rescheduled),
			Verb::shared::<BookingsCancel>("bookings/cancel")
				.shows(describe_canceled),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The bookings starting within some days, names and times alone.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BookingsList(
	/// The first and last day, ie `2026-12-24/2026-12-31`.
	#[param]
	days: SmolStr,
	/// Where the last page left off.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let bookings = Bookings::of(&cx.caller)
		.await?
		.list(DateRange::parse(&days)?, page.map(PageCursor::new))
		.await?
		.map(|booking| Booking {
			guest: Guest {
				name: booking.guest.name,
				..default()
			},
			..booking
		});
	MediaBytes::serialize(MediaType::Json, &bookings)
}

/// One booking, its guest's contact details too.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BookingsGet(
	/// The booking's id.
	#[param(path)]
	booking: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let booking = Bookings::of(&cx.caller)
		.await?
		.get(BookingId::parse(&booking)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &booking)
}

/// Accept or decline a request to book.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BookingsAnswer(
	/// The booking's id.
	#[param(path)]
	booking: SmolStr,
	/// `accept` or `decline`.
	#[param]
	answer: RequestAnswer,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let booking = Bookings::of(&cx.caller)
		.await?
		.answer(BookingId::parse(&booking)?, answer)
		.await?;
	MediaBytes::serialize(MediaType::Json, &booking)
}

/// What [`BookingsReschedule`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookingsRescheduleInput {
	pub booking: BookingId,
	/// A stay's last day is its last night, the guest leaving the day after.
	pub to: EventSpan,
}

/// Move a booking to another time, its service or rooms unchanged.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BookingsReschedule(
	cx: ActionContext<BookingsRescheduleInput>,
) -> Result<MediaBytes> {
	let booking = Bookings::of(&cx.caller)
		.await?
		.reschedule(cx.input.booking, cx.input.to)
		.await?;
	MediaBytes::serialize(MediaType::Json, &booking)
}

/// What [`BookingsCancel`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookingsCancelInput {
	pub booking: BookingId,
	pub cancellation: Cancellation,
}

/// Cancel a booking, moving no money by itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BookingsCancel(
	cx: ActionContext<BookingsCancelInput>,
) -> Result<MediaBytes> {
	Bookings::of(&cx.caller)
		.await?
		.cancel(cx.input.booking.clone(), cx.input.cancellation)
		.await?;
	MediaBytes::serialize(MediaType::Json, &cx.input.booking)
}

/// Whose booking a call's path names and when it is, for whoever is asked to
/// consent to it.
async fn describe_booking(cx: ActionContext<Request>) -> Result<String> {
	let booking = BookingId::parse(&Verb::argument(&cx.input, "booking")?)?;
	booking_line(&Bookings::of(&cx.caller).await?, booking).await
}

/// The booking a call would move, and when to.
async fn describe_rescheduled(cx: ActionContext<Request>) -> Result<String> {
	let BookingsRescheduleInput { booking, to } =
		cx.input.body.into_json().await?;
	let bookings = Bookings::of(&cx.caller).await?;
	let line = booking_line(&bookings, booking).await?;
	format!("{line}, moved to {}", to.line()?).xok()
}

/// The booking a call would cancel.
async fn describe_canceled(cx: ActionContext<Request>) -> Result<String> {
	let input = cx.input.body.into_json::<BookingsCancelInput>().await?;
	booking_line(&Bookings::of(&cx.caller).await?, input.booking).await
}

/// A booking by its guest and its time.
async fn booking_line(
	bookings: &Bookings,
	booking: BookingId,
) -> Result<String> {
	let found = bookings
		.get(booking.clone())
		.await?
		.ok_or_else(|| bevyhow!("there is no booking `{booking}`"))?;
	let guest = [&found.guest.name, &found.guest.email, &found.guest.phone]
		.into_iter()
		.flatten()
		.next()
		.map(SmolStr::as_str)
		.unwrap_or("a guest the product does not name");
	let when = match &found.reserved {
		Reserved::Appointment { span, .. } => {
			EventSpan::Times(span.clone()).line()?
		}
		Reserved::Stay { rooms, .. } => {
			let mut nights = rooms
				.iter()
				.map(|room| room.nights.to_string())
				.collect::<Vec<_>>();
			nights.dedup();
			format!("the nights {}", nights.join(", "))
		}
	};
	format!("the booking of {guest}, {when}").xok()
}

impl BookFor {
	/// Who they are, a known guest by their contact's id alone.
	pub(super) fn line(&self) -> String {
		match self {
			Self::Known(contact) => format!("the contact of id `{contact}`"),
			Self::New { name, email, .. } => format!("{name} <{email}>"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Only a booking that is off frees its time, one we cannot read never.
	#[beet::test]
	fn holds_space() {
		BookingStatus::Requested { until: None }
			.holds_space()
			.xpect_true();
		BookingStatus::Unknown("on_hold".into())
			.holds_space()
			.xpect_true();
		BookingStatus::Declined.holds_space().xpect_false();
		BookingStatus::Canceled.holds_space().xpect_false();
	}
}
