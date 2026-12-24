//! What Eventbrite answers, by its
//! [reference](https://www.eventbrite.com/platform/api), only the fields read
//! here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// An id, which every record here has as digits.
pub(crate) struct WireId;

impl WireId {
	const BETWEEN: char = ':';

	/// Whether `id` may be part of a path, which it cannot leave.
	pub fn is_id(id: &str) -> bool {
		!id.is_empty() && id.chars().all(|char| char.is_ascii_digit())
	}

	/// An attendee's id and its event's as one, Eventbrite finding neither
	/// alone.
	fn join(event: &str, id: &str) -> String {
		format!("{event}{}{id}", Self::BETWEEN)
	}

	/// The event's id and its own, `None` for one that is none of
	/// Eventbrite's.
	pub fn split(joined: &str) -> Option<(&str, &str)> {
		joined
			.split_once(Self::BETWEEN)
			.filter(|(event, id)| Self::is_id(event) && Self::is_id(id))
	}
}

pub(crate) struct WireTime;

impl WireTime {
	fn read(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no time of Eventbrite's"))
	}

	/// `request` for what changed at or after `since`, a time being written to
	/// the second.
	pub fn since(request: Request, since: Option<Timestamp>) -> Request {
		match since {
			Some(since) => request
				.with_param("changed_since", &since.format_iso8601_secs()),
			None => request,
		}
	}
}

/// `text` where it says anything.
fn said(text: &Option<SmolStr>) -> Option<SmolStr> {
	text.as_ref()
		.map(|text| SmolStr::new(text.trim()))
		.filter(|text| !text.is_empty())
}

/// A [paginated response](https://www.eventbrite.com/platform/api#/introduction/paginated-responses),
/// its records beside this under a name of their own.
#[derive(Deserialize)]
pub(crate) struct WirePage {
	#[serde(default)]
	continuation: Option<SmolStr>,
	#[serde(default)]
	has_more_items: bool,
}

impl WirePage {
	/// `request` for the page `cursor` names.
	pub fn request(request: Request, cursor: Option<&PageCursor>) -> Request {
		match cursor {
			Some(cursor) => request.with_param("continuation", cursor.as_str()),
			None => request,
		}
	}

	/// The page `answer` is, which calls its items `records`.
	pub fn read<T: DeserializeOwned>(
		records: &'static str,
		answer: &ApiResponse,
	) -> Result<Paged<T>> {
		let mut answer = answer.json::<Json>()?;
		let page = answer
			.get_mut("pagination")
			.map(Json::take)
			.map(serde_json::from_value::<Self>)
			.transpose()?;
		let (Some(page), Some(items)) = (page, answer.get_mut(records)) else {
			bevybail!("the answer holds no page of `{records}`");
		};
		let items = serde_json::from_value::<Vec<T>>(items.take())?;
		let next = match (page.has_more_items, page.continuation) {
			(true, Some(continuation)) => Some(PageCursor::new(continuation)),
			(true, None) => {
				bevybail!("there are more `{records}`, and nothing names them")
			}
			(false, _) => None,
		};
		Paged { items, next }.xok()
	}
}

#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireOrganization {
	pub id: SmolStr,
	pub name: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	pub endpoint_url: String,
}

/// An amount, by its count of the currency's smallest unit.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMoney {
	currency: SmolStr,
	value: i64,
}

impl WireMoney {
	fn read(&self) -> Result<Money> {
		Money::from_minor_units(self.value, Currency::parse(&self.currency)?)
			.xok()
	}

	/// `money` as a ticket's cost is written, ie `USD,4500`.
	pub fn write(money: Money) -> String {
		format!("{},{}", money.currency(), money.minor_units())
	}
}

