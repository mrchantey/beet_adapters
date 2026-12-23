//! What an organizer does at Eventbrite: making an event and what it sells,
//! and putting it before the public.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;
use serde_json::json;

/// An event to be made, a draft nobody else can see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteNewEvent {
	pub name: SmolStr,
	pub times: EventbriteTimes,
	/// What its tickets are sold in, ie `AUD`.
	pub currency: Currency,
	/// To be announced where left out, which some accounts are refused.
	#[serde(default)]
	pub place: Option<EventbritePlace>,
	/// Plain text, a blank line between paragraphs. None is published without
	/// one.
	#[serde(default)]
	pub description: Option<String>,
}

/// What to change of an event, what is left out staying as it is.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct EventbriteEventChange {
	pub name: Option<SmolStr>,
	pub times: Option<EventbriteTimes>,
	pub place: Option<EventbritePlace>,
	/// Plain text, a blank line between paragraphs.
	pub description: Option<String>,
}

/// When an event is, by the clock of where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteTimes {
	/// Ie `2026-07-01T18:30:00`.
	pub start: SmolStr,
	/// Ie `2026-07-01T21:00:00`.
	pub end: SmolStr,
	/// Ie `Australia/Sydney`.
	pub zone: TimeZoneId,
}

/// Where an event is. A venue of the same name the organization has already is
/// used again, and one it has not is added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum EventbritePlace {
	Online,
	Venue(EventbriteVenue),
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct EventbriteVenue {
	pub name: SmolStr,
	/// Ie `1 Example Street`.
	pub street: Option<SmolStr>,
	pub city: Option<SmolStr>,
	/// Two or three letters, ie `NSW`.
	pub region: Option<SmolStr>,
	pub postcode: Option<SmolStr>,
	/// Two letters, ie `AU`.
	pub country: Option<SmolStr>,
}

/// A type of ticket to be sold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventbriteNewTicketType {
	pub name: SmolStr,
	/// `Fixed` in the event's own currency.
	pub price: TicketPrice,
	/// How many there are, which only a `Chosen` price may leave out.
	#[serde(default)]
	pub quantity: Option<u32>,
}

/// An [`EventbriteClient`] that does an act of one token once.
pub struct EventbriteMaker {
	client: EventbriteClient,
	receipts: CallReceipts,
}

impl EventbriteTimes {
	/// Its fields, the instants being what Eventbrite reads.
	fn fields(&self, fields: &mut Map<String, Json>) -> Result {
		let time = |text: &str| ZonedTime::from_local(text, self.zone.clone());
		let span = TimeSpan::new(time(&self.start)?, time(&self.end)?)?;
		for (field, time) in [("start", span.start), ("end", span.end)] {
			fields.insert(
				field.into(),
				json!({
					"timezone": time.zone.as_str(),
					"utc": time.at.format_iso8601_secs(),
				}),
			);
		}
		OK
	}
}

impl EventbriteVenue {
	/// The body of
	/// [Create a Venue](https://www.eventbrite.com/platform/api#/reference/venue/create/create-a-venue).
	fn body(&self) -> Json {
		let address = [
			("address_1", &self.street),
			("city", &self.city),
			("region", &self.region),
			("postal_code", &self.postcode),
			("country", &self.country),
		]
		.into_iter()
		.filter_map(|(field, text)| {
			text.as_ref().map(|text| (field.to_string(), json!(text)))
		})
		.collect::<Map<_, _>>();
		let mut venue = json!({ "name": self.name });
		if !address.is_empty() {
			venue["address"] = Json::Object(address);
		}
		json!({ "venue": venue })
	}
}

impl EventbriteClient {
	/// Make events and what they sell, keeping what came of each in
	/// `receipts`.
	pub fn with_receipts(self, receipts: CallReceipts) -> EventbriteMaker {
		EventbriteMaker {
			client: self,
			receipts,
		}
	}

