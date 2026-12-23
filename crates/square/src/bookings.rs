//! The [bookings](https://developer.squareup.com/reference/square/bookings-api)
//! of a [`SquareClient`]'s location.
use crate::contacts::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireBooking {
	id: SmolStr,
	#[serde(default)]
	version: i64,
	status: SmolStr,
	start_at: WireTime,
	location_id: Option<SmolStr>,
	pub customer_id: Option<SmolStr>,
	seller_note: Option<String>,
	#[serde(default)]
	appointment_segments: Vec<WireSegment>,
}

/// One service of a booking, those of one following each other.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WireSegment {
	#[serde(default)]
	pub duration_minutes: i64,
	pub service_variation_id: SmolStr,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub service_variation_version: Option<i64>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub team_member_id: Option<SmolStr>,
	#[serde(default, skip_serializing)]
	pub intermission_minutes: i64,
}

impl WireSegment {
	/// How long all of `segments` take.
	pub fn length(segments: &[Self]) -> Duration {
		segments
			.iter()
			.map(|segment| {
				segment.duration_minutes + segment.intermission_minutes
			})
			.sum::<i64>()
			.max(0)
			.xmap(|minutes| Duration::from_secs(minutes as u64 * 60))
	}

	/// Whoever gives them.
	pub fn people(segments: &[Self]) -> Result<Vec<PractitionerId>> {
		let mut people = Vec::new();
		for person in segments
			.iter()
			.filter_map(|segment| segment.team_member_id.as_deref())
		{
			let person = PractitionerId::parse(person)?;
			if !people.contains(&person) {
				people.push(person);
			}
		}
		people.xok()
	}
}

impl WireBooking {
	pub fn read(
		&self,
		customer: Option<&WireCustomer>,
		place: &Place,
	) -> Result<Booking> {
		let Some(first) = self.appointment_segments.first() else {
			bevybail!(
				"Square does not say what the booking `{}` is of",
				self.id
			);
		};
		Booking {
			id: BookingId::parse(&self.id)?,
			status: match self.status.as_str() {
				"PENDING" => BookingStatus::Requested { until: None },
				"ACCEPTED" => BookingStatus::Confirmed,
				"DECLINED" => BookingStatus::Declined,
				"CANCELLED_BY_CUSTOMER" | "CANCELLED_BY_SELLER" => {
					BookingStatus::Canceled
				}
				"NO_SHOW" => BookingStatus::NoShow,
				_ => BookingStatus::Unknown(self.status.clone()),
			},
			reserved: Reserved::Appointment {
				service: ServiceId::parse(&first.service_variation_id)?,
				span: place.span(
					self.start_at.0,
					WireSegment::length(&self.appointment_segments),
				)?,
				with: WireSegment::people(&self.appointment_segments)?,
			},
			guest: Guest {
				contact: customer
					.map(|customer| &customer.id)
					.or(self.customer_id.as_ref())
					.map(|id| ContactId::parse(id))
					.transpose()?,
				name: customer.and_then(|customer| customer.name.full()),
				email: customer
					.and_then(|customer| customer.email_address.clone()),
				phone: customer
					.and_then(|customer| customer.phone_number.clone()),
			},
			// wherever it was made, it is Square's and is changed here
			channel: None,
			total: None,
		}
		.xok()
	}
}

impl SquareClient {
	pub(crate) const BOOKINGS: &'static str = "v2/bookings";
	/// How much is asked for at once, a day short of the 31 Square answers.
	pub(crate) const SPAN: Duration = Duration::from_secs(30 * 24 * 60 * 60);

	/// Each as it reads with its guest.
	async fn read_bookings(
		&self,
		bookings: Vec<WireBooking>,
		place: &Place,
	) -> Result<Vec<Booking>> {
		let mut ids = bookings
			.iter()
			.filter_map(|booking| booking.customer_id.clone())
			.collect::<Vec<_>>();
		ids.sort();
		ids.dedup();
		let customers = self.customers(ids).await?;
		bookings
			.iter()
			.map(|booking| {
				let customer = booking
					.customer_id
					.as_ref()
					.and_then(|id| customers.get(id));
				booking.read(customer, place)
			})
			.collect()
	}

	pub(crate) async fn read_booking(
		&self,
		booking: WireBooking,
	) -> Result<Booking> {
		let place = self.place().await?;
		self.read_bookings(vec![booking], &place)
			.await?
			.pop()
			.ok_or_else(|| bevyhow!("a booking was read as none"))
	}

	async fn find_booking(
		&self,
		action: &'static str,
		id: &BookingId,
	) -> Result<Option<WireBooking>> {
		self.find::<WireOne<WireBooking>>(action, Self::BOOKINGS, id.as_str())
			.await?
			.map(|found| found.item)
			.filter(|booking| self.is_here(booking.location_id.as_ref()))
			.xok()
	}

	async fn need_booking(
		&self,
		action: &'static str,
		id: &BookingId,
	) -> Result<WireBooking> {
		self.find_booking(action, id).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no booking `{id}` at this location"),
			)
		})
	}
}

impl WireBooking {
	fn is_canceled(&self) -> bool { self.status.starts_with("CANCELLED") }
}

