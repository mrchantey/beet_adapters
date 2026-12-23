//! What the REST API sends, by its
//! [reference](https://developer.woocommerce.com/docs/apis/rest-api/v3/).
use beet::prelude::*;

/// A time in UTC written without saying so, ie `2026-07-01T09:00:00`, by
/// [`wc_rest_prepare_date_response`](https://woocommerce.github.io/code-reference/files/woocommerce-includes-wc-rest-functions.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Timestamp::parse_iso8601(&format!("{text}Z"))
			.map(Self)
			.ok_or("it is no time")
	}
}

impl WireTime {
	/// `time` in UTC as a filter takes it with `dates_are_gmt`, which reads one
	/// that says its offset as another time in some versions.
	pub fn write(time: Timestamp) -> String {
		time.format_iso8601_secs().trim_end_matches('Z').into()
	}
}

/// An id as the API writes one, a number.
pub(crate) struct WireId;

impl WireId {
	/// `None` for what no row here is called.
	pub fn read(id: &str) -> Option<u64> { id.parse().ok() }

	/// `None` for a zero, which names nothing.
	pub fn some(id: u64) -> Option<String> { (id != 0).then(|| id.to_string()) }
}

/// Text by a person, which is kept as HTML.
pub(crate) struct WireText;

impl WireText {
	/// As it is shown, `None` where there is none.
	pub fn read(text: &str) -> Option<SmolStr> {
		let text = html_ext::decode_references(text.trim());
		(!text.is_empty()).then(|| text.into())
	}
}

/// An amount as the API writes one, a decimal in units of its currency.
pub(crate) struct WireMoney;

impl WireMoney {
	/// The most places [`Decimal`] holds, to be asked for by
	/// [`dp`](https://developer.woocommerce.com/docs/apis/rest-api/v3/orders#list-all-orders),
	/// since a shop left to itself rounds to the places its prices are shown
	/// with, which may be fewer than its money has.
	pub const PLACES: &'static str = "6";

	/// `amount`, of which any part of a minor unit is rounded as a shop does,
	/// the half away from zero: one whose prices have more places than its
	/// money adds up amounts nobody could pay.
	pub fn read(amount: &str, currency: Currency) -> Result<Money> {
		let amount = Decimal::parse(amount)?.millionths();
		let unit = 10i128.pow(6 - currency.decimal_digits() as u32);
		let half = unit / 2 * amount.signum();
		Decimal::from_millionths((amount + half) / unit * unit)
			.to_money(currency)
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn rounds_to_what_can_be_paid() {
		let read = |amount: &str, currency: &str| {
			WireMoney::read(amount, Currency::parse(currency).unwrap())
				.unwrap()
				.minor_units()
		};
		read("29.350000", "AUD").xpect_eq(2935);
		read("29.345000", "AUD").xpect_eq(2935);
		read("-29.345000", "AUD").xpect_eq(-2935);
		read("29.344999", "AUD").xpect_eq(2934);
		read("1.234000", "KWD").xpect_eq(1234);
		read("1200.500000", "JPY").xpect_eq(1201);
	}

	#[beet::test]
	fn writes_a_time_without_its_offset() {
		let time = WireTime::try_from("2026-07-01T09:00:00".to_string())
			.unwrap()
			.0;
		time.format_iso8601_secs().xpect_eq("2026-07-01T09:00:00Z");
		WireTime::write(time).xpect_eq("2026-07-01T09:00:00");
	}
}
