//! What a [`SquareClient`]'s location can be booked for, a service being a
//! variation of an
//! [appointments item](https://developer.squareup.com/docs/bookings-api/use-the-api).
use crate::bookings::*;
use crate::catalog::*;
use crate::contacts::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A time that is [open](https://developer.squareup.com/reference/square/objects/Availability).
#[derive(Deserialize)]
struct WireOpening {
	start_at: WireTime,
	#[serde(default)]
	appointment_segments: Vec<WireSegment>,
}

/// Every one there is, there being no pages of them.
#[derive(Deserialize)]
struct WireOpenings {
	#[serde(default)]
	availabilities: Vec<WireOpening>,
}

/// What a slot is booked by, kept in its [`reference`](OpenSlot::reference) as
/// `person:minutes:version`.
#[derive(Debug, Clone, PartialEq)]
struct SlotRef {
	person: SmolStr,
	minutes: i64,
	/// Of the service, as it was when its times were read.
	version: i64,
}

impl SlotRef {
	fn text(&self) -> SmolStr {
		format!("{}:{}:{}", self.person, self.minutes, self.version).into()
	}

	fn parse(text: &str) -> Result<Self> {
		match text.split(':').collect::<Vec<_>>().as_slice() {
			[person, minutes, version] if !person.is_empty() => Self {
				person: SmolStr::new(person),
				minutes: minutes.parse()?,
				version: version.parse()?,
			}
			.xok(),
			_ => bevybail!(
				"`{text}` is no open time of Square's: send a slot back as it \
				 was answered"
			),
		}
	}
}

impl WireOpening {
	fn slot(self, service: &ServiceId, place: &Place) -> Result<OpenSlot> {
		let [segment] = self.appointment_segments.as_slice() else {
			bevybail!("Square answered a time that is of no one service");
		};
		let (Some(person), Some(version)) =
			(&segment.team_member_id, segment.service_variation_version)
		else {
			bevybail!("Square does not say whose time is open");
		};
		OpenSlot {
			service: service.clone(),
			span: place.span(
				self.start_at.0,
				WireSegment::length(&self.appointment_segments),
			)?,
			with: WireSegment::people(&self.appointment_segments)?,
			places_left: 1,
			reference: SlotRef {
				person: person.clone(),
				minutes: segment.duration_minutes,
				version,
			}
			.text(),
		}
		.xok()
	}
}

impl AppointmentProvider for SquareClient {
	/// One with a fee for not coming is left out, Square
	/// [booking none by its API](https://developer.squareup.com/docs/bookings-api/use-the-api).
	fn services(&self) -> Reply<Vec<Service>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = Listing::search(
				"list services",
				"v2/catalog/search-catalog-items",
				json!({
					"product_types": ["APPOINTMENTS_SERVICE"],
					"enabled_location_ids": [this.location],
					"limit": 100,
				}),
			);
			let mut services = Vec::new();
			for item in this.all::<WireObject>(&listing).await? {
				let Some(data) = item.item_data else { continue };
				let is_one = data.variations.len() == 1;
				for variation in &data.variations {
					let Some(service) = &variation.item_variation_data else {
						continue;
					};
					let is_free_to_miss = service
						.no_show_fee
						.as_ref()
						.is_none_or(|fee| fee.amount == 0);
					if !service.available_for_booking
						|| !is_free_to_miss
						|| !variation.is_at(&this.location)
					{
						continue;
					}
					services.push(Service {
						id: ServiceId::parse(&variation.id)?,
						name: match is_one || service.name.is_empty() {
							true => data.name.clone(),
							false => {
								format!("{} - {}", data.name, service.name)
									.into()
							}
						},
						duration: Duration::from_millis(
							service.service_duration.max(0) as u64,
						),
					});
				}
			}
			services.xok()
		})
	}

	/// Square answers a day at least and a month at most, so it is asked for
	/// more than one and in parts of the other.
	fn open_slots(
		&self,
		service: ServiceId,
		days: DateRange,
	) -> Reply<Vec<OpenSlot>> {
		const DAY: Duration = Duration::from_secs(24 * 60 * 60);
		let this = self.clone();
		Box::pin(async move {
			let place = this.place().await?;
			let range = place.range(days)?;
			let mut since = range.since.max(Timestamp::now());
			let mut slots = Vec::new();
			while since < range.until {
				let until = range.until.min(since + Self::SPAN);
				let request = Request::post("v2/bookings/availability/search")
					.with_json_body(&json!({ "query": { "filter": {
						"location_id": this.location,
						"start_at_range": {
							"start_at": since.format_iso8601_secs(),
							"end_at": until
								.max(since + DAY)
								.format_iso8601_secs(),
						},
						"segment_filters": [{
							"service_variation_id": service,
						}],
					}}}))?;
				let found = this
					.read::<WireOpenings>("list open times", request)
					.await?;
				for opening in found.availabilities {
					if (since..until).contains(&opening.start_at.0) {
						slots.push(opening.slot(&service, &place)?);
					}
				}
				since = until;
			}
			slots.sort_by_key(|slot| slot.span.start.at);
			slots.xok()
		})
	}

	fn book(
		&self,
		appointment: NewAppointment,
		token: CallToken,
	) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let NewAppointment {
				slot, guest, note, ..
			} = appointment;
			// 1. what is read is read before anything is written
			let SlotRef {
				person,
				minutes,
				version,
			} = SlotRef::parse(&slot.reference)?;
			// 2. whom it is for
			let place = this.place().await?;
			let is_new = matches!(guest, BookFor::New { .. });
			let customer = match guest {
				BookFor::Known(contact) => {
					this.known_guest(contact.as_str()).await?
				}
				BookFor::New { name, email, phone } => {
					this.new_guest(name, email, phone, &token.part(1)).await?
				}
			};
			// 3. their appointment
			let booked = this
				.write::<WireOne<WireBooking>>(
					"book appointment",
					Request::post(Self::BOOKINGS),
					json!({ "booking": Self::given(json!({
						"location_id": this.location,
						"customer_id": customer.id,
						"start_at": slot.span.start.at.format_iso8601_secs(),
						"customer_note": note,
						"appointment_segments": [WireSegment {
							duration_minutes: minutes,
							service_variation_id: slot.service.as_str().into(),
							service_variation_version: Some(version),
							team_member_id: Some(person),
							intermission_minutes: 0,
						}],
					}))}),
					&token,
				)
				.await;
			match booked {
				Ok(booked) => booked.item.read(Some(&customer), &place),
				Err(err) if is_new => Err(Self::recorded(err, &customer.id)),
				Err(err) => Err(err),
			}
		})
	}
}

