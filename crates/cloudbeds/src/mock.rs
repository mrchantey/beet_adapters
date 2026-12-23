//! [`MockCloudbeds`], a property at Cloudbeds, and the suites run over it.
//!
//! Written from Cloudbeds' own
//! [schema of v1.3](https://developers.cloudbeds.com/reference/about-pms-api),
//! and from its guides to
//! [errors](https://developers.cloudbeds.com/docs/common-api-errors-in-progress),
//! [reservations](https://developers.cloudbeds.com/docs/reservation-faqs),
//! [rates](https://developers.cloudbeds.com/docs/revenue-management-system-rms)
//! and [webhooks](https://developers.cloudbeds.com/docs/webhooks-1).
//!
//! Neither says how a list is spelled in a form beyond "the correct indexes",
//! nor how a refusal of a missing record or field is worded: both are assumed
//! here, as `rooms[0][roomTypeID]` and in plain words.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

const PROPERTY: &str = "12345";
const DOUBLE: &str = "4001";
const TWIN: &str = "4002";
/// Sold at two plans beside its base rate.
const LOFT: &str = "4003";
/// How many reservations make three pages of a hundred.
const MANY: usize = 205;
/// One of the reservations of March, for each thing that is told of one.
const CANCELED: usize = 4;
const REQUESTED: [usize; 2] = [5, 6];
const FROM_CHANNEL: usize = 7;
const SPLIT: usize = 8;
/// The one of the first of April, and the one taking the last twin.
const APRIL: usize = MANY + 1;
const TAKEN: usize = MANY + 2;
/// The first day no rate is priced for, unless one is written.
const UNPRICED: (i64, u32, u32) = (2029, 1, 1);
/// The words of `getRatePlans` for a window holding no priced night, by
/// [its schema](https://developers.cloudbeds.com/reference/get_getrateplans-2).
const NO_RATE: &str = "We are sorry but we could not accommodate your request. \
	No rate found. Please verify roomTypeID or choose fewer number of guests.";

/// A clone is the same property.
#[derive(Clone)]
struct MockCloudbeds(Arc<Mutex<MockProperty>>);

struct MockProperty {
	reservations: Vec<MockReservation>,
	/// What was written of a rate's night.
	rates: HashMap<(String, Date), MockNight>,
	jobs: Vec<Json>,
	/// The reservation of each email to a guest.
	emails: Vec<String>,
	/// Each reservation's notes.
	notes: Vec<(String, String)>,
	/// Each subscription as it was asked for.
	webhooks: Vec<MockWebhook>,
}

#[derive(Clone)]
struct MockReservation {
	id: String,
	status: String,
	source: (&'static str, &'static str),
	first_name: String,
	last_name: String,
	email: String,
	phone: String,
	total: Decimal,
	rooms: Vec<MockRoom>,
	is_deleted: bool,
	/// In UTC.
	modified: Timestamp,
}

#[derive(Clone)]
struct MockRoom {
	sub_id: String,
	room_type: String,
	start: Date,
	/// The day they leave.
	end: Date,
	adults: u32,
	children: u32,
	is_assigned: bool,
	/// The id of the rate it is booked at.
	rate: String,
}

#[derive(Clone)]
struct MockNight {
	rate: Decimal,
	min: u32,
	max: u32,
	is_blocked: bool,
}

#[derive(Clone)]
struct MockWebhook {
	id: String,
	object: String,
	action: String,
	endpoint: String,
	header: (String, String),
}

/// What a refusal says, each being a `200`.
struct Refused(String);

type Answer = std::result::Result<Json, Refused>;

fn refused(message: impl Into<String>) -> Refused { Refused(message.into()) }

/// What a request asks, from its query or its form.
struct Asked(RequestParts);

impl Asked {
	fn read(parts: &RequestParts, body: &[u8]) -> Self {
		let is_form = parts
			.headers
			.first_raw("content-type")
			.is_some_and(|kind| kind.contains("x-www-form-urlencoded"));
		match is_form {
			true => {
				Request::get("form")
					.with_query_string(&String::from_utf8_lossy(body))
					.into_parts()
					.0
			}
			false => parts.clone(),
		}
		.xmap(Self)
	}

	fn find(&self, name: &str) -> Option<String> {
		self.0.get_param(name).map(str::to_string)
	}

	fn need(&self, name: &str) -> std::result::Result<String, Refused> {
		self.find(name)
			.filter(|value| !value.is_empty())
			.ok_or_else(|| refused(format!("Parameter {name} is required")))
	}

	fn day(&self, name: &str) -> std::result::Result<Date, Refused> {
		Date::parse(&self.need(name)?)
			.map_err(|_| refused(format!("Parameter {name} is invalid")))
	}

	fn is(&self, name: &str) -> bool {
		self.find(name).as_deref() == Some("true")
	}

	/// The index of each entry of the list `name`, by the field `key` of it.
	fn entries(&self, name: &str, key: &str) -> Vec<usize> {
		(0..)
			.take_while(|index| {
				self.find(&format!("{name}[{index}][{key}]")).is_some()
			})
			.collect()
	}

	fn number(&self, name: &str) -> std::result::Result<u32, Refused> {
		self.need(name)?
			.parse()
			.map_err(|_| refused(format!("Parameter {name} is invalid")))
	}
}

impl MockReservation {
	/// Its days, a split stay having several rooms in turn.
	fn dates(&self) -> (Date, Date) {
		let start = self.rooms.iter().map(|room| room.start).min();
		let end = self.rooms.iter().map(|room| room.end).max();
		(start.unwrap(), end.unwrap())
	}

	fn guest_id(&self) -> String { format!("7{}", self.id) }

	fn guest_name(&self) -> String {
		format!("{} {}", self.first_name, self.last_name)
	}

	fn guests(&self) -> Json {
		json!({
			self.guest_id(): {
				"guestID": self.guest_id(),
				"guestFirstName": self.first_name,
				"guestLastName": self.last_name,
				"guestEmail": self.email,
				"guestPhone": self.phone,
				"guestCellPhone": "",
				"isAnonymized": false,
				"isMainGuest": true,
			}
		})
	}

