//! What Cloudbeds answers, by its
//! [schema](https://developers.cloudbeds.com/reference/about-pms-api), only the
//! fields read here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// An id or a count, each a string in some answers and a number in others.
#[derive(
	Debug, Default, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize,
)]
#[serde(from = "WireTextOr")]
pub(crate) struct WireText(pub SmolStr);

#[derive(Deserialize)]
#[serde(untagged)]
enum WireTextOr {
	Text(SmolStr),
	Number(i64),
}

impl From<WireTextOr> for WireText {
	fn from(value: WireTextOr) -> Self {
		match value {
			WireTextOr::Text(text) => text,
			WireTextOr::Number(number) => number.to_string().into(),
		}
		.xmap(Self)
	}
}

impl WireText {
	/// As a count, an empty one being none.
	fn count(&self) -> Result<u32> {
		match self.0.as_str() {
			"" => 0,
			text => text.parse()?,
		}
		.xok()
	}
}

/// An answer of one record, `None` where it has none.
#[derive(Deserialize)]
pub(crate) struct WireOne<T> {
	pub data: Option<T>,
}

/// An answer saying no more than that it was done.
#[derive(Deserialize)]
pub(crate) struct WireDone {}

/// An answer of a page of records, or of all where it is not paged.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WireList<T> {
	pub data: Vec<T>,
	/// How many there are over every page.
	#[serde(default)]
	total: Option<usize>,
}

impl<T> WireList<T> {
	/// How many a page holds, the most Cloudbeds allows.
	pub const PAGE: usize = 100;

	/// What `request` asks, of the page `page` names.
	pub fn page(
		request: Request,
		page: Option<&PageCursor>,
	) -> Result<(Request, usize)> {
		let number = match page {
			Some(page) => page.as_str().parse()?,
			None => 1,
		};
		let request = request
			.with_param("pageNumber", &number.to_string())
			.with_param("pageSize", &Self::PAGE.to_string());
		(request, number).xok()
	}

	/// A page of what `func` makes of each record, `None` leaving it out.
	pub fn paged<O>(
		self,
		number: usize,
		func: impl Fn(T) -> Result<Option<O>>,
	) -> Result<Paged<O>> {
		let has_more = match self.total {
			Some(total) => !self.data.is_empty() && number * Self::PAGE < total,
			None => self.data.len() == Self::PAGE,
		};
		Paged {
			next: has_more.then(|| PageCursor::new((number + 1).to_string())),
			items: self
				.data
				.into_iter()
				.filter_map(|record| func(record).transpose())
				.collect::<Result<Vec<_>>>()?,
		}
		.xok()
	}
}

