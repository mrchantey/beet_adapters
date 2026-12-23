//! The nights a [`CloudbedsProperty`] sells, a unit being a room type.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// One interval to write, and the rate it is of.
struct RateInterval {
	rate_id: WireText,
	interval: serde_json::Value,
}

impl StayProvider for CloudbedsProperty {
	fn units(&self) -> Reply<Vec<Unit>> {
		let this = self.clone();
		Box::pin(async move {
			let mut units = Vec::new();
			let mut page = None;
			loop {
				let request = Request::get("getRoomTypes")
					.with_param("propertyIDs", &this.property_id().await?);
				let (request, number) =
					WireList::<WireRoomType>::page(request, page.as_ref())?;
				let answer = this
					.read::<WireList<WireRoomType>>("list room types", request)
					.await?
					.paged(number, |held| held.read().map(Some))?;
				units.extend(answer.items);
				page = answer.next;
				if page.is_none() {
					return units.xok();
				}
			}
		})
	}

	fn nights(&self, unit: UnitId, nights: DateRange) -> Reply<Vec<Night>> {
		let this = self.clone();
		Box::pin(async move {
			let action = "list nights";
			let currency = this.currency().await?;
			let rates = this.rates(action, &unit, nights).await?;
			let held = this
				.named_rate(action, &unit, &rates)?
				.nights
				.as_deref()
				.unwrap_or_default();
			let (first, last) = nights.to_days()?;
			(0..=first.days_until(last))
				.map(|day| {
					let date = first.add_days(day);
					match held.iter().find(|night| night.date.0 == date) {
						Some(night) => night.read(currency),
						None => WireNight::absent(date).xok(),
					}
				})
				.collect()
		})
	}

	/// Each update is checked against the rate it is of, and those that can be
	/// written are, whatever becomes of the rest.
	fn set_nights(&self, updates: Vec<NightsUpdate>) -> Reply<NightsWrite> {
		/// The most one call takes.
		const INTERVALS: usize = 30;
		let this = self.clone();
		Box::pin(async move {
			let currency = this.currency().await?;
			let mut refused = Vec::new();
			let mut intervals = Vec::new();
			let mut units = HashMap::<WireText, UnitId>::default();
			// 1. what each is to write, or why it cannot
			for update in updates {
				match this.interval(&update, currency).await? {
					Ok(interval) => {
						units.insert(
							interval.rate_id.clone(),
							update.unit.clone(),
						);
						intervals.push(interval);
					}
					Err(why) => refused.push((update.unit, update.nights, why)),
				}
			}
			// 2. written, a call to each few
			let mut written = NightsWrite::Applied;
			for intervals in intervals.chunks(INTERVALS) {
				let updates = match this.write_rates(intervals).await? {
					Some(updates) => updates,
					None => {
						written = NightsWrite::Pending;
						continue;
					}
				};
				for update in updates {
					let (Some(why), Some(unit)) =
						(update.refusal(), units.get(&update.rate_id))
					else {
						continue;
					};
					let nights = DateRange::days(update.start.0, update.end.0)?;
					refused.push((unit.clone(), nights, why));
				}
			}
			match refused.is_empty() {
				true => written.xok(),
				false => Err(BookingError::NightsRefused { refused }.into()),
			}
		})
	}

	fn book(&self, stay: NewStay, _token: CallToken) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let action = "book a stay";
			// asked for first, after which only the booking can fail
			let currency = this.currency().await?;
			let fields = this.new_reservation(action, &stay).await?;
			let booked = this
				.write::<WireBooked>(
					action,
					Request::post("postReservation"),
					fields,
					Resend::Once {
						look: "look for the guest among the property's \
						       reservations, by `bookings/list` of the day \
						       they arrive",
					},
				)
				.await?;
			let BookFor::New { name, email, phone } = stay.guest else {
				bevybail!("a known guest was refused before booking");
			};
			// as it was made, since another call could only fail in its place
			Booking {
				id: BookingId::parse(&booked.reservation_id.0)?,
				status: match booked.status.as_str() {
					WireReservation::REQUESTED => {
						BookingStatus::Requested { until: None }
					}
					_ => BookingStatus::Confirmed,
				},
				reserved: Reserved::Stay {
					rooms: stay.rooms,
					adults: stay.adults,
					children: stay.children,
				},
				guest: Guest {
					contact: booked
						.guest_id
						.map(|id| ContactId::parse(&id.0))
						.transpose()?,
					name: Some(name),
					email: Some(email),
					phone,
				},
				channel: None,
				total: booked
					.total
					.map(|total| total.to_money(currency))
					.transpose()?,
			}
			.xok()
		})
	}
}