	fn count(&self, count: impl Fn(&MockRoom) -> u32) -> String {
		let mut counted = Vec::new();
		let mut sum = 0;
		for room in &self.rooms {
			if !counted.contains(&&room.sub_id) {
				counted.push(&room.sub_id);
				sum += count(room);
			}
		}
		sum.to_string()
	}

	/// As `getReservations` lists it.
	fn listed(&self, asked: &Asked) -> Json {
		let (start, end) = self.dates();
		let mut body = json!({
			"propertyID": PROPERTY,
			"reservationID": self.id,
			"dateCreated": "2026-12-01 09:00:00",
			"dateModified": "2026-12-01 09:00:00",
			"status": self.status,
			"guestID": self.guest_id(),
			"profileID": self.guest_id(),
			"guestName": self.guest_name(),
			"startDate": start.to_string(),
			"endDate": end.to_string(),
			"adults": self.count(|room| room.adults),
			"children": self.count(|room| room.children),
			"balance": 0,
			"sourceName": self.source.1,
			"sourceID": self.source.0,
			"thirdPartyIdentifier": "",
			"origin": self.source.1,
		});
		if asked.is("includeGuestsDetails") {
			body["guestList"] = self.guests();
			// its schema lets a list hold no flag
			body["guestList"][self.guest_id()]["isAnonymized"] = Json::Null;
		}
		if asked.is("includeAllRooms") {
			body["rooms"] = self
				.rooms
				.iter()
				.map(|room| {
					json!({
						"roomTypeID": room.room_type,
						"roomTypeName": "Room",
						"subReservationID": room.sub_id,
						"adults": room.adults.to_string(),
						"children": room.children.to_string(),
						"roomID": null,
						"roomCheckIn": room.start.to_string(),
						"roomCheckOut": room.end.to_string(),
						"roomStatus": match self.status.as_str() {
							"canceled" => "cancelled",
							_ => "not_checked_in",
						},
					})
				})
				.collect();
		}
		body
	}

	/// As `getReservation` answers it.
	fn whole(&self) -> Json {
		let (start, end) = self.dates();
		let rooms = |is_assigned: bool| {
			self.rooms
				.iter()
				.filter(|room| room.is_assigned == is_assigned)
				.map(|room| {
					json!({
						"roomTypeName": "Room",
						"roomTypeIsVirtual": false,
						"roomTypeID": room.room_type,
						"subReservationID": room.sub_id,
						"startDate": room.start.to_string(),
						"endDate": room.end.to_string(),
						"adults": room.adults.to_string(),
						"children": room.children.to_string(),
						"dailyRates": [],
						"roomTotal": self.total.to_string(),
					})
				})
				.collect::<Vec<_>>()
		};
		json!({
			"propertyID": PROPERTY,
			"guestName": self.guest_name(),
			"guestEmail": self.email,
			"isAnonymized": false,
			"guestList": self.guests(),
			"reservationID": self.id,
			"dateCreated": "2026-12-01 09:00:00",
			"dateModified": "2026-12-01 09:00:00",
			"source": self.source.1,
			"sourceID": self.source.0,
			"thirdPartyIdentifier": null,
			"status": self.status,
			"total": self.total,
			"balance": self.total,
			"assigned": rooms(true),
			"unassigned": rooms(false),
			"cardsOnFile": [],
			"customFields": [],
			"startDate": start.to_string(),
			"endDate": end.to_string(),
			"origin": self.source.1,
		})
	}
}

impl Default for MockCloudbeds {
	/// A property with a reservation for every state one may be in.
	fn default() -> Self {
		let reservations = (1..=TAKEN)
			.map(|index| {
				let day = match index {
					APRIL => Date::from_civil(2027, 4, 1),
					TAKEN => Date::from_civil(2027, 6, 1),
					_ => Date::from_civil(2027, 3, (index % 31 + 1) as u32),
				}
				.unwrap();
				let id = Self::id(index);
				let room = MockRoom {
					sub_id: id.clone(),
					room_type: match index {
						TAKEN => TWIN,
						_ => DOUBLE,
					}
					.into(),
					start: day,
					end: day.add_days(2),
					adults: 2,
					children: 1,
					is_assigned: index % 2 == 0,
					rate: MockProperty::base_rate(match index {
						TAKEN => TWIN,
						_ => DOUBLE,
					}),
				};
				MockReservation {
					status: match index {
						CANCELED => "canceled",
						index if REQUESTED.contains(&index) => "not_confirmed",
						_ => "confirmed",
					}
					.into(),
					source: match index {
						FROM_CHANNEL => ("ss-9-0", "Booking.com"),
						_ => ("s-1", "Website"),
					},
					first_name: "Wren".into(),
					last_name: format!("Hill{index}"),
					email: format!("wren{index}@example.com"),
					phone: "5550 1234".into(),
					total: Decimal::parse("241.8").unwrap(),
					rooms: match index {
						SPLIT => vec![room.clone(), MockRoom {
							room_type: TWIN.into(),
							start: room.end,
							end: room.end.add_days(1),
							is_assigned: false,
							rate: MockProperty::base_rate(TWIN),
							..room
						}],
						_ => vec![room],
					},
					is_deleted: false,
					modified: Timestamp::now()
						- Duration::from_secs(index as u64 * 60 * 60),
					id,
				}
			})
			.collect();
		Self(Arc::new(Mutex::new(MockProperty {
			reservations,
			rates: default(),
			jobs: default(),
			emails: default(),
			notes: default(),
			webhooks: default(),
		})))
	}
}

impl MockCloudbeds {
	fn id(index: usize) -> String { format!("884565856{index:03}") }

