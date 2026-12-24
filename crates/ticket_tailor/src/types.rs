//! What Ticket Tailor answers, by
//! [its reference](https://developers.tickettailor.com/docs/intro), only the
//! fields read here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Number;

/// An id of Ticket Tailor's, a word for its kind and its own, ie `ev_40980`.
pub(crate) struct WireId;

impl WireId {
	/// Whether `id` could be one. Any other is never sent, since a filter reads
	/// a comma as the start of another.
	pub fn is_one(id: &str) -> bool {
		!id.is_empty()
			&& id
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '_')
	}
}

/// A page of a list, the newest first.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePage<T> {
	pub data: Vec<T>,
	pub links: WireLinks,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireLinks {
	/// The address of the next page without what this one was filtered by,
	/// `None` after the last.
	pub next: Option<String>,
}

impl WireLinks {
	/// The parameter naming the object the next page is after.
	pub const AFTER: &'static str = "starting_after";

	/// What the next page is after, `None` after the last.
	pub fn after(&self) -> Result<Option<SmolStr>> {
		let Some(next) = &self.next else {
			return None.xok();
		};
		next.split_once('?')
			.map(|(_, query)| query)
			.unwrap_or_default()
			.split('&')
			.filter_map(|field| field.split_once('='))
			.find(|(name, _)| *name == Self::AFTER)
			.map(|(_, after)| SmolStr::new(after))
			.filter(|after| WireId::is_one(after))
			.map(Some)
			.ok_or_else(|| {
				bevyhow!("a list says it goes on, and not from where")
			})
	}
}

/// A flag, which the reference has as `"true"` in its examples and as `true` in
/// its schema.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum WireFlag {
	Bool(bool),
	Text(SmolStr),
}

impl WireFlag {
	pub fn read(&self) -> bool {
		match self {
			Self::Bool(flag) => *flag,
			Self::Text(text) => text == "true",
		}
	}
}

/// `text` where it says anything.
fn said(text: &Option<SmolStr>) -> Option<SmolStr> {
	text.as_ref()
		.map(|text| SmolStr::new(text.trim()))
		.filter(|text| !text.is_empty())
}

/// Somebody's whole name, or the two parts of it as one.
fn full_name(
	whole: &Option<SmolStr>,
	first: &Option<SmolStr>,
	last: &Option<SmolStr>,
) -> Option<SmolStr> {
	said(whole).or_else(|| {
		let names = [first, last]
			.into_iter()
			.filter_map(said)
			.collect::<Vec<_>>();
		(!names.is_empty()).then(|| names.join(" ").into())
	})
}

// ---- the box office ----

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireOverview {
	pub box_office_name: Option<SmolStr>,
}

// ---- events ----

/// One date of an event, a series of them having no more in common here than
/// its name.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvent {
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(default)]
	url: Option<SmolStr>,
	status: SmolStr,
	#[serde(default)]
	online_event: Option<WireFlag>,
	start: WireTime,
	#[serde(default)]
	end: Option<WireTime>,
	timezone: SmolStr,
	currency: SmolStr,
	#[serde(default)]
	venue: Option<WireVenue>,
	#[serde(default)]
	ticket_types: Option<Vec<WireTicketType>>,
}