/// A property as `getHotels` lists it.
#[derive(Clone, Deserialize)]
pub(crate) struct WireProperty {
	#[serde(rename = "propertyID")]
	pub property_id: WireText,
	#[serde(rename = "propertyName")]
	pub property_name: SmolStr,
	#[serde(rename = "propertyCurrency", default)]
	pub currency: Vec<WireCurrency>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct WireCurrency {
	#[serde(rename = "currencyCode")]
	pub code: SmolStr,
}

/// A reservation, as `getReservations` lists one and `getReservation` answers
/// it, which name a few fields differently.
#[derive(Clone, Deserialize)]
pub(crate) struct WireReservation {
	#[serde(rename = "reservationID")]
	pub reservation_id: WireText,
	pub status: SmolStr,
	#[serde(rename = "sourceID", default)]
	source_id: Option<SmolStr>,
	#[serde(rename = "sourceName", default)]
	source_name: Option<SmolStr>,
	/// Its name again, in an answer of one reservation.
	#[serde(default)]
	source: Option<SmolStr>,
	#[serde(rename = "guestName", default)]
	guest_name: Option<SmolStr>,
	#[serde(rename = "guestList", default)]
	guests: WireGuests,
	#[serde(rename = "startDate", default)]
	start: Option<WireDay>,
	#[serde(rename = "endDate", default)]
	end: Option<WireDay>,
	#[serde(default)]
	total: Option<Decimal>,
	/// Every room, in a list asked for them.
	#[serde(default)]
	rooms: Vec<WireRoom>,
	/// Every room of one asked for alone, in two halves.
	#[serde(default)]
	assigned: Vec<WireRoom>,
	#[serde(default)]
	unassigned: Vec<WireRoom>,
}

/// One room of a reservation, or one part of a stay split between several,
/// which share a sub reservation.
#[derive(Clone, Deserialize)]
pub(crate) struct WireRoom {
	#[serde(rename = "roomTypeID")]
	pub room_type_id: WireText,
	#[serde(rename = "subReservationID", default)]
	pub sub_reservation_id: WireText,
	#[serde(default)]
	pub adults: WireText,
	#[serde(default)]
	pub children: WireText,
	/// When it is taken, in a list.
	#[serde(rename = "roomCheckIn", default)]
	check_in: Option<WireDay>,
	#[serde(rename = "roomCheckOut", default)]
	check_out: Option<WireDay>,
	/// When it is taken, in an answer of one reservation.
	#[serde(rename = "startDate", default)]
	start: Option<WireDay>,
	#[serde(rename = "endDate", default)]
	end: Option<WireDay>,
	#[serde(rename = "roomStatus", default)]
	status: Option<SmolStr>,
}

/// A day as `2026-12-24`, whatever time follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "SmolStr")]
pub(crate) struct WireDay(pub Date);

impl TryFrom<SmolStr> for WireDay {
	type Error = String;
	fn try_from(text: SmolStr) -> std::result::Result<Self, String> {
		let day = text.split([' ', 'T']).next().unwrap_or_default();
		match Date::parse(day) {
			Ok(day) => Ok(Self(day)),
			Err(err) => Err(err.to_string()),
		}
	}
}

/// The guests of a reservation by id, an empty map being written as a list,
/// and a list of reservations being let write `null`.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum WireGuests {
	Map(BTreeMap<SmolStr, WireGuest>),
	Empty([(); 0]),
	Null(()),
}

impl Default for WireGuests {
	fn default() -> Self { Self::Map(default()) }
}

#[derive(Clone, Deserialize)]
pub(crate) struct WireGuest {
	#[serde(rename = "guestEmail", default)]
	email: Option<SmolStr>,
	#[serde(rename = "guestPhone", default)]
	phone: Option<SmolStr>,
	#[serde(rename = "guestCellPhone", default)]
	cell_phone: Option<SmolStr>,
	#[serde(rename = "isMainGuest", default)]
	is_main: Option<bool>,
	#[serde(rename = "isAnonymized", default)]
	is_anonymized: Option<bool>,
}

impl WireReservation {
	/// What a status is called where it is written.
	pub const CONFIRMED: &'static str = "confirmed";
	pub const CANCELED: &'static str = "canceled";
	/// Waiting for the property to confirm.
	pub const REQUESTED: &'static str = "not_confirmed";

	pub fn id(&self) -> Result<BookingId> {
		BookingId::parse(&self.reservation_id.0)
	}

	/// Where it was made, a source of the property's own being none. A channel's
	/// id is told by how it begins.
	pub fn channel(&self) -> Option<SmolStr> {
		let id = self.source_id.as_ref()?;
		id.starts_with("ss-").then(|| {
			[&self.source_name, &self.source]
				.into_iter()
				.flatten()
				.find(|name| !name.is_empty())
				.unwrap_or(id)
				.clone()
		})
	}

	/// Every room still held, in the one order both answers can be put in.
	pub fn rooms(&self) -> Vec<WireRoom> {
		let mut rooms = match self.rooms.is_empty() {
			true => [self.assigned.clone(), self.unassigned.clone()].concat(),
			false => self.rooms.clone(),
		};
		// one taken out of a reservation that stands
		if self.status != Self::CANCELED {
			rooms.retain(|room| room.status.as_deref() != Some("cancelled"));
		}
		for room in &mut rooms {
			room.start = room.check_in.or(room.start).or(self.start);
			room.end = room.check_out.or(room.end).or(self.end);
		}
		rooms.sort_by(|left, right| {
			let key = |room: &WireRoom| {
				let id = room.sub_reservation_id.clone();
				(id, room.start.map(|day| day.0), room.room_type_id.clone())
			};
			key(left).cmp(&key(right))
		});
		rooms
	}

