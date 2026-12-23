//! What more than one of Square's
//! [APIs](https://developer.squareup.com/reference/square) writes alike.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An amount in the
/// [smallest unit](https://developer.squareup.com/docs/build-basics/common-data-types/working-with-monetary-amounts)
/// of its currency.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WireMoney {
	#[serde(default)]
	pub amount: i64,
	pub currency: SmolStr,
}

impl WireMoney {
	pub fn read(&self) -> Result<Money> {
		Money::from_minor_units(self.amount, Currency::parse(&self.currency)?)
			.xok()
	}

	pub fn write(money: Money) -> Self {
		Self {
			amount: money.minor_units(),
			currency: money.currency().as_str().into(),
		}
	}
}

/// A moment, however Square writes it.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Self::parse(&text).map(Self).ok_or("it is no time")
	}
}

impl WireTime {
	/// As RFC 3339, or as an
	/// [event](https://developer.squareup.com/reference/square/events-api/search-events)
	/// may have it, ie `2022-12-22 19:46:43.431652523 +0000 UTC`.
	pub fn parse(text: &str) -> Option<Timestamp> {
		let mut parts = text.split_whitespace();
		let (Some(date), Some(time)) = (parts.next(), parts.next()) else {
			return Timestamp::parse_rfc3339(text).or_else(|| {
				Timestamp::parse_rfc3339(&format!("{}Z", text.trim()))
			});
		};
		let offset = match parts.next() {
			None | Some("UTC") => "Z".to_string(),
			Some(offset) if offset.len() == 5 && offset.is_ascii() => {
				format!("{}:{}", &offset[..3], &offset[3..])
			}
			Some(offset) => offset.into(),
		};
		Timestamp::parse_rfc3339(&format!("{date}T{time}{offset}"))
	}
}

/// A page of any listing, each naming what it lists in its own way. One of
/// nothing leaves the list out.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WirePage<T> {
	#[serde(
		default = "Vec::new",
		alias = "bookings",
		alias = "counts",
		alias = "custom_attribute_definitions",
		alias = "custom_attributes",
		alias = "customers",
		alias = "events",
		alias = "jobs",
		alias = "objects",
		alias = "order_entries",
		alias = "orders",
		alias = "payments",
		alias = "refunds",
		alias = "scheduled_shifts",
		alias = "subscriptions",
		alias = "team_members",
		alias = "timecards"
	)]
	items: Vec<T>,
	#[serde(default)]
	cursor: Option<SmolStr>,
}

impl<T> WirePage<T> {
	pub fn paged(self) -> Paged<T> {
		Paged {
			items: self.items,
			next: self
				.cursor
				.filter(|cursor| !cursor.is_empty())
				.map(PageCursor::new),
		}
	}
}

/// One item, named by what it is.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WireOne<T> {
	#[serde(
		alias = "booking",
		alias = "customer",
		alias = "location",
		alias = "object",
		alias = "order",
		alias = "payment",
		alias = "payment_link",
		alias = "refund",
		alias = "scheduled_shift",
		alias = "subscription"
	)]
	pub item: T,
}

/// What names an item, where nothing else of it is asked for.
#[derive(Deserialize)]
pub(crate) struct WireId {
	pub id: SmolStr,
}

#[derive(Deserialize)]
pub(crate) struct WireLocation {
	#[serde(default)]
	name: Option<SmolStr>,
	id: SmolStr,
	#[serde(default)]
	timezone: Option<SmolStr>,
}

/// Where a location is, and what it is called.
#[derive(Debug, Clone)]
pub(crate) struct Place {
	pub name: SmolStr,
	pub zone: TimeZoneId,
}

impl WireLocation {
	pub fn place(self) -> Result<Place> {
		Place {
			zone: match &self.timezone {
				Some(zone) => TimeZoneId::parse(zone)?,
				None => bevybail!(
					"Square does not say what time zone the location `{}` is in",
					self.id
				),
			},
			name: self.name.unwrap_or(self.id),
		}
		.xok()
	}
}

impl Place {
	/// The first moment of `days` here, and the first after them.
	pub fn range(&self, days: DateRange) -> Result<TimeRange> {
		let (first, last) = days.to_days()?;
		TimeRange::new(
			ZonedTime::start_of_day(first, self.zone.clone())?.at,
			ZonedTime::start_of_day(last.add_days(1), self.zone.clone())?.at,
		)
	}

	/// So long from `start`, by the clock here.
	pub fn span(&self, start: Timestamp, length: Duration) -> Result<TimeSpan> {
		TimeSpan::new(
			ZonedTime::new(start, self.zone.clone()),
			ZonedTime::new(start + length, self.zone.clone()),
		)
	}
}

/// A name in the two parts Square keeps apart.
#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct WireName {
	#[serde(default)]
	pub given_name: Option<SmolStr>,
	#[serde(default)]
	pub family_name: Option<SmolStr>,
}

impl WireName {
	/// Both together, `None` where neither is there.
	pub fn full(&self) -> Option<SmolStr> {
		let name = [&self.given_name, &self.family_name]
			.into_iter()
			.flatten()
			.map(|part| part.trim())
			.filter(|part| !part.is_empty())
			.collect::<Vec<_>>()
			.join(" ");
		(!name.is_empty()).then(|| name.into())
	}
}

/// A page of what Square answers in parts, written `2:cursor`: which part it is
/// of, and Square's own cursor there.
#[derive(Debug)]
pub(crate) struct PartPage {
	pub part: u32,
	pub cursor: Option<PageCursor>,
}

impl PartPage {
	pub fn read(page: Option<PageCursor>) -> Result<Self> {
		let Some(page) = page else {
			return Self {
				part: 0,
				cursor: None,
			}
			.xok();
		};
		match page
			.as_str()
			.split_once(':')
			.map(|(part, cursor)| (part.parse(), cursor))
		{
			Some((Ok(part), cursor)) => Self {
				part,
				cursor: (!cursor.is_empty()).then(|| PageCursor::new(cursor)),
			}
			.xok(),
			_ => bevybail!("`{}` is no page of Square's", page.as_str()),
		}
	}

	pub fn write(part: u32, cursor: Option<&PageCursor>) -> PageCursor {
		let cursor = cursor.map(PageCursor::as_str).unwrap_or_default();
		PageCursor::new(format!("{part}:{cursor}"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Those of the references of an event, of a shift and of a payment.
	#[beet::test]
	fn reads_a_time_however_it_is_written() {
		let time = |text: &str| WireTime::parse(text).unwrap().format_iso8601();
		time("2022-12-22 19:46:43.431652523 +0000 UTC")
			.xpect_eq("2022-12-22T19:46:43.431Z");
		time("2022-12-22T19:46:43.431652523")
			.xpect_eq("2022-12-22T19:46:43.431Z");
		time("2025-02-11T18:54:08.044355293Z")
			.xpect_eq("2025-02-11T18:54:08.044Z");
		time("2025-02-13T23:11:00-08:00").xpect_eq("2025-02-14T07:11:00.000Z");
		WireTime::parse("soon").xpect_none();
	}

	#[beet::test]
	fn reads_its_own_pages() {
		for cursor in [None, Some(PageCursor::new("a:b"))] {
			let page = PartPage::write(2, cursor.as_ref());
			let read = PartPage::read(Some(page)).unwrap();
			(read.part, read.cursor).xpect_eq((2, cursor));
		}
		PartPage::read(Some(PageCursor::new("b"))).xpect_err();
	}
}