/// A moment, in seconds.
#[derive(Debug, Clone, Deserialize)]
struct WireTime {
	#[serde(default)]
	unix: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireVenue {
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	postal_code: Option<SmolStr>,
	#[serde(default)]
	country: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireTicketType {
	id: SmolStr,
	name: SmolStr,
	/// In cents, and before `booking_fee`.
	price: Number,
	r#type: SmolStr,
	/// Those issued and those left, where `quantity` is those left alone.
	#[serde(default)]
	quantity_total: Option<i64>,
}

impl WireVenue {
	fn read(&self) -> EventPlace {
		let address =
			said(&self.postal_code).map(|code| match said(&self.country) {
				Some(country) => format!("{code}, {country}").into(),
				None => code,
			});
		match (said(&self.name), address) {
			(Some(name), address) => EventPlace::Venue {
				name,
				address: address.or_else(|| said(&self.country)),
			},
			(None, Some(address)) => EventPlace::Venue {
				name: address.clone(),
				address: Some(address),
			},
			// a country alone is no place
			(None, None) => EventPlace::Unstated,
		}
	}
}

impl WireEvent {
	fn starts(&self) -> Result<Timestamp> {
		match self.start.unix {
			Some(start) => Timestamp::from_secs(start).xok(),
			None => bevybail!("the event `{}` says no start", self.id),
		}
	}

	/// When it ends, or starts where its end was taken away.
	pub fn ends(&self) -> Result<Timestamp> {
		let start = self.starts()?;
		self.end
			.as_ref()
			.and_then(|end| end.unix)
			.map_or(start, |end| Timestamp::from_secs(end).max(start))
			.xok()
	}

	pub fn read(&self) -> Result<TicketedEvent> {
		let zone = TimeZoneId::parse(&self.timezone)?;
		let is_online = self.online_event.as_ref().is_some_and(WireFlag::read);
		TicketedEvent {
			id: TicketedEventId::parse(&self.id)?,
			name: self.name.clone(),
			url: said(&self.url).map(Url::parse).transpose()?,
			state: match self.status.as_str() {
				"draft" => TicketedEventState::Draft,
				"published" | "sales_closed" => TicketedEventState::Published,
				status => TicketedEventState::Unknown(status.into()),
			},
			place: match (is_online, &self.venue) {
				(true, _) => EventPlace::Online,
				(false, Some(venue)) => venue.read(),
				(false, None) => EventPlace::Unstated,
			},
			sessions: vec![EventSession {
				id: EventSessionId::parse(&self.id)?,
				span: TimeSpan::new(
					ZonedTime::new(self.starts()?, zone.clone()),
					ZonedTime::new(self.ends()?, zone),
				)?,
			}],
		}
		.xok()
	}

	pub fn ticket_types(&self) -> Result<Vec<TicketType>> {
		self.ticket_types
			.iter()
			.flatten()
			.map(|held| {
				TicketType {
					id: TicketTypeId::parse(&held.id)?,
					name: held.name.clone(),
					price: held.price(&self.currency)?,
					quantity: held
						.quantity_total
						.and_then(|total| u32::try_from(total).ok()),
				}
				.xok()
			})
			.collect()
	}
}

impl WireTicketType {
	fn price(&self, currency: &str) -> Result<TicketPrice> {
		match self.r#type.as_str() {
			"free" => TicketPrice::Free,
			"paid" => {
				let currency = Currency::parse(currency)?;
				// `number` beside `integer`, so perhaps `600.0`
				let cents = self.price.as_i64().or_else(|| {
					self.price
						.as_f64()
						.filter(|cents| cents.fract() == 0.)
						.map(|cents| cents as i64)
				});
				match cents {
					Some(cents) => TicketPrice::Fixed(Money::from_minor_units(
						cents, currency,
					)),
					None => TicketPrice::Unknown(
						format!("{} cents", self.price).into(),
					),
				}
			}
			kind => TicketPrice::Unknown(kind.into()),
		}
		.xok()
	}
}

// ---- tickets ----

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTicket {
	pub id: SmolStr,
	pub event_id: SmolStr,
	/// None for one given by the API and not bought.
	#[serde(default)]
	order_id: Option<SmolStr>,
	#[serde(default)]
	pub ticket_type_id: Option<SmolStr>,
	/// The product it was sold with.
	#[serde(default)]
	add_on_id: Option<SmolStr>,
	/// What its type was called.
	#[serde(default)]
	description: Option<SmolStr>,
	#[serde(default)]
	full_name: Option<SmolStr>,
	#[serde(default)]
	first_name: Option<SmolStr>,
	#[serde(default)]
	last_name: Option<SmolStr>,
	checked_in: WireFlag,
	status: SmolStr,
	updated_at: i64,
}

impl WireTicket {
	/// Not told to move with a check in.
	pub fn changed(&self) -> Timestamp { Timestamp::from_secs(self.updated_at) }

	/// Whether it lets somebody in, rather than being a voucher for a product.
	pub fn is_admission(&self) -> bool {
		self.ticket_type_id.is_some() || self.add_on_id.is_none()
	}