	fn property(&self) -> MutexGuard<'_, MockProperty> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn respond(body: &Json) -> Response {
		Response::from_status_body(
			StatusCode::OK,
			body.to_string(),
			MediaType::Json,
		)
	}

	fn refusal(message: &str) -> Response {
		Self::respond(&json!({ "success": false, "message": message }))
	}

	/// By the errors page, the one refusal of a key.
	fn denied() -> Response {
		Response::from_status_body(
			StatusCode::UNAUTHORIZED,
			json!({
				"error": "access_denied",
				"message": "The resource owner or authorization server denied \
							the request.",
			})
			.to_string(),
			MediaType::Json,
		)
	}

	/// A delivery of `event` about `property`, by the webhooks page's example.
	fn delivery(property: Json, secret: &str) -> Request {
		Request::post("changes/hook/cloudbeds")
			.with_header_raw(CloudbedsHook::HEADER, secret)
			.with_header_raw("content-type", "application/json")
			.with_body(
				json!({
					"version": "1.0",
					"timestamp": 1611758157.431234,
					"event": "reservation/status_changed",
					"propertyID": property,
					"reservationID": "31415926",
					"status": "confirmed",
				})
				.to_string(),
			)
	}
}

impl MockProperty {
	/// Each room type: its name, how many there are and the rates it sells at,
	/// by id, plan and whether each follows the first.
	const ROOM_TYPES: [(
		&'static str,
		&'static str,
		u32,
		&'static [(&'static str, Option<&'static str>, bool)],
	); 3] = [
		(DOUBLE, "Double", 2, &[("456664", None, false)]),
		(TWIN, "Twin", 1, &[("456665", None, false)]),
		(LOFT, "Loft", 1, &[
			("456666", None, false),
			("456667", Some("Weekly"), false),
			("456668", Some("Non-refundable"), true),
		]),
	];

	fn units(room_type: &str) -> std::result::Result<u32, Refused> {
		Self::ROOM_TYPES
			.iter()
			.find(|held| held.0 == room_type)
			.map(|held| held.2)
			.ok_or_else(|| refused("Room type not found"))
	}

	/// The rate a room is priced at where none is named.
	fn base_rate(room_type: &str) -> String {
		Self::ROOM_TYPES
			.iter()
			.find(|held| held.0 == room_type)
			.map(|held| held.3[0].0.to_string())
			.unwrap_or_default()
	}

	/// How many rooms of a type are left, by the reservations alone.
	fn left(&self, room_type: &str, date: Date) -> u32 {
		let held = self
			.reservations
			.iter()
			.filter(|held| held.status != "canceled" && !held.is_deleted)
			.flat_map(|held| &held.rooms)
			.filter(|room| {
				room.room_type == room_type
					&& (room.start..room.end).contains(&date)
			})
			.count() as u32;
		Self::units(room_type)
			.unwrap_or_default()
			.saturating_sub(held)
	}

	fn night(&self, rate: &str, date: Date) -> MockNight {
		self.rates
			.get(&(rate.to_string(), date))
			.cloned()
			.unwrap_or_else(|| MockNight {
				rate: Decimal::parse("120.9").unwrap(),
				min: 1,
				max: 0,
				is_blocked: false,
			})
	}

	/// The page asked for, and the counts beside it.
	fn page(asked: &Asked, default: usize, rows: Vec<Json>) -> Answer {
		let number = |name: &str, otherwise: usize| {
			asked
				.find(name)
				.and_then(|number| number.parse().ok())
				.unwrap_or(otherwise)
		};
		let size = number("pageSize", default).min(100);
		let total = rows.len();
		let data = rows
			.into_iter()
			.skip((number("pageNumber", 1) - 1) * size)
			.take(size)
			.collect::<Vec<_>>();
		Ok(json!({
			"success": true,
			"count": data.len(),
			"total": total,
			"data": data,
		}))
	}

	fn find(
		&mut self,
		id: &str,
	) -> std::result::Result<&mut MockReservation, Refused> {
		self.reservations
			.iter_mut()
			.find(|held| held.id == id && !held.is_deleted)
			.ok_or_else(|| refused("Reservation not found"))
	}

	fn answer(
		&mut self,
		parts: &RequestParts,
		body: &[u8],
	) -> std::result::Result<Json, Refused> {
		let asked = Asked::read(parts, body);
		let action = parts.path().last().cloned().unwrap_or_default();
		// each names its property, however it calls it, but for the one with no
		// field for it
		let property = asked
			.find("propertyID")
			.or_else(|| asked.find("propertyIDs"))
			.or_else(|| {
				parts.headers.first_raw("x-property-id").map(str::to_string)
			});
		if action != "getHotels" && property.as_deref() != Some(PROPERTY) {
			return Err(refused(
				"None of the included property id's match the access_token \
				 user's property id",
			));
		}
		match (parts.method(), action.as_str()) {
			(HttpMethod::Get, "getHotels") => {
				Self::page(&asked, 20, vec![json!({
					"propertyID": PROPERTY,
					"organizationID": "1",
					"propertyName": "Hill House",
					"propertyTimezone": "America/Los_Angeles",
					"propertyCurrency": [{
						"currencyCode": "USD",
						"currencySymbol": "$",
						"currencyPosition": "before",
					}],
				})])
			}
			(HttpMethod::Get, "getRoomTypes") => {
				let rows = Self::ROOM_TYPES
					.iter()
					.map(|(id, name, units, _)| {
						json!({
							"roomTypeID": id,
							"propertyID": PROPERTY,
							"roomTypeName": name,
							"isPrivate": true,
							"maxGuests": 3,
							"roomTypeUnits": units,
							"roomTypeUnitDormBeds": null,
						})
					})
					.collect();
				Self::page(&asked, 20, rows)
			}
			(HttpMethod::Get, "getReservations") => {
				let days =
					asked.day("checkInFrom")?..=asked.day("checkInTo")?;
				let rows = self
					.reservations
					.iter()
					.filter(|held| {
						!held.is_deleted && days.contains(&held.dates().0)
					})
					.map(|held| held.listed(&asked))
					.collect();
				Self::page(&asked, 100, rows)
			}
			(HttpMethod::Get, "getReservationsWithRateDetails") => {
				self.changed(&asked)
			}
			(HttpMethod::Get, "getReservation") => {
				let held = self.find(&asked.need("reservationID")?)?.whole();
				Ok(json!({ "success": true, "data": held }))
			}
			(HttpMethod::Put, "putReservation") => self.put(&asked),
			(HttpMethod::Post, "postReservation") => self.post(&asked),
			(HttpMethod::Post, "postReservationNote") => {
				let id = asked.need("reservationID")?;
				self.find(&id)?;
				self.notes.push((id, asked.need("reservationNote")?));
				Ok(json!({ "success": true, "reservationNoteID": "1" }))
			}
			(HttpMethod::Get, "getRatePlans") => self.rate_plans(&asked),
			(HttpMethod::Post, "patchRate") => {
				self.patch(&serde_json::from_slice(body).unwrap_or_default())
			}
			(HttpMethod::Get, "getRateJobs") => {
				let id = json!(asked.find("jobReferenceID"));
				let jobs = self
					.jobs
					.iter()
					.filter(|job| job["jobReferenceID"] == id)
					.collect::<Vec<_>>();
				Ok(json!({
					"success": true,
					"hasNextPage": false,
					"data": jobs,
				}))
			}
			(HttpMethod::Post, "postWebhook") => self.subscribe(&asked),
			(HttpMethod::Get, "getWebhooks") => {
				let held = self
					.webhooks
					.iter()
					.map(|held| {
						json!({
							"id": held.id,
							"key": { "type": "property", "id": PROPERTY },
							"event": {
								"entity": held.object,
								"action": held.action,
							},
							"subscriptionType": "Webhook",
							"subscriptionData": { "endpoint": held.endpoint },
							"authHeader": { "name": held.header.0 },
						})
					})
					.collect::<Vec<_>>();
				Ok(json!({ "success": true, "data": held }))
			}
			(HttpMethod::Delete, "deleteWebhook") => {
				let id = asked.need("subscriptionID")?;
				self.webhooks.retain(|held| held.id != id);
				Ok(json!({ "success": true }))
			}
			(method, action) => {
				Err(refused(format!("no such call: {method:?} {action}")))
			}
		}
	}

