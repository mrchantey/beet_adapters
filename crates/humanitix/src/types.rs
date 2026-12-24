//! What Humanitix answers, by
//! [its schema](https://developer.humanitix.com/v1/documentation/json), only
//! the fields read here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An id beneath an event's, the two joined, since Humanitix finds an order or
/// a ticket only by the event it is of.
pub(crate) struct EventPart;

impl EventPart {
	const BETWEEN: char = ':';

	pub fn join(event: &str, id: &str) -> String {
		format!("{event}{}{id}", Self::BETWEEN)
	}

	/// The event's id and its own, `None` for one that is none of Humanitix's,
	/// which refuses it as malformed.
	pub fn split(joined: &str) -> Option<(&str, &str)> {
		joined
			.split_once(Self::BETWEEN)
			.filter(|(event, id)| Self::is_id(event) && Self::is_id(id))
	}

	/// Every id is 24 hexadecimal digits.
	pub fn is_id(id: &str) -> bool {
		id.len() == 24 && id.chars().all(|char| char.is_ascii_hexdigit())
	}
}

/// An amount in a currency's own major units, a JSON double, so rounded to what
/// the currency holds.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct WireAmount(f64);

impl WireAmount {
	pub fn read(self, currency: &str) -> Result<Money> {
		let currency = Currency::parse(currency)?;
		let places = currency.decimal_digits() as usize;
		Money::parse_decimal(&format!("{:.places$}", self.0), currency)
	}

