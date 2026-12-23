//! What a [`MindbodyDesk`] can be booked for, a service being a session type.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What a slot is booked by, kept in its [`reference`](OpenSlot::reference).
#[derive(Debug, Clone, Copy, PartialEq)]
enum SlotRef {
	/// Somebody's own time, at a location.
	Time { location: i64, staff: i64 },
	/// A place at a class already on the calendar.
	Class(i64),
}

impl SlotRef {
	fn text(&self) -> SmolStr {
		match self {
			Self::Time { location, staff } => {
				format!("time:{location}:{staff}")
			}
			Self::Class(id) => format!("class:{id}"),
		}
		.into()
	}

	fn parse(text: &str) -> Result<Self> {
		let read = || match text.split(':').collect::<Vec<_>>().as_slice() {
			["time", location, staff] => Self::Time {
				location: location.parse().ok()?,
				staff: staff.parse().ok()?,
			}
			.xsome(),
			["class", id] => Self::Class(id.parse().ok()?).xsome(),
			_ => None,
		};
		read().ok_or_else(|| {
			bevyhow!(
				"`{text}` is no open time of Mindbody's: send a slot back as \
				 it was answered"
			)
		})
	}
}

impl AppointmentProvider for MindbodyDesk {
	/// Every appointment and class. None needs paying first of staff, a pass
	/// the client holds being used where one fits.
	fn services(&self) -> Reply<Vec<Service>> {
		let this = self.clone();
		Box::pin(async move {
			this.session_types()
				.await?
				.into_iter()
				.filter(WireSessionType::is_for_sale)
				.map(|kind| {
					Service {
						id: ServiceId::parse(&kind.id.to_string())?,
						duration: kind.duration(),
						name: kind.name.unwrap_or_default(),
					}
					.xok()
				})
				.collect()
		})
	}

	fn open_slots(
		&self,
		service: ServiceId,
		days: DateRange,
	) -> Reply<Vec<OpenSlot>> {
		let this = self.clone();
		Box::pin(async move {
			let kind = this
				.session_types()
				.await?
				.into_iter()
				.find(|kind| kind.id.to_string() == service.as_str())
				.ok_or_else(|| {
					Self::failure(
						"list open times",
						ApiFailureKind::NotFound,
						format!("there is no service `{service}`"),
					)
				})?;
			let mut slots = match kind.is_class() {
				true => this.class_slots(&service, days).await?,
				false => this.time_slots(&kind, &service, days).await?,
			};
			slots.sort_by_key(|slot| slot.span.start.at);
			slots.xok()
		})
	}

	fn book(
		&self,
		appointment: NewAppointment,
		_token: CallToken,
	) -> Reply<Booking> {
		let this = self.clone();
		Box::pin(async move {
			let NewAppointment {
				slot,
				guest,
				note,
				notice,
			} = appointment;
			let sends = notice == Some(Notice::Send);
			// 1. what is read is read before anything is written
			let zone = this.zone().await?;
			let class = match SlotRef::parse(&slot.reference)? {
				SlotRef::Class(id) => {
					if !note.is_empty() {
						return Err(Self::failure(
							"book a place",
							ApiFailureKind::Invalid,
							"Mindbody keeps no note of a place at a class: \
							 leave it out",
						));
					}
					this.open_class(id).await?.xsome()
				}
				SlotRef::Time { .. } => None,
			};
			// 2. whom it is for, and whether they were made for this
			let (client, is_new) = this.client(guest).await?;
			// 3. their appointment, or their place at a class
			let booked = match (SlotRef::parse(&slot.reference)?, class) {
				(_, Some(class)) => {
					this.join(class, &client, sends, &zone).await
				}
				(SlotRef::Time { location, staff }, _) => {
					let mut body = json!({
						"ClientId": client.id,
						"LocationId": location,
						"StaffId": staff,
						"SessionTypeId": slot.service.as_str().parse::<i64>()?,
						"StartDateTime": WireTime::write(&slot.span.start, &zone)?,
						"EndDateTime": WireTime::write(&slot.span.end, &zone)?,
						"SendEmail": sends,
					});
					if !note.is_empty() {
						body["Notes"] = json!(note);
					}
					this.make(body, &client, &zone).await
				}
				(SlotRef::Class(_), None) => {
					bevybail!("a class is read before it is joined")
				}
			};
			match booked {
				Err(err) if is_new => Err(Self::recorded(err, &client)),
				booked => booked,
			}
		})
	}
}

