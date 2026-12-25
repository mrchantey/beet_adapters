//! 19. Stays: selling nights.
//!
//! The booking, its guest and its errors are [`Bookings`]' own.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

pub trait StayProvider: BookingProvider {
	fn units(&self) -> Reply<Vec<Unit>>;
	fn nights(&self, unit: UnitId, nights: DateRange) -> Reply<Vec<Night>>;
	/// Absolute values, so the same call twice is the same nights.
	fn set_nights(&self, updates: Vec<NightsUpdate>) -> Reply<NightsWrite>;
	fn book(&self, stay: NewStay, token: CallToken) -> Reply<Booking>;
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Unit {
	pub id: UnitId,
	pub name: SmolStr,
	pub rooms: u32,
	pub max_guests: u32,
}

/// One night, at the one rate the product's tag names.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Night {
	pub date: Date,
	/// 0 for a night off sale.
	pub rooms_left: u32,
	pub price: Option<Money>,
	pub min_nights: Option<u32>,
	pub max_nights: Option<u32>,
	pub no_arrival: bool,
	pub no_departure: bool,
}

/// Each `None` left as it is.
///
/// Whether a night is on sale is written and never a count, since a vendor's
/// count may or may not leave out the rooms already booked, and a guess wrong
/// by one sells a room twice.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct NightsUpdate {
	pub unit: UnitId,
	pub nights: DateRange,
	pub on_sale: Option<bool>,
	pub price: Option<Money>,
	pub min_nights: Option<u32>,
}

/// `Pending` is accepted and not yet true: read the nights to know.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
pub enum NightsWrite {
	Applied,
	Pending,
}

#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct NewStay {
	pub rooms: Vec<RoomStay>,
	pub adults: u32,
	pub children: u32,
	pub guest: BookFor,
	/// Where the guest lives, which some products book nobody without.
	#[serde(default)]
	pub home: Option<GuestHome>,
	/// `None` for the product's own price.
	pub total: Option<Money>,
	pub notice: Option<Notice>,
}

/// As much of an address as a register of guests asks for.
#[derive(Debug, Clone, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub struct GuestHome {
	/// Two letters by ISO 3166-1, ie `AU`.
	pub country: SmolStr,
	pub postcode: SmolStr,
}

contract_handle! {
	/// The nights a business sells.
	pub struct Stays(StayProvider, BookingAbility);
	fn units() -> Vec<Unit>;
	fn nights(unit: UnitId, nights: DateRange) -> Vec<Night>;
}

impl Stays {
	/// How many days before a stay another may have begun and still overlap it:
	/// a product lists bookings by the day they start.
	const LONGEST_STAY: i64 = 90;

	/// [`StayProvider::set_nights`], refused where nights are put on or off sale
	/// and the product cannot.
	pub fn set_nights(&self, updates: Vec<NightsUpdate>) -> Reply<NightsWrite> {
		let closes = updates.iter().any(|update| update.on_sale.is_some());
		match self.require(BookingAbility::CloseNights) {
			Err(err) if closes => Box::pin(async move { Err(err.into()) }),
			_ => self.provider.set_nights(updates),
		}
	}

	/// The nightly prices added up, without taxes and fees. `None` where a night
	/// is taken or a rule refuses the stay.
	pub async fn quote(&self, stay: RoomStay) -> Result<Option<Money>> {
		let (first, last) = stay.nights.to_days()?;
		// the day they leave too, for its rule
		let nights = self
			.provider
			.nights(stay.unit, DateRange::days(first, last.add_days(1))?)
			.await?;
		Self::total(&nights, first, last)
	}

	/// Book, then read the nights back for clashes.
	pub async fn book(
		&self,
		stay: NewStay,
		token: CallToken,
	) -> Result<Booked> {
		// refuse what is known to be refused
		if let BookFor::Known(_) = &stay.guest {
			self.require(BookingAbility::KnownGuests)?;
		}
		if stay.notice.is_some() {
			self.require(BookingAbility::ChooseNotice)?;
		}
		if stay.rooms.is_empty() {
			bevybail!("a stay is of at least one room");
		}
		for room in &stay.rooms {
			room.nights.to_days()?;
		}
		// book, once however often it is asked
		let provider = self.provider.clone();
		let reader: Arc<dyn BookingProvider> = self.provider.clone();
		let booking = CallReceipts::once(
			self.receipts.as_ref(),
			"stays/book",
			token,
			stay.clone(),
			move |token| provider.book(stay, token),
			|booking: &Booking| vec![booking.id.as_str().into()],
			move |ids| Booking::again(reader, ids),
		)
		.await?;
		// it is made, whatever becomes of the look
		let clashes = match self.clashes_of(&booking).await {
			Ok(clashes) => Some(clashes),
			Err(err) => {
				warn!("booked, and the nights would not be read back: {err}");
				None
			}
		};
		Booked { booking, clashes }.xok()
	}