	fn is_free(self) -> bool { self.0 == 0. }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireEvent {
	#[serde(rename = "_id")]
	pub id: SmolStr,
	currency: SmolStr,
	name: SmolStr,
	#[serde(default)]
	url: Option<SmolStr>,
	published: bool,
	timezone: SmolStr,
	#[serde(default)]
	start_date: Option<SmolStr>,
	#[serde(default)]
	end_date: Option<SmolStr>,
	#[serde(default)]
	event_location: Option<WireLocation>,
	#[serde(default)]
	dates: Vec<WireDate>,
	#[serde(default)]
	ticket_types: Vec<WireTicketType>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireLocation {
	#[serde(rename = "type")]
	kind: SmolStr,
	#[serde(default)]
	venue_name: Option<SmolStr>,
	#[serde(default)]
	address: Option<SmolStr>,
	#[serde(default)]
	instructions: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDate {
	#[serde(rename = "_id", default)]
	id: Option<SmolStr>,
	start_date: SmolStr,
	end_date: SmolStr,
	#[serde(default)]
	deleted: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireTicketType {
	#[serde(rename = "_id", default)]
	id: Option<SmolStr>,
	name: SmolStr,
	#[serde(default)]
	price: Option<WireAmount>,
	#[serde(default)]
	price_range: Option<WireChoice>,
	#[serde(default)]
	price_options: Option<WireChoice>,
	#[serde(default)]
	quantity: Option<u32>,
	#[serde(default)]
	is_donation: bool,
}

/// A way for the buyer to say what they pay, where it is on.
#[derive(Debug, Clone, Deserialize)]
struct WireChoice {
	#[serde(default)]
	enabled: bool,
}

/// `text` as a moment, by the schema's `date-time`.
fn time(text: &str) -> Result<Timestamp> {
	Timestamp::parse_rfc3339(text)
		.ok_or_else(|| bevyhow!("`{text}` is no time of Humanitix's"))
}

/// `text` where it says anything.
fn said(text: &Option<SmolStr>) -> Option<SmolStr> {
	text.as_ref()
		.map(|text| SmolStr::new(text.trim()))
		.filter(|text| !text.is_empty())
}

/// Somebody's two names as one.
fn full_name(
	first: &Option<SmolStr>,
	last: &Option<SmolStr>,
) -> Option<SmolStr> {
	let names = [first, last]
		.into_iter()
		.filter_map(said)
		.collect::<Vec<_>>();
	(!names.is_empty()).then(|| names.join(" ").into())
}

impl WireLocation {
	fn read(&self) -> EventPlace {
		let address = said(&self.address);
		let venue = said(&self.venue_name);
		match self.kind.as_str() {
			"online" => EventPlace::Online,
			"toBeAnnounced" => EventPlace::Unstated,
			_ => match (venue, address, said(&self.instructions)) {
				(Some(name), address, _) => EventPlace::Venue { name, address },
				(None, Some(address), _) => EventPlace::Venue {
					name: address.clone(),
					address: Some(address),
				},
				// the host's own words for it
				(None, None, Some(name)) => EventPlace::Venue {
					name,
					address: None,
				},
				(None, None, None) => EventPlace::Unstated,
			},
		}
	}
}

impl WireEvent {
	pub fn read(&self) -> Result<TicketedEvent> {
		let zone = TimeZoneId::parse(&self.timezone)?;
		let session = |id: &SmolStr, start: &str, end: &str| {
			EventSession {
				id: EventSessionId::parse(id)?,
				span: TimeSpan::new(
					ZonedTime::new(time(start)?, zone.clone()),
					ZonedTime::new(time(end)?, zone.clone()),
				)?,
			}
			.xok::<BevyError>()
		};
		let mut sessions = self
			.dates
			.iter()
			.filter(|date| !date.deleted)
			.map(|date| {
				let id = date.id.as_ref().unwrap_or(&self.id);
				session(id, &date.start_date, &date.end_date)
			})
			.collect::<Result<Vec<_>>>()?;
		// one that lists no dates, and says when it is
		if let (true, Some(start), Some(end)) =
			(self.dates.is_empty(), &self.start_date, &self.end_date)
		{
			sessions.push(session(&self.id, start, end)?);
		}
		sessions.sort_by_key(|session| session.span.start.at);
		TicketedEvent {
			id: TicketedEventId::parse(&self.id)?,
			name: self.name.clone(),
			url: said(&self.url).map(Url::parse).transpose()?,
			state: match self.published {
				true => TicketedEventState::Published,
				false => TicketedEventState::Draft,
			},
			place: self
				.event_location
				.as_ref()
				.map_or(EventPlace::Unstated, WireLocation::read),
			sessions,
		}
		.xok()
	}

	/// Those it sells, and those it once did.
	pub fn ticket_types(&self) -> Result<Vec<TicketType>> {
		let mut types = Vec::new();
		for held in &self.ticket_types {
			// one of no id is on no ticket
			let Some(id) = &held.id else {
				continue;
			};
			types.push(TicketType {
				id: TicketTypeId::parse(id)?,
				name: held.name.clone(),
				price: held.price(&self.currency)?,
				quantity: held.quantity,
			});
		}
		types.xok()
	}
}

impl WireTicketType {
	fn price(&self, currency: &str) -> Result<TicketPrice> {
		let is_chosen = self.is_donation
			|| [&self.price_range, &self.price_options]
				.into_iter()
				.flatten()
				.any(|choice| choice.enabled);
		match self.price {
			_ if is_chosen => TicketPrice::Chosen,
			Some(price) if price.is_free() => TicketPrice::Free,
			Some(price) => TicketPrice::Fixed(price.read(currency)?),
			None => TicketPrice::Unknown("unstated".into()),
		}
		.xok()
	}
}

/// A completed purchase, the API answering no other.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOrder {
	#[serde(rename = "_id")]
	id: SmolStr,
	order_name: SmolStr,
	/// Said by every order of a delivery, and not promised of one listed.
	#[serde(default)]
	pub event_id: Option<SmolStr>,
	currency: SmolStr,
	financial_status: SmolStr,
	#[serde(default)]
	invoice: Option<WireInvoice>,
	#[serde(default)]
	first_name: Option<SmolStr>,
	#[serde(default)]
	last_name: Option<SmolStr>,
	#[serde(default)]
	email: Option<SmolStr>,
	#[serde(default)]
	completed_at: Option<SmolStr>,
	/// As it was bought.
	#[serde(default)]
	purchase_totals: Option<WireTotals>,
	/// As it is after any refund.
	#[serde(default)]
	totals: Option<WireTotals>,
	created_at: SmolStr,
	updated_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
struct WireInvoice {
	#[serde(default)]
	paid: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireTotals {
	total: WireAmount,
}

impl WireOrder {
	pub fn changed(&self) -> Result<Timestamp> { time(&self.updated_at) }

	pub fn id(&self, event: &str) -> Result<OrderId> {
		OrderId::parse(&EventPart::join(event, &self.id))
	}

	fn buyer(&self) -> Buyer {
		Buyer {
			contact: None,
			name: full_name(&self.first_name, &self.last_name),
			email: said(&self.email),
		}
	}

	/// What it came to when bought.
	fn total(&self) -> Result<Money> {
		match (&self.purchase_totals, &self.totals) {
			(Some(totals), _) | (None, Some(totals)) => {
				totals.total.read(&self.currency)
			}
			(None, None) if self.financial_status == "free" => {
				WireAmount(0.).read(&self.currency)
			}
			(None, None) => {
				bevybail!("the order `{}` says no total", self.id)
			}
		}
	}

	pub fn ticket_order(&self, event: &str) -> Result<TicketOrder> {
		TicketOrder {
			id: self.id(event)?,
			event: TicketedEventId::parse(event)?,
			buyer: self.buyer(),
			total: self.total()?,
			placed: time(
				self.completed_at.as_ref().unwrap_or(&self.created_at),
			)?,
		}
		.xok()
	}

	pub fn order(&self, event: &str) -> Result<Order> {
		// complete, and said to be paid, before its invoice is
		let is_owed = self
			.invoice
			.as_ref()
			.is_some_and(|invoice| invoice.paid == Some(false));
		Order {
			id: self.id(event)?,
			number: self.order_name.clone(),
			created: time(&self.created_at)?,
			changed: self.changed()?,
			status: OrderStatus::Completed,
			payment: match self.financial_status.as_str() {
				"free" => OrderPayment::Paid,
				"paid" if is_owed => OrderPayment::Unpaid,
				"paid" => OrderPayment::Paid,
				"partiallyRefunded" => OrderPayment::PartlyRefunded,
				"refunded" => OrderPayment::Refunded,
				status => OrderPayment::Unknown(status.into()),
			},
			total: self.total()?,
			buyer: self.buyer(),
			is_test: false,
			lines: Vec::new(),
		}
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTicket {
	#[serde(rename = "_id")]
	id: SmolStr,
	pub event_id: SmolStr,
	order_id: SmolStr,
	event_date_id: SmolStr,
	ticket_type_id: SmolStr,
	ticket_type_name: SmolStr,
	#[serde(default)]
	first_name: Option<SmolStr>,
	#[serde(default)]
	last_name: Option<SmolStr>,
	status: SmolStr,
	check_in: WireCheckIn,
	updated_at: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCheckIn {
	checked_in: bool,
}

impl WireTicket {
	pub fn changed(&self) -> Result<Timestamp> { time(&self.updated_at) }

	pub fn id(&self) -> Result<AttendeeId> {
		AttendeeId::parse(&EventPart::join(&self.event_id, &self.id))
	}

	pub fn read(&self) -> Result<TicketAttendee> {
		TicketAttendee {
			id: self.id()?,
			order: Some(OrderId::parse(&EventPart::join(
				&self.event_id,
				&self.order_id,
			))?),
			event: TicketedEventId::parse(&self.event_id)?,
			session: EventSessionId::parse(&self.event_date_id)?,
			ticket_type: Some(TicketTypeId::parse(&self.ticket_type_id)?),
			ticket_type_name: self.ticket_type_name.clone(),
			name: full_name(&self.first_name, &self.last_name),
			state: match self.status.as_str() {
				"complete" => TicketState::Valid,
				"cancelled" => TicketState::Canceled,
				status => TicketState::Unknown(status.into()),
			},
			checked_in: self.check_in.checked_in,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A double of a sum of cents holds more digits than they do.
	#[beet::test]
	fn reads_amounts() {
		let read = |amount: &str| {
			serde_json::from_str::<WireAmount>(amount)
				.unwrap()
				.read("AUD")
				.unwrap()
				.to_string()
		};
		read("53.98").xpect_eq(read("53.980000000000004"));
		read("50").xpect_eq(read("50.00"));
	}

	#[beet::test]
	fn splits_only_its_own_ids() {
		let event = "5ac598ccd8fe7c0c0f212e2a";
		let joined = EventPart::join(event, "5ac599d1a488620e6cd01d87");
		EventPart::split(&joined)
			.unwrap()
			.xpect_eq((event, "5ac599d1a488620e6cd01d87"));
		for text in ["", event, "a:b", "../tags:5ac599d1a488620e6cd01d87"] {
			EventPart::split(text).xpect_none();
		}
	}
}