impl MindbodyDesk {
	async fn session_types(&self) -> Result<Vec<WireSessionType>> {
		self.all("list session types", Request::get("site/sessiontypes"))
			.await
	}

	/// The places left at each class of `service`.
	async fn class_slots(
		&self,
		service: &ServiceId,
		days: DateRange,
	) -> Result<Vec<OpenSlot>> {
		let zone = self.zone().await?;
		let (first, last) = days.to_days()?;
		let now = Timestamp::now();
		let request = Self::classes_between(first, last)
			.with_param("request.sessionTypeIds", service.as_str())
			.with_param("request.hideCanceledClasses", "true");
		let mut slots = Vec::new();
		for class in self.all::<WireClass>("list classes", request).await? {
			let span = class.span(&zone)?;
			let is_open = !class.is_off()
				&& class.places_left() > 0
				&& span.start.at > now
				&& class.service()? == *service
				&& (first..=last).contains(&span.start.date()?);
			if is_open {
				slots.push(OpenSlot {
					service: service.clone(),
					span,
					with: class.with()?,
					places_left: class.places_left(),
					reference: SlotRef::Class(class.id).text(),
				});
			}
		}
		slots.xok()
	}

	/// The times each member of staff is free for `kind`: whenever Mindbody
	/// has one start, within what each has open.
	async fn time_slots(
		&self,
		kind: &WireSessionType,
		service: &ServiceId,
		days: DateRange,
	) -> Result<Vec<OpenSlot>> {
		let zone = self.zone().await?;
		let (first, last) = days.to_days()?;
		let now = Timestamp::now();
		// 1. who has what open, and when one may start
		let request = Request::get("appointment/bookableitems")
			.with_param("request.sessionTypeIds", service.as_str())
			.with_param("request.startDate", &first.to_string())
			.with_param("request.endDate", &last.to_string());
		let open = self
			.all::<WireAvailability>("list open times", request)
			.await?;
		let request = Request::get("appointment/activesessiontimes")
			.with_param("request.sessionTypeIds", service.as_str());
		let starts =
			self.all::<WireStart>("list times of day", request).await?;
		// 2. each start that both allow
		let mut slots = Vec::<OpenSlot>::new();
		for held in open {
			let (Some(staff), Some(location)) = (&held.staff, &held.location)
			else {
				continue;
			};
			let duration =
				held.session_type.as_ref().unwrap_or(kind).duration();
			let since = WireTime::read(&held.start_date_time, &zone)?;
			let until = held.last_start(duration, &zone)?;
			let mut day = since.date()?.max(first);
			let end = ZonedTime::new(until, zone.clone()).date()?.min(last);
			while day <= end {
				for WireStart(start) in &starts {
					let start = ZonedTime::from_local(
						&format!("{day}T{start}"),
						zone.clone(),
					)?;
					let is_open = start.at > now
						&& (since.at..=until).contains(&start.at);
					if !is_open {
						continue;
					}
					let end = ZonedTime::new(start.at + duration, zone.clone());
					let slot = OpenSlot {
						service: service.clone(),
						span: TimeSpan::new(start, end)?,
						with: vec![PractitionerId::parse(
							&staff.id.to_string(),
						)?],
						places_left: 1,
						reference: SlotRef::Time {
							location: location.id,
							staff: staff.id,
						}
						.text(),
					};
					// two stretches of one person's may meet
					if !slots.contains(&slot) {
						slots.push(slot);
					}
				}
				day = day.add_days(1);
			}
		}
		slots.xok()
	}