	/// Those `booking` leaves too few rooms for, as the product now lists them.
	async fn clashes_of(&self, booking: &Booking) -> Result<Vec<BookingId>> {
		let Reserved::Stay { rooms, .. } = &booking.reserved else {
			bevybail!("booking `{}` holds no rooms", booking.id);
		};
		let mut days = Vec::new();
		for room in rooms {
			let (first, last) = room.nights.to_days()?;
			days.extend([first, last]);
		}
		let (Some(first), Some(last)) = (days.iter().min(), days.iter().max())
		else {
			return Vec::new().xok();
		};
		let range =
			DateRange::days(first.add_days(-Self::LONGEST_STAY), *last)?;
		let others = Booking::within(self.provider.clone(), range).await?;
		let units = self.provider.units().await?;
		Self::clashes(booking, &others, &units)
	}

	/// The `others` sharing a night of which more rooms are booked than there
	/// are.
	fn clashes(
		booking: &Booking,
		others: &[Booking],
		units: &[Unit],
	) -> Result<Vec<BookingId>> {
		let mut clashes = Vec::new();
		for (unit, night) in Self::room_nights(booking)? {
			let capacity = units
				.iter()
				.find(|item| item.id == unit)
				.map(|item| item.rooms as usize)
				.unwrap_or(1);
			let holds = |booking: &Booking| -> Result<usize> {
				Self::room_nights(booking)?
					.iter()
					.filter(|held| held.0 == unit && held.1 == night)
					.count()
					.xok()
			};
			let mut held = holds(booking)?;
			let mut sharing = Vec::new();
			for other in others.iter().filter(|other| {
				other.id != booking.id && other.status.holds_space()
			}) {
				let rooms = holds(other)?;
				if rooms > 0 {
					held += rooms;
					sharing.push(other.id.clone());
				}
			}
			if held > capacity {
				clashes.extend(sharing);
			}
		}
		clashes.sort();
		clashes.dedup();
		clashes.xok()
	}

	/// Each room of a booking on each of its nights, none for an appointment.
	fn room_nights(booking: &Booking) -> Result<Vec<(UnitId, Date)>> {
		let Reserved::Stay { rooms, .. } = &booking.reserved else {
			return Vec::new().xok();
		};
		let mut nights = Vec::new();
		for room in rooms {
			let (first, last) = room.nights.to_days()?;
			nights.extend(
				(0..=first.days_until(last))
					.map(|day| (room.unit.clone(), first.add_days(day))),
			);
		}
		nights.xok()
	}

	/// The price of every night from `first` through `last`, `None` where one is
	/// not for sale or a rule refuses.
	fn total(
		nights: &[Night],
		first: Date,
		last: Date,
	) -> Result<Option<Money>> {
		let count = first.days_until(last) + 1;
		let on = |date: Date| nights.iter().find(|night| night.date == date);
		// the rules of arriving, and of leaving the day after the last night
		let Some(arrival) = on(first) else {
			return None.xok();
		};
		if arrival.no_arrival
			|| arrival.min_nights.is_some_and(|min| count < min as i64)
			|| arrival.max_nights.is_some_and(|max| count > max as i64)
			|| on(last.add_days(1)).is_some_and(|night| night.no_departure)
		{
			return None.xok();
		}
		// each night's price
		let mut total = None::<Money>;
		for day in 0..count {
			let date = first.add_days(day);
			let Some(night) = on(date).filter(|night| night.rooms_left > 0)
			else {
				return None.xok();
			};
			let price = night.price.clone().ok_or_else(|| {
				bevyhow!("the night of {date} is for sale at no price")
			})?;
			total = match total {
				Some(total) => total.checked_add(price)?,
				None => price,
			}
			.xmap(Some);
		}
		total.xok()
	}
}

// ---- verbs ----

impl Contract for Stays {
	const PREFIX: &'static str = "stays";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<StaysUnits>("stays/units"),
			Verb::read::<StaysNights>("stays/nights"),
			Verb::read::<StaysQuote>("stays/quote"),
			Verb::shared::<StaysSetNights>("stays/set-nights")
				.shows(describe_nights),
			Verb::shared::<StaysBook>("stays/book").shows(describe_stay),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The homes, or kinds of room, for sale.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaysUnits(cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
	let units = Stays::of(&cx.caller).await?.units().await?;
	MediaBytes::serialize(MediaType::Json, &units)
}

/// What is left of a unit, its price and its rules, night by night.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaysNights(
	/// The unit's id.
	#[param(path)]
	unit: SmolStr,
	/// The first and last night, ie `2026-12-24/2026-12-31`.
	#[param]
	nights: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let nights = Stays::of(&cx.caller)
		.await?
		.nights(UnitId::parse(&unit)?, DateRange::parse(&nights)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &nights)
}

/// What a stay costs, without taxes and fees, `null` where it cannot be sold.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaysQuote(
	/// The unit's id.
	#[param(path)]
	unit: SmolStr,
	/// The first and last night, ie `2026-12-24/2026-12-31`, the guest leaving
	/// the day after.
	#[param]
	nights: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let total = Stays::of(&cx.caller)
		.await?
		.quote(RoomStay {
			unit: UnitId::parse(&unit)?,
			nights: DateRange::parse(&nights)?,
		})
		.await?;
	MediaBytes::serialize(MediaType::Json, &total)
}