	/// As the contract has it, its total in `currency`, which a list leaves
	/// out with the total itself.
	pub fn read(self, currency: Option<Currency>) -> Result<Booking> {
		let rooms = self.rooms();
		// a stay split between rooms has the same guests in each
		let mut counted = HashSet::<WireText>::default();
		let (mut adults, mut children) = (0, 0);
		for room in &rooms {
			if counted.insert(room.sub_reservation_id.clone()) {
				adults += room.adults.count()?;
				children += room.children.count()?;
			}
		}
		Booking {
			id: self.id()?,
			status: match self.status.as_str() {
				Self::REQUESTED => BookingStatus::Requested { until: None },
				Self::CONFIRMED => BookingStatus::Confirmed,
				Self::CANCELED => BookingStatus::Canceled,
				"checked_in" => BookingStatus::Started,
				"checked_out" => BookingStatus::Finished,
				"no_show" => BookingStatus::NoShow,
				_ => BookingStatus::Unknown(self.status.clone()),
			},
			reserved: Reserved::Stay {
				rooms: rooms
					.iter()
					.map(WireRoom::read)
					.collect::<Result<Vec<_>>>()?,
				adults,
				children,
			},
			channel: self.channel(),
			total: match (currency, self.total) {
				(Some(currency), Some(total)) => {
					total.to_money(currency)?.xsome()
				}
				_ => None,
			},
			guest: self.guest()?,
		}
		.xok()
	}

	/// The main guest, nothing being left of one whose details were removed.
	fn guest(self) -> Result<Guest> {
		let filled =
			|text: Option<SmolStr>| text.filter(|text| !text.is_empty());
		let WireGuests::Map(guests) = self.guests else {
			return Guest {
				name: filled(self.guest_name),
				..default()
			}
			.xok();
		};
		let is_only = guests.len() == 1;
		let Some((id, guest)) = guests
			.into_iter()
			.find(|(_, guest)| guest.is_main == Some(true) || is_only)
		else {
			return Guest {
				name: filled(self.guest_name),
				..default()
			}
			.xok();
		};
		let contact = ContactId::parse(&id)?.xsome();
		if guest.is_anonymized == Some(true) {
			return Guest {
				contact,
				..default()
			}
			.xok();
		}
		Guest {
			contact,
			name: filled(self.guest_name),
			email: filled(guest.email),
			phone: filled(guest.phone).or(filled(guest.cell_phone)),
		}
		.xok()
	}
}

impl WireRoom {
	/// The unit being the room type, since a guest is sold no room in
	/// particular.
	fn read(&self) -> Result<RoomStay> {
		RoomStay {
			unit: UnitId::parse(&self.room_type_id.0)?,
			nights: self.nights()?,
		}
		.xok()
	}

	/// From the first night through the last, a stay of the day alone holding
	/// that day.
	pub fn nights(&self) -> Result<DateRange> {
		let (Some(WireDay(start)), Some(WireDay(end))) = (self.start, self.end)
		else {
			bevybail!(
				"sub reservation `{}` has no dates",
				self.sub_reservation_id.0
			);
		};
		DateRange::days(start, end.add_days(-1).max(start))
	}
}

/// A reservation as `getReservationsWithRateDetails` lists it, which alone
/// dates a change in UTC and tells the rate of each room.
#[derive(Deserialize)]
pub(crate) struct WireChangedReservation {
	#[serde(rename = "reservationID")]
	pub reservation_id: WireText,
	#[serde(rename = "dateModifiedUTC")]
	modified: SmolStr,
	#[serde(default)]
	pub rooms: Vec<WireRatedRoom>,
}

/// A room and the rate it is booked at.
#[derive(Deserialize)]
pub(crate) struct WireRatedRoom {
	#[serde(rename = "subReservationID")]
	pub sub_reservation_id: WireText,
	#[serde(rename = "rateID", default)]
	pub rate_id: Option<WireText>,
}