	/// Change what `change` names of an event, one the public sees being
	/// changed before them.
	pub async fn update_event(
		&self,
		event: TicketedEventId,
		change: EventbriteEventChange,
	) -> Result<TicketedEvent> {
		const ACTION: &str = "update event";
		// 1. as it stands
		let held = self
			.find_event(ACTION, event.as_str())
			.await?
			.ok_or_else(|| Self::no_event(ACTION, &event))?;
		let mut fields = Map::new();
		if let Some(name) = &change.name {
			fields.insert("name".into(), WireHtml::line(name));
		}
		if let Some(times) = &change.times {
			times.fields(&mut fields)?;
		}
		if let Some(description) = &change.description {
			fields.insert(
				"description".into(),
				WireHtml::paragraphs(description),
			);
		}
		let venue =
			self.place_fields(ACTION, change.place, &mut fields).await?;
		if fields.is_empty() {
			return held.read();
		}
		// 2. as asked, answered with no venue
		self.write_event(
			ACTION,
			format!("events/{event}/"),
			fields,
			venue.or(held.venue),
			"read the event, or change it again",
		)
		.await
	}

	/// Put an event before the public, on sale. One that is already is a
	/// success.
	///
	/// # Errors
	/// Errors with what it lacks, ie a description, a ticket or a way to be
	/// paid.
	pub async fn publish(
		&self,
		event: TicketedEventId,
	) -> Result<TicketedEvent> {
		self.turn(event, EventTurn {
			action: "publish event",
			path: "publish",
			done: "published",
			state: TicketedEventState::Published,
		})
		.await
	}

	/// Take an event from the public, a draft again. One that is already is a
	/// success.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] for one with orders, unless it
	/// is a paid one over and paid out.
	pub async fn unpublish(
		&self,
		event: TicketedEventId,
	) -> Result<TicketedEvent> {
		self.turn(event, EventTurn {
			action: "unpublish event",
			path: "unpublish",
			done: "unpublished",
			state: TicketedEventState::Draft,
		})
		.await
	}

	/// Call an event off for good. One that is already is a success.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] for one with orders, which are
	/// refunded first.
	pub async fn cancel(
		&self,
		event: TicketedEventId,
	) -> Result<TicketedEvent> {
		self.turn(event, EventTurn {
			action: "cancel event",
			path: "cancel",
			done: "canceled",
			state: TicketedEventState::Canceled,
		})
		.await
	}

	async fn turn(
		&self,
		event: TicketedEventId,
		turn: EventTurn,
	) -> Result<TicketedEvent> {
		let held = self
			.find_event(turn.action, event.as_str())
			.await?
			.ok_or_else(|| Self::no_event(turn.action, &event))?
			.read()?;
		if held.state == turn.state {
			return held.xok();
		}
		let request = Request::post(format!("events/{event}/{}/", turn.path))
			.with_json_body(&json!({}))?;
		let answer = self
			.send(turn.action, request, Resend::Once {
				look: "read the event, or ask again, which does it once",
			})
			.await?
			.json::<Json>()?;
		match answer[turn.done] == json!(true) {
			true => TicketedEvent {
				state: turn.state,
				..held
			}
			.xok(),
			false => Err(Self::failure(
				turn.action,
				ApiFailureKind::Conflict,
				"Eventbrite answered that it was not done, and not why",
			)),
		}
	}

	/// Add where an event is to `fields`, answering its venue, which is made
	/// where there is none of its name.
	async fn place_fields(
		&self,
		action: &'static str,
		place: Option<EventbritePlace>,
		fields: &mut Map<String, Json>,
	) -> Result<Option<WireVenue>> {
		match place {
			None => None.xok(),
			Some(EventbritePlace::Online) => {
				fields.insert("online_event".into(), json!(true));
				fields.insert("venue_id".into(), json!(null));
				None.xok()
			}
			Some(EventbritePlace::Venue(place)) => {
				let venue = self.venue(action, place).await?;
				fields.insert("online_event".into(), json!(false));
				fields.insert("venue_id".into(), json!(venue.id));
				Some(venue).xok()
			}
		}
	}

