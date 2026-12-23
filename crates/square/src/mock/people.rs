//! Whom the mock seller knows, has booked, and has working.
use super::shop::*;
use super::*;

/// The bookings that are not confirmed.
pub(super) const CANCELED: usize = 4;
pub(super) const NO_SHOW: usize = 5;
pub(super) const REQUESTED: usize = 6;
/// The one after the days listed.
pub(super) const OUTSIDE: usize = 11;
/// How many days there are from the first booking to the last listed.
pub(super) const DAYS: i64 = 41;
pub(super) const SHIFTS: usize = 10;
/// The shift nobody has.
pub(super) const OPEN_SHIFT: usize = 7;
/// Who is working now.
pub(super) const AT_WORK: usize = 6;
pub(super) const JOBS: [(&str, &str); 4] = [
	("MOCKJOBBARISTA", "Barista"),
	("MOCKJOBCOOK", "Cook"),
	("MOCKJOBSTYLIST", "Stylist"),
	("MOCKJOBMANAGER", "Manager"),
];
/// The keys of the custom attributes the seller has, one another
/// application's.
pub(super) const FIELDS: [&str; 3] =
	["favorite-tea", "is.regular", "sq0idp-MOCKAPP:businessEmail"];

impl MockSeller {
	pub fn customer_id(index: usize) -> String {
		format!("MOCKCUSTOMER{index:02}")
	}
	pub fn member_id(index: usize) -> String { format!("MOCKMEMBER-{index}_Z") }
	pub fn booking_id(index: usize) -> String {
		format!("mockbooking{index:02}")
	}
	pub fn shift_id(index: usize) -> String { format!("MOCKSHIFT{index:02}") }
	pub fn timecard_id(index: usize) -> String {
		format!("MOCKTIMECARD{index:02}")
	}

	/// The first day anything is booked for, tomorrow.
	pub fn first_day() -> Date {
		ZonedTime::new(Timestamp::now(), zone())
			.date()
			.unwrap()
			.add_days(1)
	}

	/// When it is `hour` on the day so many from the first.
	pub fn on(day: i64, hour: i64) -> Timestamp {
		let date = Self::first_day().add_days(day);
		ZonedTime::from_local(&format!("{date}T{hour:02}:00"), zone())
			.unwrap()
			.at
	}

	/// When the roster begins, a Monday or not.
	pub fn rostered(hours: i64) -> Timestamp {
		let start =
			ZonedTime::start_of_day(Self::first_day().add_days(-30), zone())
				.unwrap();
		Timestamp::from_secs(start.at.secs() + hours * HOUR)
	}

	fn local(time: Timestamp) -> String {
		ZonedTime::new(time, zone()).format_rfc3339().unwrap()
	}

	// ---- customers ----

	pub fn meet(&mut self) {
		for (index, (given, family)) in [
			("Wren", "Hill"),
			("Bo", "Reed"),
			("Ash", "Lane"),
			("Ivy", "Moss"),
			("Sol", "Park"),
			("Fern", "Dale"),
			("Kit", "Marsh"),
		]
		.into_iter()
		.enumerate()
		{
			self.customers.push(json!({
				"id": Self::customer_id(index),
				"created_at": after(-10 * DAY),
				"updated_at": after(-(7 - index as i64) * DAY),
				"given_name": given,
				"family_name": family,
				"email_address": format!("{}@example.com", given.to_lowercase()),
				"phone_number": format!("+1 555 010 00{index:02}"),
				"creation_source": "THIRD_PARTY",
				"version": 0,
			}));
		}
		self.attributes.insert(
			Self::customer_id(0),
			[("favorite-tea".to_string(), json!("Sencha"))]
				.into_iter()
				.collect(),
		);
		// and when they come in, the first and last day listed among them
		let days = [0, 1, 1, 2, 3, 5, 8, 20, 33, 34, DAYS - 1, DAYS];
		for (index, day) in days.into_iter().enumerate() {
			self.bookings.push(json!({
				"id": Self::booking_id(index),
				"version": 0,
				"status": match index {
					CANCELED => "CANCELLED_BY_CUSTOMER",
					NO_SHOW => "NO_SHOW",
					REQUESTED => "PENDING",
					_ => "ACCEPTED",
				},
				"created_at": after(-DAY),
				"updated_at": after(-DAY),
				"start_at": Self::on(day, 10 + index as i64 % 3)
					.format_iso8601_secs(),
				"location_id": HERE,
				"customer_id": Self::customer_id(index % 4),
				"source": "FIRST_PARTY_BUYER",
				"appointment_segments": [Self::segment(30)],
			}));
		}
		let mut elsewhere = self.bookings[0].clone();
		elsewhere["id"] = json!("mockbookingelsewhere");
		elsewhere["location_id"] = json!(ELSEWHERE);
		self.bookings.push(elsewhere);
	}