impl WireChangedReservation {
	/// How Cloudbeds writes `time`, ie `2026-12-24 09:30:00`.
	pub fn write_time(time: Timestamp) -> String {
		time.format_iso8601_secs()
			.replace('T', " ")
			.trim_end_matches('Z')
			.into()
	}

	/// When it changed, written as [`write_time`](Self::write_time) or as RFC
	/// 3339 writes one.
	pub fn modified(&self) -> Result<Timestamp> {
		let text = self.modified.replace(' ', "T");
		Timestamp::parse_rfc3339(&text)
			.or_else(|| Timestamp::parse_rfc3339(&format!("{text}Z")))
			.ok_or_else(|| {
				bevyhow!(
					"reservation `{}` changed at `{}`, which is no time",
					self.reservation_id.0,
					self.modified
				)
			})
	}
}

/// What `postReservation` answers.
#[derive(Deserialize)]
pub(crate) struct WireBooked {
	#[serde(rename = "reservationID")]
	pub reservation_id: WireText,
	pub status: SmolStr,
	#[serde(rename = "guestID", default)]
	pub guest_id: Option<WireText>,
	#[serde(rename = "grandTotal", default)]
	pub total: Option<Decimal>,
}

/// A kind of room, or of bed in a shared one.
#[derive(Deserialize)]
pub(crate) struct WireRoomType {
	#[serde(rename = "roomTypeID")]
	room_type_id: WireText,
	#[serde(rename = "roomTypeName")]
	name: SmolStr,
	#[serde(rename = "maxGuests")]
	max_guests: u32,
	#[serde(rename = "roomTypeUnits")]
	units: u32,
	#[serde(rename = "roomTypeUnitDormBeds", default)]
	beds: Option<u32>,
	#[serde(rename = "isPrivate", default = "WireRoomType::is_private")]
	is_private: bool,
}

impl WireRoomType {
	fn is_private() -> bool { true }

	/// A shared room sells its beds.
	pub fn read(self) -> Result<Unit> {
		Unit {
			id: UnitId::parse(&self.room_type_id.0)?,
			name: self.name,
			rooms: match self.beds {
				Some(beds) if !self.is_private => beds.max(self.units),
				_ => self.units,
			},
			max_guests: self.max_guests,
		}
		.xok()
	}
}

/// One room type at one rate.
#[derive(Clone, Deserialize)]
pub(crate) struct WireRate {
	#[serde(rename = "rateID")]
	pub rate_id: WireText,
	#[serde(rename = "isDerived", default)]
	pub is_derived: bool,
	/// Absent for a room type's base rate, as are both names.
	#[serde(rename = "ratePlanID", default)]
	plan_id: Option<WireText>,
	#[serde(rename = "ratePlanNamePublic", default)]
	public_name: Option<SmolStr>,
	#[serde(rename = "ratePlanNamePrivate", default)]
	private_name: Option<SmolStr>,
	#[serde(rename = "roomRateDetailed", default)]
	pub nights: Option<Vec<WireNight>>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct WireNight {
	pub date: WireDay,
	#[serde(rename = "rateBase", default)]
	price: Option<Decimal>,
	#[serde(rename = "roomsAvailable", default)]
	rooms: i64,
	#[serde(rename = "closedToArrival", default)]
	no_arrival: bool,
	#[serde(rename = "closedToDeparture", default)]
	no_departure: bool,
	#[serde(default)]
	blocked: bool,
	#[serde(rename = "minLos", default)]
	min_nights: Option<u32>,
	#[serde(rename = "maxLos", default)]
	max_nights: Option<u32>,
}

impl WireRate {
	/// Whether it is the one a tag names, the base rate being named by nothing.
	pub fn is_named(&self, rate: Option<&SmolStr>) -> bool {
		let plan = self.plan_id.as_ref().filter(|id| !id.0.is_empty());
		match rate {
			None => plan.is_none(),
			Some(rate) => {
				plan.is_some_and(|plan| plan.0 == *rate)
					|| [&self.private_name, &self.public_name]
						.into_iter()
						.any(|name| name.as_ref() == Some(rate))
			}
		}
	}

