//! PayPal's objects, as far as they are read here.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An [amount](https://developer.paypal.com/reference/currency-codes/), its
/// value a decimal in text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WireMoney {
	pub currency_code: SmolStr,
	pub value: SmolStr,
}

impl WireMoney {
	/// Those PayPal takes only whole, though their currency has cents.
	const WHOLE: [&'static str; 2] = ["HUF", "TWD"];

	pub fn read(&self) -> Result<Money> {
		let currency = Currency::parse(&self.currency_code)?;
		Decimal::parse(&self.value)?.to_money(currency)
	}

	/// # Errors
	/// Errors for a part of a currency PayPal takes only whole.
	pub fn write(money: Money) -> Result<Self> {
		let currency = money.currency();
		let decimal = money.to_decimal();
		let value = match Self::WHOLE.contains(&currency.as_str()) {
			false => decimal,
			true => match decimal.split_once('.') {
				None => decimal,
				Some((whole, part))
					if part.chars().all(|digit| digit == '0') =>
				{
					whole.into()
				}
				Some(_) => {
					bevybail!("PayPal takes whole amounts of {currency} alone")
				}
			},
		};
		Self {
			currency_code: currency.as_str().into(),
			value,
		}
		.xok()
	}
}

/// A time, in whichever offset it was written.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Self::parse(&text).map(Self).ok_or("it is no time")
	}
}

impl WireTime {
	pub fn parse(text: &str) -> Option<Timestamp> {
		// its reporting writes an offset without the colon
		let is_bare = text.len() > 5
			&& text.is_char_boundary(text.len() - 5)
			&& text[text.len() - 5..].starts_with(['+', '-'])
			&& text[text.len() - 4..]
				.chars()
				.all(|digit| digit.is_ascii_digit());
		match is_bare {
			true => {
				let (time, offset) = text.split_at(text.len() - 2);
				Timestamp::parse_rfc3339(&format!("{time}:{offset}"))
			}
			false => Timestamp::parse_rfc3339(text),
		}
	}
}

/// What an item is [linked to](https://developer.paypal.com/api/rest/responses/).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireLink {
	pub href: String,
	pub rel: SmolStr,
}

impl WireLink {
	/// The id of what `links` are beneath, where it is of `kind`, ie the
	/// `captures` of `/v2/payments/captures/2GG2`.
	pub fn above(links: &[Self], kind: &str) -> Option<SmolStr> {
		links
			.iter()
			.filter(|link| link.rel == "up")
			.filter_map(|link| Url::parse(&link.href).ok())
			.find_map(|url| match url.path().as_slice() {
				[.., parent, id] if parent == kind => Some(id.clone()),
				_ => None,
			})
	}
}

/// What an authorization or a capture says it is of.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireSupplement {
	related_ids: WireRelated,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct WireRelated {
	order_id: Option<SmolStr>,
	authorization_id: Option<SmolStr>,
}

/// Money [held or taken](https://developer.paypal.com/api/payments/v2/), an
/// authorization and a capture being written alike.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePayment {
	pub id: SmolStr,
	pub status: SmolStr,
	pub amount: WireMoney,
	pub create_time: Option<WireTime>,
	#[serde(default)]
	supplementary_data: WireSupplement,
	#[serde(default)]
	links: Vec<WireLink>,
}

impl WirePayment {
	/// The order it was made toward.
	pub fn order(&self) -> Option<SmolStr> {
		self.supplementary_data
			.related_ids
			.order_id
			.clone()
			.or_else(|| WireLink::above(&self.links, "orders"))
	}

	/// The authorization a capture took its money from.
	pub fn authorization(&self) -> Option<SmolStr> {
		self.supplementary_data
			.related_ids
			.authorization_id
			.clone()
			.or_else(|| WireLink::above(&self.links, "authorizations"))
	}
}

/// Money given back of a capture.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRefund {
	pub id: SmolStr,
	#[serde(default)]
	pub status: SmolStr,
	pub amount: Option<WireMoney>,
	#[serde(default)]
	links: Vec<WireLink>,
}

impl WireRefund {
	pub fn capture(&self) -> Option<SmolStr> {
		WireLink::above(&self.links, "captures")
	}
}

/// An [order](https://developer.paypal.com/api/orders/v2/), which holds every
/// payment made toward it and every refund of them.
#[derive(Deserialize)]
pub(crate) struct WireOrder {
	pub id: SmolStr,
	pub create_time: Option<WireTime>,
	pub payer: Option<WirePayer>,
	/// Who paid by the way they did, ie `paypal`, `venmo` or `card`.
	#[serde(default)]
	pub payment_source: HashMap<SmolStr, WirePayer>,
	#[serde(default)]
	pub purchase_units: Vec<WireUnit>,
}