impl CloudbedsProperty {
	/// Every rate of a unit, night by night. A window holding no priced night
	/// is refused or answered with none, so its rates are then found in the
	/// year ahead, with no nights of their own.
	async fn rates(
		&self,
		action: &'static str,
		unit: &UnitId,
		nights: DateRange,
	) -> Result<Vec<WireRate>> {
		let (first, last) = nights.to_days()?;
		// to the day they leave
		match self.ask_rates(action, unit, first, last.add_days(1)).await {
			Ok(rates) if !rates.is_empty() => return rates.xok(),
			Err(err) if !Self::is_unpriced(&err) => return Err(err),
			_ => {}
		}
		let today = Date::today();
		let mut rates = self
			.ask_rates(action, unit, today, today.add_days(365))
			.await?;
		for rate in &mut rates {
			rate.nights = None;
		}
		rates.xok()
	}

	/// Whether `getRatePlans` refused a window for holding no priced night.
	fn is_unpriced(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.message.contains("No rate found"))
	}

	async fn ask_rates(
		&self,
		action: &'static str,
		unit: &UnitId,
		arrival: Date,
		departure: Date,
	) -> Result<Vec<WireRate>> {
		let request = Request::get("getRatePlans")
			.with_param("propertyIDs", &self.property_id().await?)
			.with_param("roomTypeID", unit.as_str())
			.with_param("startDate", &arrival.to_string())
			.with_param("endDate", &departure.to_string())
			.with_param("detailedRates", "true");
		let rates = self.read::<WireList<WireRate>>(action, request).await?;
		rates.data.xok()
	}

	/// The one of a unit's `rates` the tag names.
	fn named_rate<'a>(
		&self,
		action: &'static str,
		unit: &UnitId,
		rates: &'a [WireRate],
	) -> Result<&'a WireRate> {
		let named = rates
			.iter()
			.filter(|rate| rate.is_named(self.rate.as_ref()))
			.collect::<Vec<_>>();
		let names = |rates: &mut dyn Iterator<Item = &WireRate>| {
			rates
				.map(|rate| format!("`{}`", rate.name()))
				.collect::<Vec<_>>()
				.join(", ")
		};
		let asked = self.rate.as_deref().unwrap_or("the base rate");
		match named.as_slice() {
			[rate] => (*rate).xok(),
			[] => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!(
					"room type `{unit}` has no rate `{asked}`, only [{}]",
					names(&mut rates.iter())
				),
			)),
			_ => Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!(
					"room type `{unit}` has {} rates named `{asked}`: name one \
					 by its id",
					named.len()
				),
			)),
		}
	}

	/// What an update writes, or why Cloudbeds could not.
	async fn interval(
		&self,
		update: &NightsUpdate,
		currency: Currency,
	) -> Result<Result<RateInterval, String>> {
		let action = "find the rate of nights";
		let (first, last) = update.nights.to_days()?;
		let rates = self.rates(action, &update.unit, update.nights).await?;
		let rate = self.named_rate(action, &update.unit, &rates)?;
		// 1. the price, which only a rate of its own has
		if let Some(price) = update.price {
			if rate.is_derived {
				return Ok(Err(format!(
					"the price of `{}` follows another rate's",
					rate.name()
				)));
			}
			if price.currency() != currency {
				return Ok(Err(format!(
					"the property sells in {currency}, not {}",
					price.currency()
				)));
			}
		}
		// 2. off sale at one rate is no use while another sells the same rooms
		if update.on_sale == Some(false)
			&& let Some(open) = rates.iter().find(|other| {
				other.rate_id != rate.rate_id
					&& other.nights.iter().flatten().any(|night| {
						(first..=last).contains(&night.date.0)
							&& night.is_for_sale()
					})
			}) {
			return Ok(Err(format!(
				"`{}` sells the same rooms on some of them: take them off \
				 sale there first",
				open.name()
			)));
		}
		// 3. only what is asked, the rest being left as it is
		let mut interval = json!({
			"startDate": first.to_string(),
			"endDate": last.to_string(),
		});
		if let Some(price) = update.price {
			interval["rate"] = json!(Decimal::from(price));
		}
		if let Some(nights) = update.min_nights {
			interval["minLos"] = json!(nights.max(1));
		}
		if let Some(on_sale) = update.on_sale {
			interval["blocked"] = json!(!on_sale);
		}
		Ok(Ok(RateInterval {
			rate_id: rate.rate_id.clone(),
			interval,
		}))
	}

	/// Write intervals, answering what became of each, `None` where that is not
	/// known yet: Cloudbeds writes them in its own time.
	async fn write_rates(
		&self,
		intervals: &[RateInterval],
	) -> Result<Option<Vec<WireRateUpdate>>> {
		/// How often to look, and how long between.
		const LOOKS: usize = 3;
		const WAIT: Duration = Duration::from_secs(2);
		let rates = intervals
			.iter()
			.map(|interval| {
				json!({
					"rateID": interval.rate_id.0,
					"interval": [interval.interval],
				})
			})
			.collect::<Vec<_>>();
		let request = Request::post("patchRate")
			.with_json_body(&json!({ "rates": rates }))?;
		let job_id = self
			.api
			.send("write nights", request, Resend::Safe)
			.await?
			.json::<WireRateWrite>()?
			.job;
		for look in 0..LOOKS {
			if look > 0 {
				Self::wait(WAIT).await;
			}
			let request = Request::get("getRateJobs")
				.with_param("jobReferenceID", &job_id.0);
			// it is accepted, whatever becomes of the look
			let found = match self
				.read::<WireList<WireRateJob>>("look at a rate job", request)
				.await
			{
				Ok(found) => found.data.into_iter().next(),
				Err(err) => {
					warn!(
						"nights were sent, and how they went is unread: {err}"
					);
					return None.xok();
				}
			};
			match found {
				Some(job) if job.status == "completed" => {
					return job.updates.xsome().xok();
				}
				Some(job) if job.status == "error" => {
					let is_told = job
						.updates
						.iter()
						.any(|update| update.refusal().is_some());
					return match is_told {
						true => job.updates.xsome().xok(),
						false => Err(Self::failure(
							"write nights",
							ApiFailureKind::Invalid,
							format!(
								"job `{}` failed and says not where: read the \
								 nights to know which were written",
								job_id.0
							),
						)),
					};
				}
				_ => {}
			}
		}
		None.xok()
	}

	/// Sleep for `wait`, the future `Send` on every target: a js timer is
	/// polled only on the thread that made it.
	async fn wait(wait: Duration) {
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(wait)).await;
			} else {
				time_ext::sleep(wait).await;
			}
		}
	}

	/// The form of a new reservation, or why Cloudbeds could not hold it.
	async fn new_reservation(
		&self,
		action: &'static str,
		stay: &NewStay,
	) -> Result<Vec<(String, String)>> {
		let unsupported = |ability: &str, tried: &'static str| {
			BevyError::from(Unsupported {
				product: self.id(),
				ability: ability.into(),
				tried,
			})
		};
		// 1. refuse what would be dropped
		if stay.total.is_some() {
			return Err(unsupported(
				"price of a booking's own",
				"`postReservation` takes a rate and no amount, so price the \
				 nights by `stays/set-nights`",
			));
		}
		let Some(nights) = stay.rooms.first().map(|room| room.nights) else {
			bevybail!("a stay is of at least one room");
		};
		if stay.rooms.iter().any(|room| room.nights != nights) {
			return Err(unsupported(
				"booking of rooms for different nights",
				"`postReservation` takes one arrival and one departure",
			));
		}
		let BookFor::New { name, email, phone } = &stay.guest else {
			return Err(unsupported(
				"known guests",
				"`postReservation` takes a guest's name and never the id of \
				 one",
			));
		};
		let Some((given_name, family_name)) = name.trim().rsplit_once(' ')
		else {
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				"Cloudbeds keeps a guest by a first and a last name, and one \
				 was given",
			));
		};
		// 2. when, and whom for
		let (first, last) = nights.to_days()?;
		let mut fields = vec![
			("startDate".to_string(), first.to_string()),
			("endDate".into(), last.add_days(1).to_string()),
			("guestFirstName".into(), given_name.trim().into()),
			("guestLastName".into(), family_name.into()),
			("guestEmail".into(), email.to_string()),
			("paymentMethod".into(), self.payment_method.to_string()),
		];
		if let Some(phone) = phone {
			fields.push(("guestPhone".into(), phone.to_string()));
		}
		if let Some(home) = &stay.home {
			fields.push(("guestCountry".into(), home.country.to_string()));
			fields.push(("guestZip".into(), home.postcode.to_string()));
		}
		if let Some(notice) = stay.notice {
			let is_told = notice == Notice::Send;
			fields.push(("sendEmailConfirmation".into(), is_told.to_string()));
		}
		// 3. each room by itself at the tag's rate, its share of the guests
		// beside it
		let count = stay.rooms.len() as u32;
		let share = |guests: u32, index: u32| {
			guests / count + (index < guests % count) as u32
		};
		for (index, room) in (0..).zip(&stay.rooms) {
			for (list, quantity) in [
				("rooms", 1),
				("adults", share(stay.adults, index)),
				("children", share(stay.children, index)),
			] {
				fields.push((
					format!("{list}[{index}][roomTypeID]"),
					room.unit.to_string(),
				));
				fields.push((
					format!("{list}[{index}][quantity]"),
					quantity.to_string(),
				));
			}
			if self.rate.is_some() {
				let rates = self.rates(action, &room.unit, nights).await?;
				let rate = self.named_rate(action, &room.unit, &rates)?;
				fields.push((
					format!("rooms[{index}][roomRateID]"),
					rate.rate_id.0.to_string(),
				));
			}
		}
		fields.xok()
	}
}