impl BookingProvider for SquareClient {
	fn lacks(&self, ability: BookingAbility) -> Option<&'static str> {
		match ability {
			BookingAbility::Answer => Some(
				"a request is accepted or declined in Square's own apps: a \
				 booking's status is only read, and no call changes it but \
				 the one that cancels",
			),
			BookingAbility::ChooseNotice => Some(
				"Square writes to nobody of a booking made or changed by a \
				 seller's own token, and no call has it do so",
			),
			BookingAbility::RefuseClashes => Some(
				"a seller's own token may book a time twice over, and a \
				 buyer's, which may not, needs that buyer's permission",
			),
			BookingAbility::CloseNights => Some("it sells no nights"),
			BookingAbility::Reschedule
			| BookingAbility::Cancel
			| BookingAbility::KnownGuests
			| BookingAbility::Keyed => None,
		}
	}

	/// Square answers 31 days at most, so longer than that is read in parts,
	/// each to its last page.
	fn list(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Reply<Paged<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. the part this page is of
			let PartPage { part, cursor } = PartPage::read(page)?;
			let place = this.place().await?;
			let range = place.range(days)?;
			let since = range.since + Self::SPAN * part;
			let until = range.until.min(since + Self::SPAN);
			// 2. what starts within it
			let listing = Listing::get("list bookings", Self::BOOKINGS)
				.with("location_id", &this.location)
				.with("start_at_min", since.format_iso8601_secs())
				.with("start_at_max", until.format_iso8601_secs())
				.with("limit", 100);
			let mut found =
				this.page::<WireBooking>(&listing, cursor.as_ref()).await?;
			found
				.items
				.retain(|booking| (since..until).contains(&booking.start_at.0));
			// 3. and where to go on
			let next = match &found.next {
				Some(next) => Some(PartPage::write(part, Some(next))),
				None if until < range.until => {
					Some(PartPage::write(part + 1, None))
				}
				None => None,
			};
			Paged {
				items: this.read_bookings(found.items, &place).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, booking: BookingId) -> Reply<Option<Booking>> {
		let this = self.clone();
		Box::pin(async move {
			match this.find_booking("get booking", &booking).await? {
				Some(booking) => {
					this.read_booking(booking).await?.xsome().xok()
				}
				None => None.xok(),
			}
		})
	}

	fn reschedule(&self, booking: BookingId, to: EventSpan) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "move booking";
			let refuse = |message: &str| {
				Self::failure(action, ApiFailureKind::Invalid, message)
			};
			// 1. as it stands
			let EventSpan::Times(span) = to else {
				return Err(refuse("an appointment is moved to a time"));
			};
			let held = this.need_booking(action, &booking).await?;
			if held.is_canceled() {
				return Err(refuse("it is canceled: book another"));
			}
			// 2. its services as they are, but for one that is to be as long
			// as is asked
			let mut change = json!({
				"version": held.version,
				"start_at": span.start.at.format_iso8601_secs(),
			});
			let TimeRange { since, until } = span.range();
			let millis = until.millis() - since.millis();
			let held_for = WireSegment::length(&held.appointment_segments);
			if millis != held_for.as_millis() as i64 {
				let [segment] = held.appointment_segments.as_slice() else {
					return Err(refuse(
						"it is of several services, so it is moved and not \
						 made longer or shorter",
					));
				};
				if millis % 60_000 != 0 {
					return Err(refuse("it lasts so many whole minutes"));
				}
				change["appointment_segments"] = json!([WireSegment {
					duration_minutes: millis / 60_000,
					..segment.clone()
				}]);
			}
			// 3. moved, all that it reads with being read before
			let place = this.place().await?;
			let customers = this
				.customers(held.customer_id.into_iter().collect())
				.await?;
			let path = Self::path(action, Self::BOOKINGS, booking.as_str())?;
			let moved = this
				.write::<WireOne<WireBooking>>(
					action,
					Request::put(path),
					json!({ "booking": change }),
					&CallToken::mint(),
				)
				.await?;
			moved.item.read(customers.values().next(), &place)
		})
	}

	/// With its reason in the seller's own note, a booking having no other
	/// place for one.
	fn cancel(&self, booking: BookingId, cancellation: Cancellation) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let action = "cancel booking";
			let path = Self::path(action, Self::BOOKINGS, booking.as_str())?;
			let mut held = this.need_booking(action, &booking).await?;
			if held.is_canceled() {
				return OK;
			}
			// 1. the reason, so that a refused one leaves nothing half done
			if !cancellation.reason.is_empty() {
				let note = [
					held.seller_note.unwrap_or_default(),
					format!("Canceling: {}", cancellation.reason),
				]
				.into_iter()
				.filter(|part| !part.is_empty())
				.collect::<Vec<_>>()
				.join("\n");
				held = this
					.write::<WireOne<WireBooking>>(
						"note why",
						Request::put(path.as_str()),
						json!({ "booking": {
							"version": held.version,
							"seller_note": note,
						}}),
						&CallToken::mint(),
					)
					.await?
					.item;
			}
			// 2. and the booking
			this.write::<WireOne<WireBooking>>(
				action,
				Request::post(format!("{path}/cancel")),
				json!({ "booking_version": held.version }),
				&CallToken::mint(),
			)
			.await?;
			OK
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// One of several services is all of them, one after another.
	#[beet::test]
	fn spans_every_service() {
		let segments = serde_json::from_value::<Vec<WireSegment>>(json!([
			{
				"service_variation_id": "CUT",
				"duration_minutes": 30,
				"intermission_minutes": 10,
				"team_member_id": "WREN",
			},
			{
				"service_variation_id": "COLOR",
				"duration_minutes": 60,
				"team_member_id": "WREN",
			},
		]))
		.unwrap();
		WireSegment::length(&segments).xpect_eq(Duration::from_secs(100 * 60));
		WireSegment::people(&segments)
			.unwrap()
			.xpect_eq(vec![PractitionerId::parse("WREN").unwrap()]);
	}
}