	pub fn name(&self) -> SmolStr {
		[&self.private_name, &self.public_name]
			.into_iter()
			.flatten()
			.find(|name| !name.is_empty())
			.cloned()
			.unwrap_or_else(|| "the base rate".into())
	}
}

impl WireNight {
	pub fn is_for_sale(&self) -> bool { !self.blocked && self.rooms > 0 }

	/// A stay of one night or more, and of zero or fewer, are how Cloudbeds
	/// writes no rule at all. A price of nothing with no room left may be no
	/// price set, so it is read as none.
	pub fn read(&self, currency: Currency) -> Result<Night> {
		Night {
			date: self.date.0,
			rooms_left: match self.is_for_sale() {
				true => self.rooms.try_into()?,
				false => 0,
			},
			price: self
				.price
				.filter(|price| self.rooms > 0 || *price != Decimal::default())
				.map(|price| price.to_money(currency))
				.transpose()?,
			min_nights: self.min_nights.filter(|nights| *nights > 1),
			max_nights: self.max_nights.filter(|nights| *nights > 0),
			no_arrival: self.no_arrival,
			no_departure: self.no_departure,
		}
		.xok()
	}

	/// A night the rate does not reach, which is not for sale at it.
	pub fn absent(date: Date) -> Night {
		Night {
			date,
			rooms_left: 0,
			price: None,
			min_nights: None,
			max_nights: None,
			no_arrival: false,
			no_departure: false,
		}
	}
}

/// What `patchRate` answers, the write itself being done later.
#[derive(Deserialize)]
pub(crate) struct WireRateWrite {
	#[serde(rename = "jobReferenceID")]
	pub job: WireText,
}

/// How a write of rates went.
#[derive(Deserialize)]
pub(crate) struct WireRateJob {
	pub status: SmolStr,
	#[serde(default)]
	pub updates: Vec<WireRateUpdate>,
}

#[derive(Deserialize)]
pub(crate) struct WireRateUpdate {
	#[serde(rename = "rateID")]
	pub rate_id: WireText,
	#[serde(default)]
	action: SmolStr,
	#[serde(rename = "startDate")]
	pub start: WireDay,
	#[serde(rename = "endDate")]
	pub end: WireDay,
	#[serde(default)]
	message: Option<String>,
	/// Present on one the job made of itself, which nobody asked for.
	#[serde(default)]
	origin: Option<SmolStr>,
	#[serde(default)]
	skipped: Option<Vec<WireSkipped>>,
}

#[derive(Deserialize)]
struct WireSkipped {
	field: SmolStr,
	#[serde(default)]
	reason: SmolStr,
}

impl WireRateUpdate {
	/// Why any of what was asked was not written, `None` where all of it was.
	pub fn refusal(&self) -> Option<String> {
		if self.origin.is_some() {
			return None;
		}
		if self.action == "error" {
			return self
				.message
				.clone()
				.filter(|message| !message.is_empty())
				.unwrap_or_else(|| "Cloudbeds gave no reason".into())
				.xsome();
		}
		self.skipped
			.as_ref()
			.filter(|skipped| !skipped.is_empty())
			.map(|skipped| {
				skipped
					.iter()
					.map(|skipped| {
						format!(
							"its {} was left as it was: {}",
							skipped.field, skipped.reason
						)
					})
					.collect::<Vec<_>>()
					.join(", ")
			})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each is nullable in the schema of `getReservations`.
	#[beet::test]
	fn reads_null_guests() {
		for guests in [
			serde_json::json!(null),
			serde_json::json!({
				"1": { "isMainGuest": null, "isAnonymized": null }
			}),
		] {
			serde_json::from_value::<WireReservation>(serde_json::json!({
				"reservationID": "1",
				"status": "confirmed",
				"guestName": "Wren Hill",
				"guestList": guests,
			}))
			.unwrap()
			.read(None)
			.unwrap()
			.guest
			.name
			.xpect_eq(Some("Wren Hill".into()));
		}
	}
}