#[derive(Deserialize)]
pub(crate) struct WireUnit {
	#[serde(default)]
	pub payments: WireUnitPayments,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireUnitPayments {
	pub authorizations: Vec<WirePayment>,
	pub captures: Vec<WirePayment>,
	pub refunds: Vec<WireRefund>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WirePayer {
	name: Option<WireName>,
	email_address: Option<SmolStr>,
}

/// A card's is one text.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum WireName {
	Whole(SmolStr),
	Parts {
		given_name: Option<SmolStr>,
		surname: Option<SmolStr>,
	},
}

impl WireName {
	fn read(self) -> Option<SmolStr> {
		let name = match self {
			Self::Whole(name) => name.to_string(),
			Self::Parts {
				given_name,
				surname,
			} => [given_name, surname]
				.into_iter()
				.flatten()
				.collect::<Vec<_>>()
				.join(" "),
		};
		let name = name.trim();
		(!name.is_empty()).then(|| name.into())
	}
}

impl WireOrder {
	pub fn buyer(&self) -> Buyer {
		let payers = || self.payer.iter().chain(self.payment_source.values());
		Buyer {
			// no contact book here holds one
			contact: None,
			name: payers()
				.find_map(|payer| payer.name.clone().and_then(WireName::read)),
			email: payers().find_map(|payer| payer.email_address.clone()),
		}
	}
}

/// A link [made to be paid at](https://developer.paypal.com/api/payment-links-buttons/).
#[derive(Deserialize)]
pub(crate) struct WirePaymentLink {
	pub id: SmolStr,
	/// In the schema and in a link read back, not in the examples of one just
	/// made, which name it among `links` alone.
	payment_link: Option<String>,
	#[serde(default)]
	links: Vec<WireLink>,
}

impl WirePaymentLink {
	/// Where it is paid.
	pub fn url(&self) -> Result<Url> {
		let href = self
			.payment_link
			.as_deref()
			.or_else(|| {
				self.links
					.iter()
					.find(|link| link.rel == "payment_link")
					.map(|link| link.href.as_str())
			})
			.ok_or_else(|| {
				bevyhow!(
					"PayPal made the link `{}` and did not say where it is",
					self.id
				)
			})?;
		Url::parse(href)?.xok()
	}
}

/// A page of [events](https://developer.paypal.com/api/webhooks/v1/).
#[derive(Deserialize)]
pub(crate) struct WireEvents {
	#[serde(default)]
	pub events: Vec<serde_json::Value>,
	#[serde(default)]
	pub links: Vec<WireLink>,
}

#[derive(Deserialize)]
pub(crate) struct WireWebhooks {
	#[serde(default)]
	pub webhooks: Vec<WireWebhook>,
}

impl WireWebhooks {
	pub const PATH: &'static str = "v1/notifications/webhooks";
}

#[derive(Deserialize)]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	#[serde(default)]
	pub url: String,
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the notes of PayPal's own table.
	#[beet::test]
	fn writes_each_currency_as_paypal_does() {
		for (money, value) in [
			("10.99 USD", "10.99"),
			("500 JPY", "500"),
			("500 HUF", "500"),
			("500 TWD", "500"),
		] {
			let money = Money::parse(money).unwrap();
			let written = WireMoney::write(money).unwrap();
			written.value.as_str().xpect_eq(value);
			written.read().unwrap().xpect_eq(money);
		}
		WireMoney::write(Money::parse("5.50 HUF").unwrap())
			.unwrap_err()
			.to_string()
			.xpect_contains("whole amounts of HUF");
	}

	#[beet::test]
	fn reads_a_time_in_any_offset() {
		for text in [
			"2024-10-14T21:58:34Z",
			"2024-10-14T14:58:34-07:00",
			"2024-10-14T14:58:34-0700",
			"2024-10-14T21:58:34+0000",
		] {
			WireTime::parse(text)
				.unwrap()
				.format_iso8601_secs()
				.xpect_eq("2024-10-14T21:58:34Z");
		}
		WireTime::parse("yesterday").xpect_none();
	}

	/// Named beside the link, among its links, or both.
	#[beet::test]
	fn finds_where_a_link_is_paid() {
		const URL: &str = "https://www.sandbox.paypal.com/ncp/payment/PLB-MOCK";
		let links = serde_json::json!([
			{ "href": "https://api-m.sandbox.paypal.com/x", "rel": "self" },
			{ "href": URL, "rel": "payment_link" },
		]);
		for made in [
			serde_json::json!({ "id": "PLB-MOCK", "payment_link": URL }),
			serde_json::json!({ "id": "PLB-MOCK", "links": links }),
		] {
			serde_json::from_value::<WirePaymentLink>(made)
				.unwrap()
				.url()
				.unwrap()
				.to_string()
				.xpect_eq(URL);
		}
		serde_json::from_value::<WirePaymentLink>(
			serde_json::json!({ "id": "PLB-MOCK" }),
		)
		.unwrap()
		.url()
		.xpect_err();
	}

	#[beet::test]
	fn finds_what_a_link_is_above() {
		let link = |rel: &str, path: &str| WireLink {
			href: format!("https://api-m.paypal.com/v2/payments/{path}"),
			rel: rel.into(),
		};
		let links = [link("self", "refunds/1JU0"), link("up", "captures/2GG2")];
		WireLink::above(&links, "captures").xpect_eq(Some("2GG2".into()));
		WireLink::above(&links, "refunds").xpect_none();
	}
}