impl SquareClient {
	async fn known_guest(&self, contact: &str) -> Result<WireCustomer> {
		let action = "book appointment";
		self.find::<WireOne<WireCustomer>>(action, Self::CUSTOMERS, contact)
			.await?
			.map(|found| found.item)
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no customer `{contact}`"),
				)
			})
	}

	/// A customer made for somebody new, whoever else has their name or
	/// address.
	async fn new_guest(
		&self,
		name: SmolStr,
		email: SmolStr,
		phone: Option<SmolStr>,
		token: &CallToken,
	) -> Result<WireCustomer> {
		if phone.is_none() {
			return Err(Self::failure(
				"book appointment",
				ApiFailureKind::Invalid,
				"Square books nobody without a phone number, so nothing was \
				 sent",
			));
		}
		// Square keeps the two apart, and shows them together
		let name = name.trim();
		let (given, family) = match name.rsplit_once(char::is_whitespace) {
			Some((given, family)) => (given.trim_end(), Some(family)),
			None => (name, None),
		};
		self.add_customer(
			json!({
				"given_name": given,
				"family_name": family,
				"email_address": email,
				"phone_number": phone,
			}),
			token,
		)
		.await
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn takes_back_its_own_slots() {
		let slot = SlotRef {
			person: "_4GsfYnqGHyurOwzWdKj".into(),
			minutes: 30,
			version: 1_605_808_735_978,
		};
		SlotRef::parse(&slot.text()).unwrap().xpect_eq(slot);
		for text in ["", "WREN", ":30:1", "WREN:soon:1", "WREN:30:1:2"] {
			SlotRef::parse(text).xpect_err();
		}
	}
}