	/// The class `id`, which has a place left.
	async fn open_class(&self, id: i64) -> Result<WireClass> {
		let action = "get class";
		let class = self.class(action, id).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no class `{id}`"),
			)
		})?;
		match class.is_off() || class.places_left() == 0 {
			true => Err(BookingError::Taken.into()),
			false => class.xok(),
		}
	}

	/// The record of `guest`, and whether it was made for this. A second of the
	/// same name and address Mindbody
	/// [refuses](https://api.mindbodyonline.com/public/v6/swagger/doc), so
	/// that one is theirs.
	async fn client(&self, guest: BookFor) -> Result<(WireClient, bool)> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Added {
			client: WireClient,
		}
		let (name, email, phone) = match guest {
			BookFor::Known(contact) => {
				let action = "get client";
				let request = Request::get("client/clients")
					.with_param("request.clientIDs", contact.as_str())
					.with_param("request.includeInactive", "true");
				let found = self
					.all::<WireClient>(action, request)
					.await?
					.into_iter()
					.find(|client| client.id == contact.as_str());
				return match found {
					Some(client) => (client, false).xok(),
					None => Err(Self::failure(
						action,
						ApiFailureKind::NotFound,
						format!("there is no client `{contact}`"),
					)),
				};
			}
			BookFor::New { name, email, phone } => (name, email, phone),
		};
		// Mindbody keeps the two apart, and says so where it needs both
		let name = name.trim();
		let (first, last) =
			name.rsplit_once(char::is_whitespace).unwrap_or((name, ""));
		let first = first.trim_end();
		let mut body = json!({
			"FirstName": first,
			"LastName": last,
			"Email": email,
		});
		if let Some(phone) = phone {
			body["MobilePhone"] = json!(phone);
		}
		let look = Resend::Once {
			look: "book again, which finds them where they were made",
		};
		let request =
			Request::post("client/addclient").with_json_body(&body)?;
		match self.api.send("create client", request, look).await {
			Ok(made) => (made.json::<Added>()?.client, true).xok(),
			Err(err)
				if matches!(
					Self::refusal(&err),
					Some(ApiFailureKind::Invalid | ApiFailureKind::Conflict)
				) =>
			{
				let same = |held: &Option<SmolStr>, asked: &str| {
					held.as_deref()
						.unwrap_or_default()
						.trim()
						.eq_ignore_ascii_case(asked)
				};
				let request = Request::get("client/clients")
					.with_param("request.searchText", &email)
					.with_param("request.includeInactive", "true");
				let mut found =
					self.all::<WireClient>("find client", request).await?;
				found.retain(|client| {
					same(&client.first_name, first)
						&& same(&client.last_name, last)
						&& same(&client.email, &email)
				});
				match (found.pop(), found.is_empty()) {
					(Some(client), true) => (client, false).xok(),
					// refused for something else
					_ => Err(err),
				}
			}
			Err(err) => Err(err),
		}
	}

	async fn make(
		&self,
		body: serde_json::Value,
		client: &WireClient,
		zone: &TimeZoneId,
	) -> Result<Booking> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Made {
			appointment: WireAppointment,
		}
		let request = Request::post("appointment/addappointment")
			.with_json_body(&body)?;
		self.api
			.send("book appointment", request, Self::LOOK)
			.await?
			.json::<Made>()?
			.appointment
			.read(Some(client), zone)
	}

	async fn join(
		&self,
		class: WireClass,
		client: &WireClient,
		sends: bool,
		zone: &TimeZoneId,
	) -> Result<Booking> {
		#[derive(Deserialize)]
		#[serde(rename_all = "PascalCase")]
		struct Joined {
			visit: WireVisit,
		}
		let request =
			Request::post("class/addclienttoclass").with_json_body(&json!({
				"ClientId": client.id,
				"ClassId": class.id,
				"Waitlist": false,
				"SendEmail": sends,
			}))?;
		self.api
			.send("book a place", request, Self::LOOK)
			.await?
			.json::<Joined>()?
			.visit
			.read(&class, Some(client), zone)
	}

	/// `err`, and that `client` has a record made for this which stays.
	fn recorded(err: BevyError, client: &WireClient) -> BevyError {
		let Some(refused) = err.downcast_ref::<ApiError>() else {
			return err;
		};
		let mut refused = refused.clone();
		refused.failure.message.push_str(&format!(
			". A client record was made for them, `{}`, and stays",
			client.id
		));
		refused.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A booking is made of it, so only what was answered is taken back.
	#[beet::test]
	fn takes_back_its_own_slots() {
		for slot in [
			SlotRef::Time {
				location: 1,
				staff: 20,
			},
			SlotRef::Class(45),
		] {
			SlotRef::parse(&slot.text()).unwrap().xpect_eq(slot);
		}
		for text in ["", "time:1", "time:1:all", "class:", "class:1:2"] {
			SlotRef::parse(text).xpect_err();
		}
	}
}