	/// `modifiedFrom` is taken as the property's own time, eight hours behind
	/// UTC, the schema leaving it unsaid.
	fn changed(&self, asked: &Asked) -> Answer {
		const BEHIND: Duration = Duration::from_secs(8 * 60 * 60);
		let since = asked.find("modifiedFrom");
		let only = asked.find("reservationID");
		let rows = self
			.reservations
			.iter()
			.filter(|held| {
				let local =
					WireChangedReservation::write_time(held.modified - BEHIND);
				(!held.is_deleted || asked.is("includeDeleted"))
					&& since.as_ref().is_none_or(|since| local >= *since)
					&& only.as_ref().is_none_or(|only| *only == held.id)
			})
			.map(|held| {
				json!({
					"propertyID": PROPERTY,
					"reservationID": held.id,
					"isDeleted": held.is_deleted,
					"dateModified": "2026-12-01 09:00:00",
					"dateModifiedUTC":
						WireChangedReservation::write_time(held.modified),
					"status": held.status,
					"rooms": held.rooms.iter().map(|room| json!({
						"roomTypeID": room.room_type,
						"subReservationID": room.sub_id,
						"rateID": room.rate,
					})).collect::<Vec<_>>(),
				})
			})
			.collect();
		Self::page(asked, 100, rows)
	}

	fn put(&mut self, asked: &Asked) -> Answer {
		let id = asked.need("reservationID")?;
		let status = asked.find("status");
		// each of them whole, by the schema
		let mut rooms = Vec::new();
		for index in asked.entries("rooms", "subReservationID") {
			let field = |name: &str| format!("rooms[{index}][{name}]");
			let room_type = asked.need(&field("roomTypeID"))?;
			rooms.push(MockRoom {
				// by the schema, its type's base rate where none is sent
				rate: asked
					.find(&field("rateID"))
					.unwrap_or_else(|| Self::base_rate(&room_type)),
				sub_id: asked.need(&field("subReservationID"))?,
				room_type,
				start: asked.day(&field("checkinDate"))?,
				end: asked.day(&field("checkoutDate"))?,
				adults: asked.number(&field("adults"))?,
				children: asked.number(&field("children"))?,
				is_assigned: false,
			});
		}
		let held = self.find(&id)?;
		for room in rooms {
			let Some(old) =
				held.rooms.iter_mut().find(|old| old.sub_id == room.sub_id)
			else {
				return Err(refused("Sub reservation not found"));
			};
			*old = room;
		}
		let is_changed =
			status.as_ref().is_some_and(|status| *status != held.status);
		if let Some(status) = status {
			held.status = status;
		}
		held.modified = Timestamp::now();
		let answer = held.whole();
		if is_changed && asked.is("sendStatusChangeEmail") {
			self.emails.push(id);
		}
		Ok(json!({ "success": true, "data": answer }))
	}

	/// Each field the schema does not let be null is required.
	fn post(&mut self, asked: &Asked) -> Answer {
		let (start, end) = (asked.day("startDate")?, asked.day("endDate")?);
		let id = MockCloudbeds::id(self.reservations.len() + 1);
		let country = asked.need("guestCountry")?;
		if country.len() != 2 {
			return Err(refused("Parameter guestCountry is invalid"));
		}
		asked.need("guestZip")?;
		let method = asked.need("paymentMethod")?;
		if !["cash", "credit", "ebanking", "pay_pal"].contains(&&*method) {
			return Err(refused("Parameter paymentMethod is invalid"));
		}
		let mut rooms = Vec::<MockRoom>::new();
		let mut total = Decimal::default();
		for index in asked.entries("rooms", "roomTypeID") {
			let room_type =
				asked.need(&format!("rooms[{index}][roomTypeID]"))?;
			Self::units(&room_type)?;
			for list in ["adults", "children"] {
				let beside =
					asked.need(&format!("{list}[{index}][roomTypeID]"))?;
				if beside != room_type {
					return Err(refused("Parameter adults is invalid"));
				}
			}
			let rate = asked
				.find(&format!("rooms[{index}][roomRateID]"))
				.unwrap_or_else(|| Self::base_rate(&room_type));
			for day in 0..start.days_until(end) {
				let night = self.night(&rate, start.add_days(day)).rate;
				total = Decimal::from_millionths(
					total.millionths() + night.millionths(),
				);
			}
			rooms.push(MockRoom {
				sub_id: match index {
					0 => id.clone(),
					index => format!("{id}-{index}"),
				},
				room_type,
				start,
				end,
				adults: asked.number(&format!("adults[{index}][quantity]"))?,
				children: asked
					.number(&format!("children[{index}][quantity]"))?,
				is_assigned: false,
				rate,
			});
		}
		if rooms.is_empty() {
			return Err(refused("Parameter rooms is required"));
		}
		let made = MockReservation {
			status: "confirmed".into(),
			source: ("s-1", "Website"),
			first_name: asked.need("guestFirstName")?,
			last_name: asked.need("guestLastName")?,
			email: asked.need("guestEmail")?,
			phone: asked.find("guestPhone").unwrap_or_default(),
			total,
			rooms,
			is_deleted: false,
			modified: Timestamp::now(),
			id: id.clone(),
		};
		// told unless said otherwise
		if asked.find("sendEmailConfirmation").as_deref() != Some("false") {
			self.emails.push(id.clone());
		}
		let answer = json!({
			"success": true,
			"reservationID": id,
			"status": made.status,
			"guestID": made.guest_id(),
			"guestFirstName": made.first_name,
			"guestLastName": made.last_name,
			"guestEmail": made.email,
			"startDate": start.to_string(),
			"endDate": end.to_string(),
			"dateCreated": "2026-12-23 09:00:00",
			"grandTotal": made.total,
			"unassigned": [],
		});
		self.reservations.push(made);
		Ok(answer)
	}