// ---- events ----

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireEvent {
	pub id: SmolStr,
	name: WireText,
	#[serde(default)]
	url: Option<SmolStr>,
	start: WireZoned,
	end: WireZoned,
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	pub online_event: bool,
	pub organization_id: SmolStr,
	#[serde(default)]
	pub venue_id: Option<SmolStr>,
	/// Asked for beside it.
	#[serde(default)]
	pub venue: Option<WireVenue>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireText {
	#[serde(default)]
	text: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireZoned {
	timezone: SmolStr,
	utc: SmolStr,
}

impl WireZoned {
	fn read(&self) -> Result<ZonedTime> {
		ZonedTime::new(
			WireTime::read(&self.utc)?,
			TimeZoneId::parse(&self.timezone)?,
		)
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireVenue {
	pub id: SmolStr,
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	address: Option<WireAddress>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireAddress {
	#[serde(default)]
	address_1: Option<SmolStr>,
	/// The whole of it on one line.
	#[serde(default)]
	localized_address_display: Option<SmolStr>,
}

impl WireVenue {
	/// Whether it is the place of this name, and of this street where one is
	/// said.
	pub fn is_at(&self, name: &str, street: Option<&str>) -> bool {
		let is_same = |held: Option<SmolStr>, asked: &str| {
			held.is_some_and(|held| {
				held.to_lowercase() == asked.trim().to_lowercase()
			})
		};
		let held = self
			.address
			.as_ref()
			.and_then(|address| said(&address.address_1));
		is_same(said(&self.name), name)
			&& street.is_none_or(|street| is_same(held, street))
	}

	fn place(&self) -> EventPlace {
		let address = self
			.address
			.as_ref()
			.and_then(|address| said(&address.localized_address_display));
		match said(&self.name).or_else(|| address.clone()) {
			Some(name) => EventPlace::Venue { name, address },
			None => EventPlace::Unstated,
		}
	}
}

impl WireEvent {
	pub fn state(&self) -> TicketedEventState {
		match self.status.as_str() {
			"draft" => TicketedEventState::Draft,
			// `completed` once its takings are paid out
			"live" | "started" | "ended" | "completed" => {
				TicketedEventState::Published
			}
			"canceled" => TicketedEventState::Canceled,
			status => TicketedEventState::Unknown(status.into()),
		}
	}

	pub fn read(&self) -> Result<TicketedEvent> {
		TicketedEvent {
			id: TicketedEventId::parse(&self.id)?,
			name: self.name.text.clone().unwrap_or_default(),
			url: said(&self.url).map(Url::parse).transpose()?,
			state: self.state(),
			place: match (&self.venue, self.online_event) {
				(_, true) => EventPlace::Online,
				(Some(venue), false) => venue.place(),
				(None, false) => EventPlace::Unstated,
			},
			sessions: vec![EventSession {
				id: EventSessionId::parse(&self.id)?,
				span: TimeSpan::new(self.start.read()?, self.end.read()?)?,
			}],
		}
		.xok()
	}
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireTicketClass {
	id: SmolStr,
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	free: Option<bool>,
	#[serde(default)]
	donation: Option<bool>,
	#[serde(default)]
	cost: Option<WireMoney>,
	#[serde(default)]
	capacity: Option<u32>,
}

impl WireTicketClass {
	pub fn read(&self) -> Result<TicketType> {
		let is_donation = self.donation == Some(true);
		TicketType {
			id: TicketTypeId::parse(&self.id)?,
			name: self.name.clone().unwrap_or_default(),
			price: match (&self.cost, self.free) {
				_ if is_donation => TicketPrice::Chosen,
				(_, Some(true)) => TicketPrice::Free,
				(Some(cost), _) => TicketPrice::Fixed(cost.read()?),
				(None, _) => TicketPrice::Unknown("unstated".into()),
			},
			// no limit is told of a donation by either
			quantity: self
				.capacity
				.filter(|capacity| !(is_donation && *capacity == 0)),
		}
		.xok()
	}
}

// ---- orders ----

/// An [order](https://www.eventbrite.com/platform/api#/reference/order).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireOrder {
	id: SmolStr,
	created: SmolStr,
	changed: SmolStr,
	#[serde(default)]
	name: Option<SmolStr>,
	#[serde(default)]
	email: Option<SmolStr>,
	pub event_id: SmolStr,
	#[serde(default)]
	status: SmolStr,
	#[serde(default)]
	costs: Option<WireCosts>,
	/// Asked for beside it, `None` where Eventbrite left them out.
	#[serde(default)]
	attendees: Option<Vec<WireAttendee>>,
}

#[derive(Debug, Clone, Deserialize)]
struct WireCosts {
	/// All that was paid, fees and tax among it.
	gross: WireMoney,
}

impl WireOrder {
	/// Those at `path` in any state, only what stands being answered
	/// otherwise, each with its tickets.
	pub fn every(path: String) -> Request {
		Request::get(path)
			.with_param("status", "both")
			.with_param("expand", "attendees")
	}

	pub fn changed(&self) -> Result<Timestamp> { WireTime::read(&self.changed) }
	pub fn id(&self) -> Result<OrderId> { OrderId::parse(&self.id) }

	/// Whether its buyer finished it. `placed` is, and so is any state the
	/// reference only mentions, ie one owed to be paid at the door.
	pub fn is_complete(&self) -> bool {
		!matches!(self.status.as_str(), "started" | "pending" | "abandoned")
	}

	fn buyer(&self) -> Buyer {
		Buyer {
			contact: None,
			name: said(&self.name),
			email: said(&self.email),
		}
	}

	fn total(&self) -> Result<Money> {
		match &self.costs {
			Some(costs) => costs.gross.read(),
			None => bevybail!("the order `{}` says no total", self.id),
		}
	}

	pub fn ticket_order(&self) -> Result<TicketOrder> {
		TicketOrder {
			id: self.id()?,
			event: TicketedEventId::parse(&self.event_id)?,
			buyer: self.buyer(),
			total: self.total()?,
			placed: WireTime::read(&self.created)?,
		}
		.xok()
	}

	/// # Errors
	/// Errors for one placed whose tickets were not answered, without which it
	/// would read as paid in full whatever became of them.
	pub fn order(&self) -> Result<Order> {
		let held = match &self.attendees {
			Some(attendees) => attendees.as_slice(),
			None if self.status != "placed" => &[],
			None => bevybail!(
				"the order `{}` was answered without its tickets",
				self.id
			),
		};
		let count = |is: fn(&WireAttendee) -> bool| {
			held.iter().filter(|held| is(held)).count()
		};
		let tickets = held.len();
		let is_all = |count: usize| tickets > 0 && count == tickets;
		Order {
			id: self.id()?,
			number: self.id.clone(),
			created: WireTime::read(&self.created)?,
			changed: self.changed()?,
			status: match self.status.as_str() {
				"started" | "abandoned" => OrderStatus::Unplaced,
				"pending" | "unpaid" => OrderStatus::Open,
				"placed" if is_all(count(WireAttendee::is_canceled)) => {
					OrderStatus::Canceled
				}
				"placed" => OrderStatus::Completed,
				status => OrderStatus::Unknown(status.into()),
			},
			payment: match self.status.as_str() {
				"started" | "abandoned" | "unpaid" => OrderPayment::Unpaid,
				"pending" => OrderPayment::Pending,
				"placed" => match count(|held| held.refunded) {
					0 => OrderPayment::Paid,
					refunded if is_all(refunded) => OrderPayment::Refunded,
					_ => OrderPayment::PartlyRefunded,
				},
				status => OrderPayment::Unknown(status.into()),
			},
			total: self.total()?,
			buyer: self.buyer(),
			is_test: false,
			lines: Self::lines(held),
		}
		.xok()
	}

	/// Its tickets, those of one type together, in the order bought.
	fn lines(held: &[WireAttendee]) -> Vec<OrderLine> {
		let mut types = Vec::<(&SmolStr, &SmolStr, i128)>::new();
		for held in held {
			match types
				.iter_mut()
				.find(|(id, ..)| **id == held.ticket_class_id)
			{
				Some((_, _, count)) => *count += 1,
				None => types.push((
					&held.ticket_class_id,
					&held.ticket_class_name,
					1,
				)),
			}
		}
		types
			.into_iter()
			.map(|(_, name, count)| OrderLine {
				name: name.clone(),
				variant: None,
				quantity: Decimal::from_millionths(count * 1_000_000),
			})
			.collect()
	}
}

/// An [attendee](https://www.eventbrite.com/platform/api#/reference/attendee),
/// one ticket and whoever holds it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAttendee {
	id: SmolStr,
	changed: SmolStr,
	event_id: SmolStr,
	order_id: SmolStr,
	ticket_class_id: SmolStr,
	#[serde(default)]
	ticket_class_name: SmolStr,
	#[serde(default)]
	profile: Option<WireProfile>,
	#[serde(default)]
	checked_in: bool,
	#[serde(default)]
	cancelled: bool,
	#[serde(default)]
	refunded: bool,
}

/// Where somebody lives, their age and their employer among it, none of which
/// is parsed.
#[derive(Debug, Clone, Deserialize)]
struct WireProfile {
	#[serde(default)]
	name: Option<SmolStr>,
}

impl WireAttendee {
	pub fn changed(&self) -> Result<Timestamp> { WireTime::read(&self.changed) }

	pub fn id(&self) -> Result<AttendeeId> {
		AttendeeId::parse(&WireId::join(&self.event_id, &self.id))
	}

	fn is_canceled(&self) -> bool { self.cancelled || self.refunded }

	pub fn read(&self) -> Result<TicketAttendee> {
		TicketAttendee {
			id: self.id()?,
			order: Some(OrderId::parse(&self.order_id)?),
			event: TicketedEventId::parse(&self.event_id)?,
			session: EventSessionId::parse(&self.event_id)?,
			ticket_type: Some(TicketTypeId::parse(&self.ticket_class_id)?),
			ticket_type_name: self.ticket_class_name.clone(),
			name: self
				.profile
				.as_ref()
				.and_then(|profile| said(&profile.name)),
			state: match self.is_canceled() {
				true => TicketState::Canceled,
				false => TicketState::Valid,
			},
			checked_in: self.checked_in,
		}
		.xok()
	}
}

// ---- what is written ----

/// Text as Eventbrite takes a name or a description, which is HTML.
pub(crate) struct WireHtml;

impl WireHtml {
	pub fn line(text: &str) -> Json {
		json!({ "html": html_ext::escape_xml_text(text.trim()) })
	}

	/// A paragraph for each that a blank line parts.
	pub fn paragraphs(text: &str) -> Json {
		let html = text
			.replace("\r\n", "\n")
			.split("\n\n")
			.map(str::trim)
			.filter(|part| !part.is_empty())
			.map(|part| {
				let part = html_ext::escape_xml_text(part);
				format!("<p>{}</p>", part.replace('\n', "<br>"))
			})
			.collect::<String>();
		json!({ "html": html })
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn joins_ids_that_stay_in_a_path() {
		WireId::split("12:34").xpect_eq(Some(("12", "34")));
		for joined in ["12", "12:", ":34", "12:34:5", "12:../../users/me"] {
			WireId::split(joined).xpect_none();
		}
	}

	#[beet::test]
	fn writes_text_as_html() {
		WireHtml::paragraphs("Bread & butter,\nby <hand>.\n\n\nBring jars.")
			["html"]
			.xpect_eq(json!(
				"<p>Bread &amp; butter,<br>by &lt;hand&gt;.</p>\
				 <p>Bring jars.</p>"
			));
	}
}