	pub fn read(&self) -> Result<TicketAttendee> {
		TicketAttendee {
			id: AttendeeId::parse(&self.id)?,
			order: said(&self.order_id)
				.map(|order| OrderId::parse(&order))
				.transpose()?,
			event: TicketedEventId::parse(&self.event_id)?,
			session: EventSessionId::parse(&self.event_id)?,
			ticket_type: said(&self.ticket_type_id)
				.map(|kind| TicketTypeId::parse(&kind))
				.transpose()?,
			ticket_type_name: said(&self.description).unwrap_or_default(),
			name: full_name(&self.full_name, &self.first_name, &self.last_name),
			state: match self.status.as_str() {
				"valid" => TicketState::Valid,
				"voided" => TicketState::Canceled,
				status => TicketState::Unknown(status.into()),
			},
			checked_in: self.checked_in.read(),
		}
		.xok()
	}
}

/// What issuing answers, a list of the one made.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMade {
	pub data: Vec<WireTicket>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireVoided {
	pub id: SmolStr,
	pub voided: WireFlag,
}

/// A scan at the door, `quantity` being 1 in and -1 out.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireCheckIn {
	pub issued_ticket_id: SmolStr,
	pub quantity: i64,
	pub created_at: i64,
}

// ---- orders ----