	fn segment(minutes: i64) -> Json {
		json!({
			"duration_minutes": minutes,
			"intermission_minutes": 0,
			"team_member_id": Self::member_id(0),
			"service_variation_id": Self::variation_id(HAIRCUT, 0),
			"service_variation_version": VERSION,
			"any_team_member": false,
		})
	}

	/// Know somebody else.
	pub fn meet_another(&mut self) {
		let index = self.customers.len();
		let mut customer = self.customers[0].clone();
		customer["id"] = json!(Self::customer_id(index));
		customer["email_address"] = json!(format!("new{index}@example.com"));
		customer["updated_at"] = json!(after(0));
		self.customers.push(customer.clone());
		self.tell(
			"customer.created",
			&Self::customer_id(index),
			json!({ "customer": customer }),
		);
	}

	/// Take another booking.
	pub fn meet_again(&mut self) {
		let id = self.id("BOOKING").to_lowercase();
		let mut booking = self.bookings[0].clone();
		booking["id"] = json!(id);
		self.bookings.push(booking.clone());
		self.tell(
			"booking.created",
			&format!("{id}:0"),
			json!({ "booking": booking }),
		);
	}

	/// Take the fields a customer has from what was sent.
	fn fill(
		customer: &mut Json,
		sent: &Json,
	) -> std::result::Result<(), Refused> {
		for (field, value) in sent.as_object().into_iter().flatten() {
			match field.as_str() {
				"idempotency_key" => {}
				"given_name" | "family_name" | "company_name"
				| "email_address" | "phone_number" => match value {
					Json::Null => {
						customer.as_object_mut().unwrap().remove(field);
					}
					value => customer[field] = value.clone(),
				},
				_ => {
					return Err(Refused::request(
						"UNEXPECTED_VALUE",
						&format!("Unrecognized field `{field}`"),
					));
				}
			}
		}
		let is_known = [
			"given_name",
			"family_name",
			"company_name",
			"email_address",
			"phone_number",
		]
		.into_iter()
		.any(|field| !text(customer, field).is_empty());
		match is_known {
			true => Ok(()),
			false => Err(Refused::request(
				"INVALID_CUSTOMER",
				"At least one of `given_name`, `family_name`, `company_name`, \
				 `email_address`, or `phone_number` is required.",
			)),
		}
	}