	/// The nights from the day they arrive to the one before they leave.
	fn rate_plans(&self, asked: &Asked) -> Answer {
		let (start, end) = (asked.day("startDate")?, asked.day("endDate")?);
		let room_type = asked.need("roomTypeID")?;
		let is_detailed = asked.is("detailedRates");
		Self::units(&room_type).map_err(|_| refused(NO_RATE))?;
		let held_rates = Self::ROOM_TYPES
			.iter()
			.filter(|held| held.0 == room_type)
			.flat_map(|held| held.3)
			.collect::<Vec<_>>();
		let horizon =
			Date::from_civil(UNPRICED.0, UNPRICED.1, UNPRICED.2).unwrap();
		let is_priced = |rate: &str, date: Date| {
			date < horizon
				|| self.rates.contains_key(&(rate.to_string(), date))
		};
		if !held_rates.iter().any(|(id, ..)| {
			(0..start.days_until(end))
				.any(|day| is_priced(id, start.add_days(day)))
		}) {
			return Err(refused(NO_RATE));
		}
		let rates = held_rates
			.into_iter()
			.map(|(id, plan, is_derived)| {
				let nights = (0..start.days_until(end))
					.map(|day| start.add_days(day))
					// a plan leaves out a night it has no price for
					.filter(|date| plan.is_none() || is_priced(id, *date))
					.map(|date| {
						// which a base rate lists at nothing, with no room
						if !is_priced(id, date) {
							return json!({
								"date": date.to_string(),
								"rateBase": 0,
								"totalRate": 0,
								"roomsAvailable": 0,
								"closedToArrival": false,
								"closedToDeparture": false,
								"blocked": false,
								"minLos": 0,
								"maxLos": 0,
							});
						}
						let night = self.night(id, date);
						json!({
							"date": date.to_string(),
							"rateBase": night.rate,
							"totalRate": night.rate,
							"roomsAvailable": self.left(&room_type, date),
							"closedToArrival": false,
							"closedToDeparture": false,
							"blocked": night.is_blocked,
							"minLos": night.min,
							"maxLos": night.max,
							"cutOff": 0,
							"lastMinuteBooking": 0,
						})
					})
					.collect::<Vec<_>>();
				let mut rate = json!({
					"rateID": id,
					"isDerived": is_derived,
					"roomRate": 0,
					"totalRate": 0,
					"roomsAvailable": self.left(&room_type, start),
					"roomTypeID": room_type,
				});
				if let Some(plan) = plan {
					rate["ratePlanID"] = json!(format!("9{id}"));
					rate["ratePlanNamePublic"] = json!(format!("{plan} rate"));
					rate["ratePlanNamePrivate"] = json!(plan);
				}
				if is_detailed {
					rate["roomRateDetailed"] = json!(nights);
				}
				rate
			})
			.collect::<Vec<_>>();
		Ok(json!({ "success": true, "data": rates }))
	}

	/// Written at once, the job saying it is done.
	fn patch(&mut self, sent: &Json) -> Answer {
		let sent = sent["rates"].as_array().cloned().unwrap_or_default();
		let count = sent
			.iter()
			.map(|rate| rate["interval"].as_array().map_or(0, Vec::len))
			.sum::<usize>();
		if count == 0 || count > 30 {
			return Err(refused("Parameter rates is invalid"));
		}
		let mut updates = Vec::new();
		for rate in sent {
			let id = rate["rateID"].as_str().unwrap_or_default().to_string();
			let Some((_, _, is_derived)) = Self::ROOM_TYPES
				.iter()
				.flat_map(|held| held.3)
				.find(|held| held.0 == id)
			else {
				return Err(refused("Rate not found"));
			};
			for interval in rate["interval"].as_array().unwrap() {
				let day = |name: &str| {
					interval[name]
						.as_str()
						.and_then(|day| Date::parse(day).ok())
						.ok_or_else(|| {
							refused(format!("Parameter {name} is invalid"))
						})
				};
				let (first, last) = (day("startDate")?, day("endDate")?);
				let price = match &interval["rate"] {
					Json::Null => None,
					price => {
						serde_json::from_value::<Decimal>(price.clone()).ok()
					}
				};
				if price.is_some() && *is_derived {
					return Err(refused("Derived rates cannot be updated"));
				}
				for ahead in 0..=first.days_until(last) {
					let date = first.add_days(ahead);
					let mut night = self.night(&id, date);
					let count = |name: &str| {
						interval[name].as_u64().map(|count| count as u32)
					};
					night.rate = price.unwrap_or(night.rate);
					night.min = count("minLos").unwrap_or(night.min);
					night.max = count("maxLos").unwrap_or(night.max);
					night.is_blocked = interval["blocked"]
						.as_bool()
						.unwrap_or(night.is_blocked);
					self.rates.insert((id.clone(), date), night);
				}
				let mut update = json!({
					"rateID": id,
					"action": "updated",
					"startDate": first.to_string(),
					"endDate": last.to_string(),
					"rate": price,
					"message": null,
				});
				// a price over what a room may cost is left as it was
				if price.is_some_and(|price| {
					price > Decimal::parse("9999").unwrap()
				}) {
					update["skipped"] =
						json!([{ "field": "rate", "reason": "rateOverMax" }]);
				}
				updates.push(update);
			}
		}
		let id = format!("job-{}", self.jobs.len() + 1);
		self.jobs.push(json!({
			"jobReferenceID": id,
			"dateCreated": "2026-12-23",
			"status": "completed",
			"updates": updates,
		}));
		Ok(json!({ "success": true, "jobReferenceID": id }))
	}