/// An order as `/v2/orders` has it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireOrder {
	pub id: SmolStr,
	#[serde(default)]
	buyer_details: Option<WireBuyer>,
	created_at: SmolStr,
	/// Null until a basket is paid for.
	#[serde(default)]
	currency: Option<WireCurrency>,
	#[serde(default)]
	line_items: Vec<WireLine>,
	status: SmolStr,
	#[serde(default)]
	total: Option<i64>,
	#[serde(default)]
	transactions: Vec<WireTransaction>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireBuyer {
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	first_name: Option<SmolStr>,
	#[serde(default)]
	last_name: Option<SmolStr>,
	#[serde(default)]
	email: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireCurrency {
	/// How many of its minor unit make a major one, ie 100.
	base_multiplier: i128,
	code: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
struct WireLine {
	/// The event it is for, none for a product a store sold.
	#[serde(default)]
	event_summary: Option<WireLineEvent>,
	#[serde(default)]
	fulfilments: Vec<serde::de::IgnoredAny>,
	#[serde(default)]
	total: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireLineEvent {
	event_id: SmolStr,
}

/// A payment, or a refund of less than nothing.
#[derive(Debug, Clone, Deserialize)]
struct WireTransaction {
	created_at: SmolStr,
	#[serde(default)]
	pending: bool,
}

/// `text` as a moment, by the reference's `date-time`.
fn time(text: &str) -> Result<Timestamp> {
	Timestamp::parse_rfc3339(text)
		.ok_or_else(|| bevyhow!("`{text}` is no time of Ticket Tailor's"))
}

impl WireCurrency {
	/// `amount` of its minor units, as that many of the currency's own.
	fn money(&self, amount: i64) -> Result<Money> {
		let currency = Currency::parse(&self.code)?;
		let units =
			i128::from(amount) * 10i128.pow(currency.decimal_digits() as u32);
		let is_whole =
			self.base_multiplier > 0 && units % self.base_multiplier == 0;
		is_whole
			.then(|| i64::try_from(units / self.base_multiplier).ok())
			.flatten()
			.map(|units| Money::from_minor_units(units, currency))
			.ok_or_else(|| {
				bevyhow!(
					"{amount} at {} to one is no amount of {currency}",
					self.base_multiplier
				)
			})
	}
}

impl WireOrder {
	/// Whether it was ever completed. One canceled since was where anything came
	/// of it. One `pending` is where its tickets were issued, as they are to a
	/// buyer who is to
	/// [pay offline](https://help.tickettailor.com/en/articles/3011516-how-to-set-up-offline-payments),
	/// and else is a basket or a payment not finished.
	pub fn is_purchase(&self) -> Result<bool> {
		let is_issued = self
			.line_items
			.iter()
			.any(|line| !line.fulfilments.is_empty());
		match self.status.as_str() {
			"completed" => true,
			"pending" => is_issued,
			"cancelled" | "canceled" => {
				is_issued
					|| self
						.transactions
						.iter()
						.any(|transaction| !transaction.pending)
			}
			status => bevybail!(
				"the order `{}` is `{status}`, a state nobody documents",
				self.id
			),
		}
		.xok()
	}

	/// The events it is for, one named by two lines twice.
	pub fn events(&self) -> impl Iterator<Item = &SmolStr> {
		self.line_items
			.iter()
			.filter_map(|line| line.event_summary.as_ref())
			.map(|event| &event.event_id)
	}

	/// When it was placed, last paid or last refunded, the only times it says.
	pub fn traced(&self) -> Result<Timestamp> {
		let mut last = time(&self.created_at)?;
		for transaction in &self.transactions {
			last = last.max(time(&transaction.created_at)?);
		}
		last.xok()
	}

	fn total(&self) -> Result<Money> {
		let Some(currency) = &self.currency else {
			bevybail!("the order `{}` names no currency", self.id);
		};
		// what its lines come to, where it does not say
		let lines = || {
			let mut lines = self.line_items.iter().peekable();
			lines.peek()?;
			lines.map(|line| line.total).sum()
		};
		match self.total.or_else(lines) {
			Some(total) => currency.money(total),
			None => bevybail!("the order `{}` says no total", self.id),
		}
	}

	/// This as a purchase of tickets to `event`.
	pub fn read(&self, event: &str) -> Result<TicketOrder> {
		let buyer = self.buyer_details.as_ref();
		TicketOrder {
			id: OrderId::parse(&self.id)?,
			event: TicketedEventId::parse(event)?,
			buyer: Buyer {
				contact: None,
				name: buyer.and_then(|buyer| {
					full_name(&buyer.name, &buyer.first_name, &buyer.last_name)
				}),
				email: buyer.and_then(|buyer| said(&buyer.email)),
			},
			total: self.total()?,
			placed: time(&self.created_at)?,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	#[beet::test]
	fn reads_where_a_list_goes_on() {
		let after = |next: Option<&str>| {
			WireLinks {
				next: next.map(String::from),
			}
			.after()
		};
		after(None).unwrap().xpect_none();
		after(Some("/v1/orders?starting_after=or_120"))
			.unwrap()
			.xpect_eq(Some("or_120".into()));
		after(Some("/v2/orders?limit=100&starting_after=or_120"))
			.unwrap()
			.xpect_eq(Some("or_120".into()));
		// never read as the end
		for next in ["", "/v1/orders", "/v1/orders?starting_after="] {
			after(Some(next)).xpect_err();
		}
	}

	#[beet::test]
	fn knows_an_id() {
		WireId::is_one("ev_40980").xpect_true();
		for id in ["", "ev_1,ev_2", "../v1/orders", "ev_1?limit=1"] {
			WireId::is_one(id).xpect_false();
		}
	}

	/// An amount is counted by its own multiplier, one with no decimals too.
	#[beet::test]
	fn counts_money() {
		let read = |base_multiplier, code: &str, amount| {
			WireCurrency {
				base_multiplier,
				code: code.into(),
			}
			.money(amount)
			.map(|money| money.to_string())
		};
		read(100, "GBP", 6500).unwrap().xpect_eq("65.00 GBP");
		read(1, "JPY", 6500).unwrap().xpect_eq("6500 JPY");
		// a currency of two decimals counted in whole ones
		read(1, "HUF", 6500).unwrap().xpect_eq("6500.00 HUF");
		read(100, "JPY", 6500).unwrap().xpect_eq("65 JPY");
		read(100, "JPY", 6550).xpect_err();
		read(0, "GBP", 6500).xpect_err();
	}

	#[beet::test]
	fn prices_a_ticket() {
		let read = |kind: &str, price: serde_json::Value| {
			serde_json::from_value::<WireTicketType>(json!({
				"id": "tt_1", "name": "Adult", "type": kind, "price": price,
			}))
			.unwrap()
			.price("gbp")
			.unwrap()
		};
		let six = Money::parse("6.00 GBP").unwrap();
		read("paid", json!(600)).xpect_eq(TicketPrice::Fixed(six));
		read("paid", json!(600.0)).xpect_eq(TicketPrice::Fixed(six));
		read("free", json!(0)).xpect_eq(TicketPrice::Free);
		read("paid", json!(600.5))
			.xpect_eq(TicketPrice::Unknown("600.5 cents".into()));
		read("donation", json!(0))
			.xpect_eq(TicketPrice::Unknown("donation".into()));
	}
}