	async fn venue(
		&self,
		action: &'static str,
		place: EventbriteVenue,
	) -> Result<WireVenue> {
		if place.name.trim().is_empty() {
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				"a venue has a name",
			));
		}
		// 1. one there is
		let path = self.path("venues").await?;
		let mut cursor = None;
		loop {
			let page = self
				.page::<WireVenue>(
					"list venues",
					"venues",
					Request::get(&path),
					cursor,
				)
				.await?;
			let found = page
				.items
				.into_iter()
				.find(|held| held.is_at(&place.name, place.street.as_deref()));
			if let Some(venue) = found {
				return venue.xok();
			}
			cursor = page.next;
			if cursor.is_none() {
				break;
			}
		}
		// 2. or another
		self.send(
			"add venue",
			Request::post(&path).with_json_body(&place.body())?,
			Resend::Once {
				look: "ask again, a venue of that name being used if it is \
				       there",
			},
		)
		.await?
		.json::<WireVenue>()
	}

	/// Write `fields` to `path`, answering the event, which is at `venue`.
	async fn write_event(
		&self,
		action: &'static str,
		path: String,
		fields: Map<String, Json>,
		venue: Option<WireVenue>,
		look: &'static str,
	) -> Result<TicketedEvent> {
		let request =
			Request::post(path).with_json_body(&json!({ "event": fields }))?;
		let mut written = self
			.send(action, request, Resend::Once { look })
			.await?
			.json::<WireEvent>()?;
		written.venue =
			venue.filter(|venue| Some(&venue.id) == written.venue_id.as_ref());
		written.read()
	}
}

/// An event going from one state to another.
struct EventTurn {
	action: &'static str,
	path: &'static str,
	/// What the answer says is true of it.
	done: &'static str,
	state: TicketedEventState,
}

impl EventbriteMaker {
	/// Make an event, a draft until it is published.
	pub fn create_event(
		&self,
		new: EventbriteNewEvent,
		token: CallToken,
	) -> Reply<TicketedEvent> {
		const ACTION: &str = "create event";
		let (client, again) = (self.client.clone(), self.client.clone());
		let arguments = new.clone();
		CallReceipts::once(
			Some(&self.receipts),
			"eventbrite/create-event",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let mut fields = Map::new();
					fields.insert("name".into(), WireHtml::line(&new.name));
					fields.insert(
						"currency".into(),
						json!(new.currency.as_str()),
					);
					new.times.fields(&mut fields)?;
					if let Some(description) = &new.description {
						fields.insert(
							"description".into(),
							WireHtml::paragraphs(description),
						);
					}
					let path = client.path("events").await?;
					let venue = client
						.place_fields(ACTION, new.place, &mut fields)
						.await?;
					client
						.write_event(
							ACTION,
							path,
							fields,
							venue,
							"list the events, it being a draft among them",
						)
						.await
				})
			},
			|made| vec![made.id.as_str().into()],
			move |made| {
				Box::pin(async move {
					let made = made.first().cloned().unwrap_or_default();
					again
						.event(TicketedEventId::parse(&made)?)
						.await?
						.ok_or_else(|| {
							bevyhow!("it made the event `{made}`, since gone")
						})
				})
			},
		)
	}

	/// Sell another type of ticket to an event.
	pub fn create_ticket_type(
		&self,
		event: TicketedEventId,
		new: EventbriteNewTicketType,
		token: CallToken,
	) -> Reply<TicketType> {
		const ACTION: &str = "create ticket type";
		let (client, again) = (self.client.clone(), self.client.clone());
		let (arguments, sold) = ((event.clone(), new.clone()), event.clone());
		CallReceipts::once(
			Some(&self.receipts),
			"eventbrite/create-ticket-type",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					client.own_event(ACTION, &event).await?;
					let mut class = json!({ "name": new.name });
					match new.price {
						TicketPrice::Free => class["free"] = json!(true),
						TicketPrice::Chosen => class["donation"] = json!(true),
						TicketPrice::Fixed(price) => {
							class["cost"] = json!(WireMoney::write(price))
						}
						TicketPrice::Unknown(price) => {
							return Err(EventbriteClient::failure(
								ACTION,
								ApiFailureKind::Invalid,
								format!("`{price}` is no price"),
							));
						}
					}
					if let Some(quantity) = new.quantity {
						class["capacity"] = json!(quantity);
					}
					let request = Request::post(format!(
						"events/{event}/ticket_classes/"
					))
					.with_json_body(&json!({ "ticket_class": class }))?;
					client
						.send(ACTION, request, Resend::Once {
							look: "list the event's ticket types",
						})
						.await?
						.json::<WireTicketClass>()?
						.read()
				})
			},
			|made| vec![made.id.as_str().into()],
			move |made| {
				Box::pin(async move {
					let made = made.first().cloned().unwrap_or_default();
					again
						.ticket_types(sold)
						.await?
						.into_iter()
						.find(|held| held.id.as_str() == made)
						.ok_or_else(|| {
							bevyhow!(
								"it made the ticket type `{made}`, since gone"
							)
						})
				})
			},
		)
	}
}