	/// The same one again is kept, its header written over.
	fn subscribe(&mut self, asked: &Asked) -> Answer {
		let mut made = MockWebhook {
			id: format!("hook-{}", self.webhooks.len() + 1),
			object: asked.need("object")?,
			action: asked.need("action")?,
			endpoint: asked.need("endpointUrl")?,
			header: (
				asked.need("authHeaderName")?,
				asked.need("authHeaderValue")?,
			),
		};
		let held = self.webhooks.iter_mut().find(|held| {
			(&held.object, &held.action, &held.endpoint)
				== (&made.object, &made.action, &made.endpoint)
		});
		let id = match held {
			Some(held) => {
				made.id = held.id.clone();
				*held = made;
				held.id.clone()
			}
			None => {
				let id = made.id.clone();
				self.webhooks.push(made);
				id
			}
		};
		Ok(json!({ "success": true, "data": { "subscriptionID": id } }))
	}
}

impl VendorMock for MockCloudbeds {
	fn install(&self, app: &mut App) { app.add_plugins(CloudbedsPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			match this.property().answer(&parts, &body) {
				Ok(answer) => Self::respond(&answer),
				Err(Refused(message)) => Self::refusal(&message),
			}
			.xok()
		})
	}

	/// By the errors page, but for a missing record, whose words are assumed.
	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self::denied(),
			MockRefusal::Forbidden => Self::refusal(
				"None of the included property id's match the access_token \
				 user's property id",
			),
			MockRefusal::Throttled { wait } => {
				let wait = wait.as_secs_f64().ceil().to_string();
				Response::from_status(StatusCode::TOO_MANY_REQUESTS)
					.with_header("retry-after", &wait)
			}
			MockRefusal::NotFound => Self::refusal("Reservation not found"),
			MockRefusal::Unavailable => {
				Response::from_status(StatusCode::SERVICE_UNAVAILABLE)
			}
			// a scope lacking is documented nowhere, a day has no allowance and
			// a page is a number, which never lapses
			MockRefusal::RefusedScope
			| MockRefusal::QuotaSpent
			| MockRefusal::CursorExpired => return None,
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		let mut property = self.property();
		let id = MockCloudbeds::id(property.reservations.len() + 1);
		let first = &mut property.reservations[0];
		match event {
			MockEvent::Arrives { .. } => {
				let made = MockReservation {
					id,
					modified: Timestamp::now(),
					..first.clone()
				};
				property.reservations.push(made);
			}
			MockEvent::Changes { .. } => first.modified = Timestamp::now(),
			MockEvent::Vanishes { .. } => {
				first.modified = Timestamp::now();
				first.is_deleted = true;
			}
		}
	}
}

mod test {
	use super::*;

	/// An account of the property, and what `product` says of it.
	fn scene(product: &str) -> String {
		format!(
			r#"<CloudbedsAccount bx:ref="inn" name="inn" secret="cloudbeds"/>
			<Cloudbeds account=$entity:inn {product}/>"#
		)
	}

	fn booking(index: usize) -> BookingId {
		BookingId::parse(&MockCloudbeds::id(index)).unwrap()
	}

	fn told(
		mock: &MockCloudbeds,
	) -> Arc<dyn Fn(&BookingId) -> usize + Send + Sync> {
		let mock = mock.clone();
		Arc::new(move |id| {
			mock.property()
				.emails
				.iter()
				.filter(|told| *told == id.as_str())
				.count()
		})
	}

	fn nights(year: i64, month: u32, day: u32, count: i64) -> DateRange {
		let first = Date::from_civil(year, month, day).unwrap();
		DateRange::days(first, first.add_days(count - 1)).unwrap()
	}

	fn usd(minor_units: i64) -> Money {
		Money::from_minor_units(minor_units, Currency::parse("USD").unwrap())
	}

	fn unit(id: &str) -> UnitId { UnitId::parse(id).unwrap() }