/// What [`StaysSetNights`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaysSetNightsInput {
	pub updates: Vec<NightsUpdate>,
}

/// Change the price of nights, their shortest stay or whether they are on sale.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaysSetNights(
	cx: ActionContext<StaysSetNightsInput>,
) -> Result<MediaBytes> {
	let written = Stays::of(&cx.caller)
		.await?
		.set_nights(cx.input.updates)
		.await?;
	MediaBytes::serialize(MediaType::Json, &written)
}

/// What [`StaysBook`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaysBookInput {
	pub stay: NewStay,
	/// Names this act, so asking again books once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Book a stay, and name any other it leaves too few rooms for.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn StaysBook(
	cx: ActionContext<StaysBookInput>,
) -> Result<MediaBytes> {
	let stays = Stays::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let booked = stays.book(cx.input.stay, token).await?;
	MediaBytes::serialize(MediaType::Json, &booked)
}

/// Which units a call would change, by name, and on which nights, for whoever
/// is asked to consent to it.
async fn describe_nights(cx: ActionContext<Request>) -> Result<String> {
	let input = cx.input.body.into_json::<StaysSetNightsInput>().await?;
	let changed = input
		.updates
		.into_iter()
		.map(|update| RoomStay {
			unit: update.unit,
			nights: update.nights,
		})
		.collect::<Vec<_>>();
	rooms_line(&Stays::of(&cx.caller).await?, &changed).await
}

/// Whom a call would book in, where and for which nights.
async fn describe_stay(cx: ActionContext<Request>) -> Result<String> {
	let StaysBookInput { stay, .. } = cx.input.body.into_json().await?;
	let rooms = rooms_line(&Stays::of(&cx.caller).await?, &stay.rooms).await?;
	format!("{rooms}, for {}", stay.guest.line()).xok()
}

/// Each room by its unit's name and its nights.
async fn rooms_line(stays: &Stays, rooms: &[RoomStay]) -> Result<String> {
	let units = stays.units().await?;
	rooms
		.iter()
		.map(|room| {
			let unit = units
				.iter()
				.find(|unit| unit.id == room.unit)
				.ok_or_else(|| bevyhow!("there is no unit `{}`", room.unit))?;
			format!("`{}` on the nights {}", unit.name, room.nights).xok()
		})
		.collect::<Result<Vec<_>>>()?
		.join(", ")
		.xok()
}

#[cfg(test)]
mod test {
	use super::*;

	fn day(day: u32) -> Date { Date::from_civil(2026, 12, day).unwrap() }

	fn aud(minor_units: i64) -> Money {
		Money::from_minor_units(minor_units, Currency::parse("AUD").unwrap())
	}

	fn night(date: u32) -> Night {
		Night {
			date: day(date),
			rooms_left: 1,
			price: Some(aud(10_000)),
			min_nights: None,
			max_nights: None,
			no_arrival: false,
			no_departure: false,
		}
	}

	fn booking(id: &str, first: u32, last: u32) -> Booking {
		Booking {
			id: BookingId::parse(id).unwrap(),
			status: BookingStatus::Confirmed,
			reserved: Reserved::Stay {
				rooms: vec![RoomStay {
					unit: UnitId::parse("loft").unwrap(),
					nights: DateRange::days(day(first), day(last)).unwrap(),
				}],
				adults: 2,
				children: 0,
			},
			guest: default(),
			channel: None,
			total: None,
		}
	}

	#[beet::test]
	fn quotes() {
		let quote =
			|nights: &[Night]| Stays::total(nights, day(24), day(25)).unwrap();
		quote(&[night(24), night(25)]).xpect_eq(Some(aud(20_000)));
		// a night taken, or not answered for
		quote(&[night(24), Night {
			rooms_left: 0,
			..night(25)
		}])
		.xpect_none();
		quote(&[night(24)]).xpect_none();
		// too short a stay, and a day nobody may leave
		quote(&[
			Night {
				min_nights: Some(3),
				..night(24)
			},
			night(25),
		])
		.xpect_none();
		quote(&[night(24), night(25), Night {
			no_departure: true,
			..night(26)
		}])
		.xpect_none();
	}

	/// A stay shares a night with another only where neither has left, and
	/// clashes only where there is no room for both.
	#[beet::test]
	fn finds_clashes() {
		let made = booking("made", 24, 25);
		let others = [
			made.clone(),
			booking("before", 20, 23),
			booking("over", 23, 24),
			booking("after", 26, 27),
		];
		let loft = |rooms| {
			vec![Unit {
				id: UnitId::parse("loft").unwrap(),
				name: "Loft".into(),
				rooms,
				max_guests: 2,
			}]
		};
		Stays::clashes(&made, &others, &loft(1))
			.unwrap()
			.xpect_eq(vec![BookingId::parse("over").unwrap()]);
		Stays::clashes(&made, &others, &loft(2))
			.unwrap()
			.xpect_empty();
	}
}