	fn answer_customers(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		let body = &ask.body;
		match (method, path) {
			("GET", []) => ask.page("customers", self.customers.clone(), 100),
			("POST", ["search"]) => {
				let filter = &body["query"]["filter"];
				let email = text(&filter["email_address"], "exact");
				let mut customers = self.customers.clone();
				customers.retain(|customer| {
					(email.is_empty()
						|| text(customer, "email_address")
							.eq_ignore_ascii_case(email))
						&& is_within(
							&filter["updated_at"],
							&customer["updated_at"],
						)
				});
				ask.page("customers", customers, 100)
			}
			("POST", ["bulk-retrieve"]) => {
				let ids = body["customer_ids"].as_array().cloned().unwrap();
				if ids.is_empty() || ids.len() > 100 {
					return Err(Refused::request(
						"INVALID_ARRAY_VALUE",
						"customer_ids must hold 1 to 100",
					));
				}
				let responses = ids
					.iter()
					.filter_map(Json::as_str)
					.map(|id| {
						let answer = match Self::found(&self.customers, id) {
							Ok(customer) => json!({ "customer": customer }),
							Err(refused) => refused.1,
						};
						(id.to_string(), answer)
					})
					.collect::<serde_json::Map<_, _>>();
				json!({ "responses": responses }).xok()
			}
			("GET", ["custom-attribute-definitions"]) => {
				let fields = FIELDS
					.map(|key| json!({ "key": key, "version": 1 }))
					.to_vec();
				ask.page("custom_attribute_definitions", fields, 100)
			}
			("POST", []) => self.once(ask, 45, |seller, body| {
				let mut customer = json!({
					"id": seller.id("CUSTOMER"),
					"created_at": after(0),
					"updated_at": after(0),
					"creation_source": "THIRD_PARTY",
					"version": 0,
				});
				Self::fill(&mut customer, body)?;
				seller.customers.push(customer.clone());
				json!({ "customer": customer }).xok()
			}),
			("GET", [id]) => {
				json!({ "customer": Self::found(&self.customers, id)? }).xok()
			}
			("PUT", [id]) => {
				let held = Self::found_mut(&mut self.customers, id)?;
				let mut customer = held.clone();
				Self::fill(&mut customer, body)?;
				customer["updated_at"] = json!(after(0));
				*held = customer.clone();
				json!({ "customer": customer }).xok()
			}
			(_, [id, "custom-attributes", rest @ ..]) => {
				Self::found(&self.customers, id)?;
				self.answer_fields(method, id, rest, ask)
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}

	fn answer_fields(
		&mut self,
		method: &str,
		customer: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		let written = |key: &str, value: &Json| {
			json!({
				"key": key,
				"version": 1,
				"value": value,
				"visibility": "VISIBILITY_READ_WRITE_VALUES",
				"updated_at": after(0),
			})
		};
		match (method, path) {
			("GET", []) => {
				let fields = self
					.attributes
					.get(customer)
					.into_iter()
					.flatten()
					.map(|(key, value)| written(key, value))
					.collect();
				ask.page("custom_attributes", fields, 100)
			}
			(_, [key]) if !FIELDS.contains(key) => Err(Refused::missing(key)),
			("POST", [key]) => {
				let (customer, key) = (customer.to_string(), key.to_string());
				self.once(ask, 45, move |seller, body| {
					let value = body["custom_attribute"]["value"].clone();
					seller
						.attributes
						.entry(customer)
						.or_default()
						.insert(key.clone(), value.clone());
					json!({ "custom_attribute": written(&key, &value) }).xok()
				})
			}
			("DELETE", [key]) => {
				self.attributes
					.get_mut(customer)
					.and_then(|fields| fields.remove(*key))
					.ok_or_else(|| Refused::missing(key))?;
				json!({}).xok()
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}

	// ---- bookings ----

	/// Every time one can be booked from `since` until `until`: twice a day,
	/// but for what is booked already.
	pub fn openings(&self, since: i64, until: i64) -> Vec<Timestamp> {
		(0..DAYS)
			.flat_map(|day| [9, 14].map(|hour| Self::on(day, hour)))
			.filter(|start| (since..=until).contains(&start.millis()))
			.filter(|start| {
				!self.bookings.iter().any(|booking| {
					!text(booking, "status").starts_with("CANCELLED")
						&& booking["location_id"] == HERE
						&& time(&booking["start_at"]) == start.millis()
				})
			})
			.collect()
	}

	fn answer_bookings(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		let body = &ask.body;
		match (method, path) {
			("GET", []) => {
				let range = json!({
					"start_at": body["start_at_min"],
					"end_at": body["start_at_max"],
				});
				let long = time(&range["end_at"]) - time(&range["start_at"]);
				if long > 31 * DAY * 1_000 {
					return Err(Refused::request(
						"INVALID_TIME_RANGE",
						"The time range must be at most 31 days.",
					));
				}
				let mut bookings = self.bookings.clone();
				bookings.retain(|booking| {
					booking["location_id"] == body["location_id"]
						&& is_within(&range, &booking["start_at"])
				});
				ask.page("bookings", bookings, 10_000)
			}
			("POST", ["availability", "search"]) => {
				let filter = &body["query"]["filter"];
				let (since, until) = (
					time(&filter["start_at_range"]["start_at"]),
					time(&filter["start_at_range"]["end_at"]),
				);
				if !(DAY..=32 * DAY).contains(&((until - since) / 1_000)) {
					return Err(Refused::request(
						"INVALID_TIME_RANGE",
						"The time range must be at least 24 hours and at most \
						 32 days long.",
					));
				}
				let asked = &filter["segment_filters"][0];
				let service = text(asked, "service_variation_id");
				let held = self.objects_of(service)?;
				let minutes = held["item_variation_data"]["service_duration"]
					.as_i64()
					.unwrap() / 60_000;
				let found = self
					.openings(since, until)
					.into_iter()
					.map(|start| {
						json!({
							"start_at": start.format_iso8601_secs(),
							"location_id": HERE,
							"appointment_segments": [{
								"duration_minutes": minutes,
								"team_member_id": Self::member_id(0),
								"service_variation_id": service,
								"service_variation_version": held["version"],
							}],
						})
					})
					.collect::<Vec<_>>();
				json!({ "availabilities": found, "errors": [] }).xok()
			}
			("POST", []) => self.once(ask, 255, |seller, body| {
				let mut booking = body["booking"].clone();
				let customer = Self::found(
					&seller.customers,
					text(&booking, "customer_id"),
				)?;
				if text(customer, "phone_number").is_empty() {
					return Err(Refused::request(
						"MISSING_REQUIRED_PARAMETER",
						"The customer must have a phone number.",
					));
				}
				let segment = &booking["appointment_segments"][0];
				let service =
					seller.objects_of(text(segment, "service_variation_id"))?;
				Self::check_version(
					&service,
					&segment["service_variation_version"],
				)?;
				booking["id"] = json!(seller.id("BOOKING").to_lowercase());
				booking["version"] = json!(0);
				booking["status"] = json!("ACCEPTED");
				booking["source"] = json!("API");
				seller.bookings.push(booking.clone());
				json!({ "booking": booking, "errors": [] }).xok()
			}),
			("GET", [id]) => {
				json!({ "booking": Self::found(&self.bookings, id)? }).xok()
			}
			("PUT", [id]) => {
				let id = id.to_string();
				self.once(ask, 255, move |seller, body| {
					let held = Self::found_mut(&mut seller.bookings, &id)?;
					let sent = &body["booking"];
					Self::check_version(held, &sent["version"])?;
					for (field, value) in sent.as_object().unwrap() {
						held[field] = value.clone();
					}
					held["version"] =
						json!(held["version"].as_i64().unwrap() + 1);
					json!({ "booking": held, "errors": [] }).xok()
				})
			}
			("POST", [id, "cancel"]) => {
				let id = id.to_string();
				self.once(ask, 255, move |seller, body| {
					let held = Self::found_mut(&mut seller.bookings, &id)?;
					Self::check_version(held, &body["booking_version"])?;
					if text(held, "status").starts_with("CANCELLED") {
						return Err(Refused::request(
							"BAD_REQUEST",
							"The booking is already canceled.",
						));
					}
					held["status"] = json!("CANCELLED_BY_SELLER");
					held["version"] =
						json!(held["version"].as_i64().unwrap() + 1);
					json!({ "booking": held, "errors": [] }).xok()
				})
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}

	fn objects_of(&self, variation: &str) -> Answer {
		self.items
			.iter()
			.flat_map(|item| item["item_data"]["variations"].as_array())
			.flatten()
			.find(|held| text(held, "id") == variation)
			.cloned()
			.ok_or_else(|| Refused::missing(variation))
	}

	// ---- staff ----

	/// The hours of the shift at `index`: six at a time, one after another.
	pub fn hours(index: usize) -> TimeRange {
		let first = index as i64 * 6;
		TimeRange::new(Self::rostered(first), Self::rostered(first + 6))
			.unwrap()
	}

	pub fn employ(&mut self) {
		// 1. who works here, and two who do not
		let names = [
			("Robin", "Fox"),
			("Sam", "Wells"),
			("Alex", "Brook"),
			("Jo", "Stone"),
			("Lee", "Birch"),
			("Max", "Heath"),
			("Pat", "Ridge"),
			("Dee", "Vale"),
			("Gone", "Away"),
			("Else", "Where"),
		];
		for (index, (given, family)) in names.into_iter().enumerate() {
			self.members.push(json!({
				"id": Self::member_id(index),
				"status": match index {
					8 => "INACTIVE",
					_ => "ACTIVE",
				},
				"given_name": given,
				"family_name": family,
				"email_address": format!("{}@example.com", given.to_lowercase()),
				"assigned_locations": match index {
					9 => json!({
						"assignment_type": "EXPLICIT_LOCATIONS",
						"location_ids": [ELSEWHERE],
					}),
					_ => json!({
						"assignment_type": "ALL_CURRENT_AND_FUTURE_LOCATIONS",
					}),
				},
			}));
		}
		// 2. when they are to work, every other shift told of, and what they did
		for index in 0..SHIFTS {
			let hours = Self::hours(index);
			let details = json!({
				"team_member_id": match index {
					OPEN_SHIFT => json!(null),
					_ => json!(Self::member_id(index % 5)),
				},
				"location_id": HERE,
				"job_id": JOBS[index % 2].0,
				"start_at": Self::local(hours.since),
				"end_at": Self::local(hours.until),
				"notes": (index == 3).then_some("Stocktake"),
				"is_deleted": false,
				"timezone": ZONE,
			});
			let mut shift = json!({
				"id": Self::shift_id(index),
				"draft_shift_details": details,
				"version": 1,
				"created_at": after(-40 * DAY),
				"updated_at": after(-40 * DAY),
			});
			if index % 2 == 1 {
				shift["published_shift_details"] = details;
			}
			self.shifts.push(shift);
			self.timecards.push(Self::timecard(
				&Self::timecard_id(index),
				&Self::member_id(index % 5),
				hours.since,
				Some(hours.until),
			));
		}
		// 3. one still at it, and what is of the other location
		self.timecards.push(Self::timecard(
			&Self::timecard_id(SHIFTS),
			&Self::member_id(AT_WORK),
			Self::hours(SHIFTS - 1).since,
			None,
		));
		let mut shift = self.shifts[1].clone();
		shift["id"] = json!("MOCKSHIFTELSEWHERE");
		shift["draft_shift_details"]["location_id"] = json!(ELSEWHERE);
		shift["published_shift_details"]["location_id"] = json!(ELSEWHERE);
		self.shifts.push(shift);
		let mut timecard = self.timecards[0].clone();
		timecard["id"] = json!("MOCKTIMECARDELSEWHERE");
		timecard["location_id"] = json!(ELSEWHERE);
		self.timecards.push(timecard);
	}

	fn timecard(
		id: &str,
		person: &str,
		since: Timestamp,
		until: Option<Timestamp>,
	) -> Json {
		json!({
			"id": id,
			"team_member_id": person,
			"location_id": HERE,
			"timezone": ZONE,
			"start_at": Self::local(since),
			"end_at": until.map(Self::local),
			"wage": {
				"title": "Barista",
				"hourly_rate": money(1_100),
				"job_id": JOBS[0].0,
				"tip_eligible": true,
			},
			"declared_cash_tip_money": money(500),
			"status": match until {
				Some(_) => "CLOSED",
				None => "OPEN",
			},
			"version": 1,
			"created_at": after(-DAY),
			"updated_at": after(-DAY),
		})
	}

	/// Plan another shift.
	pub fn plan(&mut self) {
		let mut shift = self.shifts[0].clone();
		let id = self.id("SHIFT");
		shift["id"] = json!(id);
		self.shifts.push(shift.clone());
		self.tell(
			"labor.scheduled_shift.created",
			&id,
			json!({ "scheduled_shift": shift }),
		);
	}

	/// Work some more.
	pub fn work(&mut self) {
		let mut timecard = self.timecards[0].clone();
		let id = self.id("TIMECARD");
		timecard["id"] = json!(id);
		self.timecards.push(timecard.clone());
		self.tell(
			"labor.timecard.created",
			&id,
			json!({ "timecard": timecard }),
		);
	}

	/// Whether what is of `details` is what a search of labor's asks for, its
	/// ranges inclusive.
	fn is_asked(filter: &Json, details: &Json) -> bool {
		let person = &details["team_member_id"];
		// else a shift nobody has is among those of anybody
		let is_theirs = match person.is_null() {
			true => filter["assignment_status"] != "ASSIGNED",
			false => is_among(&filter["team_member_ids"], person),
		};
		let is_ended = match filter["end"].is_null() {
			true => true,
			false => {
				!details["end_at"].is_null()
					&& is_within(&filter["end"], &details["end_at"])
			}
		};
		is_theirs
			&& is_ended
			&& is_among(&filter["location_ids"], &details["location_id"])
			&& is_within(&filter["start"], &details["start_at"])
	}

	/// Copy what is planned over what was told, and tell whoever has it.
	fn publish(&mut self, id: &str, version: &Json) -> Answer {
		let shift = Self::found_mut(&mut self.shifts, id)?;
		Self::check_version(shift, version)?;
		shift["published_shift_details"] = shift["draft_shift_details"].clone();
		shift["version"] = json!(shift["version"].as_i64().unwrap() + 1);
		json!({ "scheduled_shift": shift }).xok()
	}

	/// What Square requires of a shift.
	fn check_shift(details: &Json) -> std::result::Result<(), Refused> {
		for field in ["location_id", "job_id", "start_at", "end_at"] {
			if text(details, field).is_empty() {
				return Err(Refused::request(
					"MISSING_REQUIRED_PARAMETER",
					&format!("`{field}` is required"),
				));
			}
		}
		// in the clock of the location, never another's
		for field in ["start_at", "end_at"] {
			let given = text(details, field);
			let time = Timestamp::parse_rfc3339(given).unwrap();
			if Self::local(time) != given {
				return Err(Refused::request(
					"INVALID_TIME",
					&format!("`{field}` is not in the location's timezone"),
				));
			}
		}
		Ok(())
	}

	fn answer_shifts(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		match (method, path) {
			("POST", ["search"]) => {
				let filter = &ask.body["query"]["filter"];
				let mut shifts = self.shifts.clone();
				shifts.retain(|shift| {
					Self::is_asked(filter, &shift["draft_shift_details"])
						|| Self::is_asked(
							filter,
							&shift["published_shift_details"],
						) && !shift["published_shift_details"].is_null()
				});
				ask.page("scheduled_shifts", shifts, 50)
			}
			("POST", []) => self.once(ask, 128, |seller, body| {
				let mut details =
					body["scheduled_shift"]["draft_shift_details"].clone();
				Self::check_shift(&details)?;
				details["is_deleted"] = json!(false);
				details["timezone"] = json!(ZONE);
				let shift = json!({
					"id": seller.id("SHIFT"),
					"draft_shift_details": details,
					"version": 1,
				});
				seller.shifts.push(shift.clone());
				json!({ "scheduled_shift": shift }).xok()
			}),
			("POST", ["bulk-publish"]) => {
				let asked = ask.body["scheduled_shifts"].as_object().unwrap();
				let mut responses = serde_json::Map::new();
				let mut told = Vec::new();
				for (id, asked) in asked {
					let answer = match self.publish(id, &asked["version"]) {
						Ok(answer) => {
							told.push(id.clone());
							answer
						}
						Err(refused) => refused.1,
					};
					responses.insert(id.clone(), answer);
				}
				self.published.push(told);
				json!({ "responses": responses }).xok()
			}
			("POST", [id, "publish"]) => {
				let id = id.to_string();
				self.once(ask, 128, move |seller, body| {
					let answer = seller.publish(&id, &body["version"])?;
					seller.published.push(vec![id]);
					answer.xok()
				})
			}
			("GET", [id]) => {
				json!({ "scheduled_shift": Self::found(&self.shifts, id)? })
					.xok()
			}
			("PUT", [id]) => {
				let sent = &ask.body["scheduled_shift"];
				let shift = Self::found_mut(&mut self.shifts, id)?;
				Self::check_version(shift, &sent["version"])?;
				let mut details = shift["draft_shift_details"].clone();
				for (field, value) in
					sent["draft_shift_details"].as_object().unwrap()
				{
					match value {
						Json::Null => {
							details.as_object_mut().unwrap().remove(field);
						}
						value => details[field] = value.clone(),
					}
				}
				Self::check_shift(&details)?;
				shift["draft_shift_details"] = details;
				shift["version"] =
					json!(shift["version"].as_i64().unwrap() + 1);
				json!({ "scheduled_shift": shift }).xok()
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}

	fn is_working(&self, person: &Json) -> bool {
		self.timecards.iter().any(|card| {
			card["team_member_id"] == *person && card["status"] == "OPEN"
		})
	}

	fn answer_timecards(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		match (method, path) {
			("POST", ["search"]) => {
				let filter = &ask.body["query"]["filter"];
				let status = text(filter, "status");
				let mut cards = self.timecards.clone();
				cards.retain(|card| {
					Self::is_asked(filter, card)
						&& (status.is_empty() || text(card, "status") == status)
				});
				ask.page("timecards", cards, 200)
			}
			("POST", []) => self.once(ask, 128, |seller, body| {
				let mut card = body["timecard"].clone();
				if seller.is_working(&card["team_member_id"])
					|| time(&card["start_at"]) > Timestamp::now().millis()
				{
					return Err(Refused::request(
						"BAD_REQUEST",
						"The team member has an open timecard.",
					));
				}
				card["id"] = json!(seller.id("TIMECARD"));
				card["status"] = json!("OPEN");
				card["version"] = json!(1);
				seller.timecards.push(card.clone());
				json!({ "timecard": card }).xok()
			}),
			("PUT", [id]) => {
				let held = Self::found_mut(&mut self.timecards, id)?;
				let mut card = ask.body["timecard"].clone();
				Self::check_version(held, &card["version"])?;
				card["id"] = held["id"].clone();
				card["version"] = json!(held["version"].as_i64().unwrap() + 1);
				*held = card.clone();
				json!({ "timecard": card }).xok()
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}

	pub fn answer_people(
		&mut self,
		method: &str,
		path: &[&str],
		ask: &Ask,
	) -> Answer {
		match (method, path) {
			(_, ["customers", rest @ ..]) => {
				self.answer_customers(method, rest, ask)
			}
			(_, ["bookings", rest @ ..]) => {
				self.answer_bookings(method, rest, ask)
			}
			("POST", ["team-members", "search"]) => {
				let filter = &ask.body["query"]["filter"];
				let mut members = self.members.clone();
				members.retain(|member| {
					let place = &member["assigned_locations"]["location_ids"];
					let is_there = place.as_array().is_none_or(|places| {
						places.iter().any(|place| {
							is_among(&filter["location_ids"], place)
						})
					});
					member["status"] == filter["status"] && is_there
				});
				ask.page("team_members", members, 200)
			}
			("GET", ["team-members", "jobs"]) => {
				let jobs = JOBS
					.map(|(id, title)| json!({ "id": id, "title": title }))
					.to_vec();
				ask.page("jobs", jobs, 100)
			}
			(_, ["labor", "scheduled-shifts", rest @ ..]) => {
				self.answer_shifts(method, rest, ask)
			}
			(_, ["labor", "timecards", rest @ ..]) => {
				self.answer_timecards(method, rest, ask)
			}
			_ => Err(Refused::missing(&ask.path)),
		}
	}
}