	/// A stay of two in `room_type`, whom Cloudbeds can hold.
	fn new_stay(room_type: &str, nights: DateRange) -> NewStay {
		NewStay {
			rooms: vec![RoomStay {
				unit: unit(room_type),
				nights,
			}],
			adults: 2,
			children: 0,
			guest: BookFor::New {
				name: "Mary Jane Hill".into(),
				email: "mary@example.com".into(),
				phone: Some("5550 5678".into()),
			},
			home: Some(GuestHome {
				country: "AU".into(),
				postcode: "2500".into(),
			}),
			total: None,
			notice: None,
		}
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_bookings() {
		let mock = MockCloudbeds::default();
		let first = mock.property().reservations[0].clone();
		let ids = BookingsMockIds {
			days: nights(2027, 3, 1, 31),
			bookings: (1..=MANY).map(booking).collect(),
			outside: booking(APRIL),
			canceled: Some(booking(CANCELED)),
			open: [1, 2, 3, 9].map(booking).into(),
			guest: Guest {
				contact: Some(ContactId::parse(&first.guest_id()).unwrap()),
				name: Some(first.guest_name().into()),
				email: Some(first.email.into()),
				phone: Some(first.phone.into()),
			},
			channel: Some(booking(FROM_CHANNEL)),
			requests: REQUESTED.map(booking).into(),
			free: EventSpan::Days(nights(2027, 9, 1, 2)),
			missing: BookingId::parse("no-such").unwrap(),
			told: told(&mock),
		};
		MockTransport::new(mock)
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				Bookings::run(bookings, scene.mock.clone(), ids).await
			})
			.await
			.unwrap();
	}

	#[beet::test(timeout_ms = 60_000)]
	async fn keeps_stays() {
		let mock = MockCloudbeds::default();
		let told = told(&mock);
		let stay = new_stay(DOUBLE, nights(2028, 1, 1, 1));
		MockTransport::new(mock)
			.run(
				&scene(r#"verbs=["stays", "bookings"]"#),
				async move |scene| {
					let ids = StaysMockIds {
						bookings: scene.handle::<Bookings>().await?,
						units: MockProperty::ROOM_TYPES
							.iter()
							.map(|(id, name, rooms, _)| Unit {
								id: unit(id),
								name: (*name).into(),
								rooms: *rooms,
								max_guests: 3,
							})
							.collect(),
						unit: unit(DOUBLE),
						other: unit(TWIN),
						free: nights(2028, 1, 1, 366),
						taken: RoomStay {
							unit: unit(TWIN),
							nights: nights(2027, 6, 1, 2),
						},
						currency: Currency::parse("USD")?,
						guest: stay.guest,
						home: stay.home,
						known: None,
						told,
					};
					let stays = scene.handle::<Stays>().await?;
					Stays::run(stays, scene.mock.clone(), ids).await
				},
			)
			.await
			.unwrap();
	}

	/// A change is found whatever time zone the vendor reads `modifiedFrom`
	/// in, and one deleted is a change.
	#[beet::test(timeout_ms = 30_000)]
	async fn feeds_its_changes() {
		let mock = MockCloudbeds::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let feed = scene.feed("bookings").await?;
				ChangeChecks::new(&scene.mock).feed(&feed).await?;
				let before = feed.pass().await?.landed;
				mock.happen(MockEvent::Vanishes {
					resource: "bookings".into(),
				});
				feed.pass().await?.landed.xpect_eq(before + 1);
				OK
			})
			.await
			.unwrap();
	}

	/// A split stay is one of each room in turn, its guests counted once, and
	/// is moved nowhere from here.
	#[beet::test]
	async fn reads_a_split_stay() {
		MockTransport::new(MockCloudbeds::default())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				let held = bookings.get(booking(SPLIT)).await?.unwrap();
				held.reserved.xpect_eq(Reserved::Stay {
					rooms: vec![
						RoomStay {
							unit: unit(DOUBLE),
							nights: nights(2027, 3, 9, 2),
						},
						RoomStay {
							unit: unit(TWIN),
							nights: nights(2027, 3, 11, 1),
						},
					],
					adults: 2,
					children: 1,
				});
				bookings
					.reschedule(
						booking(SPLIT),
						EventSpan::Days(nights(2027, 9, 1, 3)),
					)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("not all for the same nights");
				OK
			})
			.await
			.unwrap();
	}

	/// Moved, a room keeps the rate plan it was booked at.
	#[beet::test]
	async fn moves_at_its_own_rate() {
		let mock = MockCloudbeds::default();
		{
			let mut property = mock.property();
			let room = &mut property.reservations[0].rooms[0];
			room.room_type = LOFT.into();
			room.rate = "456667".into();
		}
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				scene
					.handle::<Bookings>()
					.await?
					.reschedule(
						booking(1),
						EventSpan::Days(nights(2027, 9, 1, 3)),
					)
					.await?;
				OK
			})
			.await
			.unwrap();
		mock.property().reservations[0].rooms[0]
			.rate
			.clone()
			.xpect_eq("456667".to_string());
	}

	/// Nights the property has priced none of are not for sale, and are priced
	/// as any other.
	#[beet::test]
	async fn prices_nights_not_yet_priced() {
		MockTransport::new(MockCloudbeds::default())
			.run(&scene(r#"verbs=["stays"]"#), async move |scene| {
				let stays = scene.handle::<Stays>().await?;
				// 1. a window holding none, which the vendor refuses
				let far = nights(2029, 6, 1, 2);
				let held = stays.nights(unit(DOUBLE), far).await?;
				held.len().xpect_eq(2);
				held.iter()
					.all(|night| night.rooms_left == 0 && night.price.is_none())
					.xpect_true();
				// 2. one holding the last priced night and the next
				let edge = stays
					.nights(unit(DOUBLE), nights(2028, 12, 31, 2))
					.await?;
				edge[0].price.xpect_eq(Some(usd(120_90)));
				edge[1].price.xpect_none();
				// 3. priced
				stays
					.set_nights(vec![NightsUpdate {
						unit: unit(DOUBLE),
						nights: far,
						on_sale: None,
						price: Some(usd(100_00)),
						min_nights: None,
					}])
					.await?;
				stays.nights(unit(DOUBLE), far).await?[0]
					.price
					.xpect_eq(Some(usd(100_00)));
				OK
			})
			.await
			.unwrap();
	}

	/// Why it was canceled is kept beside it, and asking again adds nothing.
	#[beet::test]
	async fn notes_why_it_was_canceled() {
		let mock = MockCloudbeds::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["bookings"]"#), async move |scene| {
				let bookings = scene.handle::<Bookings>().await?;
				for _ in 0..2 {
					bookings
						.cancel(booking(1), Cancellation {
							reason: "A burst pipe".into(),
							notice: None,
						})
						.await?;
				}
				mock.property().notes.clone().xpect_eq(vec![(
					MockCloudbeds::id(1),
					"Canceling: A burst pipe".to_string(),
				)]);
				OK
			})
			.await
			.unwrap();
	}

	/// What Cloudbeds could not hold is refused before anything is booked.
	#[beet::test]
	async fn refuses_what_is_not_kept() {
		let mock = MockCloudbeds::default();
		let count = mock.property().reservations.len();
		MockTransport::new(mock.clone())
			.run(&scene(r#"verbs=["stays"]"#), async move |scene| {
				let stays = scene.handle::<Stays>().await?;
				let stay = new_stay(DOUBLE, nights(2028, 1, 1, 2));
				let another = RoomStay {
					unit: unit(TWIN),
					nights: nights(2028, 1, 2, 1),
				};
				for (stay, why) in [
					(
						NewStay {
							total: Some(usd(100)),
							..stay.clone()
						},
						"no amount",
					),
					(
						NewStay {
							rooms: vec![stay.rooms[0].clone(), another],
							..stay.clone()
						},
						"one arrival",
					),
					(
						NewStay {
							guest: BookFor::New {
								name: "Mary".into(),
								email: "mary@example.com".into(),
								phone: None,
							},
							..stay.clone()
						},
						"a first and a last name",
					),
					// Cloudbeds' own words
					(NewStay { home: None, ..stay }, "guestCountry"),
				] {
					stays
						.book(stay, CallToken::mint())
						.await
						.unwrap_err()
						.to_string()
						.xpect_contains(why);
				}
				mock.property().reservations.len().xpect_eq(count);
				OK
			})
			.await
			.unwrap();
	}

	/// The nights not written are named with why, and the rest are written.
	#[beet::test]
	async fn names_the_nights_refused() {
		MockTransport::new(MockCloudbeds::default())
			.run(&scene(r#"verbs=["stays"]"#), async move |scene| {
				let stays = scene.handle::<Stays>().await?;
				let update = |room_type: &str| NightsUpdate {
					unit: unit(room_type),
					nights: nights(2028, 1, 1, 2),
					on_sale: None,
					price: None,
					min_nights: None,
				};
				let err = stays
					.set_nights(vec![
						// another plan sells the same rooms
						NightsUpdate {
							on_sale: Some(false),
							..update(LOFT)
						},
						// more than the vendor lets a room cost
						NightsUpdate {
							price: Some(usd(10_000_00)),
							..update(TWIN)
						},
						NightsUpdate {
							price: Some(usd(100_00)),
							..update(DOUBLE)
						},
					])
					.await
					.unwrap_err();
				let Some(BookingError::NightsRefused { refused }) =
					err.downcast_ref::<BookingError>()
				else {
					bevybail!("expected the nights refused, found {err}");
				};
				refused.len().xpect_eq(2);
				refused[0].0.xpect_eq(unit(LOFT));
				refused[0]
					.2
					.as_str()
					.xpect_contains("`Weekly` sells the same rooms");
				refused[1].0.xpect_eq(unit(TWIN));
				refused[1].2.as_str().xpect_contains("rateOverMax");
				stays
					.nights(unit(DOUBLE), nights(2028, 1, 1, 1))
					.await?
					.remove(0)
					.price
					.xpect_eq(Some(usd(100_00)));
				OK
			})
			.await
			.unwrap();
	}

	/// A tag naming a plan reads, writes and books at that plan alone.
	#[beet::test]
	async fn sells_at_a_plan() {
		let mock = MockCloudbeds::default();
		let scene_of =
			|rate: &str| scene(&format!(r#"rate="{rate}" verbs=["stays"]"#));
		let days = nights(2028, 1, 1, 1);
		let priced = move |price| NightsUpdate {
			unit: unit(LOFT),
			nights: days,
			on_sale: None,
			price: Some(price),
			min_nights: None,
		};
		// 1. by its private name
		MockTransport::new(mock.clone())
			.run(&scene_of("Weekly"), async move |scene| {
				let stays = scene.handle::<Stays>().await?;
				stays.set_nights(vec![priced(usd(77_00))]).await?;
				stays
					.book(new_stay(LOFT, days), CallToken::mint())
					.await?
					.booking
					.total
					.xpect_eq(Some(usd(77_00)));
				// a room type without the plan
				stays
					.nights(unit(DOUBLE), days)
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("no rate `Weekly`, only [`the base rate`]");
				OK
			})
			.await
			.unwrap();
		// 2. one that follows another has no price to write
		MockTransport::new(mock.clone())
			.run(&scene_of("Non-refundable rate"), async move |scene| {
				scene
					.handle::<Stays>()
					.await?
					.set_nights(vec![priced(usd(1))])
					.await
					.unwrap_err()
					.to_string()
					.xpect_contains("follows another rate's");
				OK
			})
			.await
			.unwrap();
		mock.property()
			.night("456666", Date::from_civil(2028, 1, 1).unwrap())
			.rate
			.xpect_eq(Decimal::parse("120.9").unwrap());
	}

	/// Every event is subscribed once with the hook's own secret, a delivery
	/// wakes its own property alone, and each is ended.
	#[beet::test]
	async fn takes_its_deliveries() {
		let mock = MockCloudbeds::default();
		MockTransport::new(mock.clone())
			.run(&scene(r#"watch=["bookings"]"#), async move |scene| {
				let hook = scene.hook().await?;
				let base = Url::parse("https://example.com")?;
				// 1. subscribed, and renewed over what is there
				hook.register(base.clone()).await?;
				hook.register(base.clone()).await?;
				let held = mock.property().webhooks.clone();
				held.len().xpect_eq(CloudbedsHook::ACTIONS.len());
				let (name, secret) = held[0].header.clone();
				name.xpect_eq(CloudbedsHook::HEADER);
				// 2. a delivery proves itself by it
				ChangeChecks::new(&scene.mock)
					.hook(&hook, MockDeliveries {
						good: MockCloudbeds::delivery(json!(12345), &secret),
						old: None,
					})
					.await?;
				let read = async |property: Json| {
					let (parts, body) =
						MockCloudbeds::delivery(property, &secret).into_parts();
					let body = body.into_bytes().await?;
					hook.hook.read(parts, body).await
				};
				matches!(read(json!("12345")).await?, HookDelivery::Wake)
					.xpect_true();
				matches!(
					read(json!(999)).await?,
					HookDelivery::Changes(changes) if changes.is_empty()
				)
				.xpect_true();
				// 3. ended, another's address being its own
				mock.property().webhooks[0].endpoint =
					"https://other.example.com/hook".into();
				hook.hook.unregister(hook.url(base)).await?;
				mock.property().webhooks.len().xpect_eq(1);
				OK
			})
			.await
			.unwrap();
	}
}
