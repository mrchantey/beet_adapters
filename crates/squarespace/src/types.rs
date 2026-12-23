//! What more than one of the
//! [Commerce APIs](https://developers.squarespace.com/commerce-apis/overview)
//! writes alike.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// An amount in units of its currency.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireMoney {
	currency: WireCurrency,
	value: Decimal,
}

/// A code in every
/// [example](https://developers.squarespace.com/commerce-apis/orders), and an
/// object holding one in the schema.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum WireCurrency {
	Code(SmolStr),
	#[serde(rename_all = "camelCase")]
	Whole {
		currency_code: SmolStr,
	},
}

impl WireMoney {
	pub fn read(&self) -> Result<Money> {
		let (WireCurrency::Code(code)
		| WireCurrency::Whole {
			currency_code: code,
		}) = &self.currency;
		self.value.to_money(Currency::parse(code)?)
	}

	/// The amount, nothing in `currency` where it is left out.
	pub fn read_or_none(
		money: Option<&Self>,
		currency: Currency,
	) -> Result<Money> {
		match money {
			Some(money) => money.read(),
			None => Money::from_minor_units(0, currency).xok(),
		}
	}
}

/// A moment in UTC.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Timestamp::parse_rfc3339(&text)
			.map(Self)
			.ok_or("it is no time")
	}
}

/// A page of any listing, each naming what it lists in its own way, and one of
/// nothing being
/// [empty or null](https://developers.squarespace.com/commerce-apis/responses-error-handling).
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WirePage<T> {
	#[serde(
		alias = "products",
		alias = "storePages",
		alias = "result",
		alias = "documents",
		alias = "contacts",
		alias = "inventory"
	)]
	pub rows: Option<Vec<T>>,
	pub pagination: Option<WirePagination>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePagination {
	#[serde(default)]
	has_next_page: bool,
	next_page_cursor: Option<SmolStr>,
}

impl WirePagination {
	/// Where the next page begins, `None` at the last.
	///
	/// # Errors
	/// Errors where there is more and no way on to it, ie a cursor that leads
	/// back to the page it came with.
	pub fn next(self, page: Option<&PageCursor>) -> Result<Option<PageCursor>> {
		if !self.has_next_page {
			return None.xok();
		}
		self.next_page_cursor
			.filter(|next| {
				!next.is_empty()
					&& page.is_none_or(|page| page.as_str() != next)
			})
			.map(PageCursor::new)
			.ok_or_else(|| {
				bevyhow!("there is another page, and nothing says where")
			})?
			.xsome()
			.xok()
	}
}

/// The [site](https://developers.squarespace.com/commerce-apis/retrieve-basic-site-info)
/// a key is of.
#[derive(Debug, Deserialize)]
pub(crate) struct WireSite {
	pub id: SmolStr,
	pub title: Option<SmolStr>,
	/// Its language and country, ie `en-US`.
	pub language: Option<SmolStr>,
}

impl WireSite {
	pub async fn read(api: &ApiClient) -> Result<Self> {
		api.send(
			"read site",
			Request::get("1.0/authorization/website"),
			Resend::Safe,
		)
		.await?
		.json()
	}
}

/// Text a person wrote, a blank being none.
pub(crate) struct WireText;

impl WireText {
	pub fn read(text: Option<SmolStr>) -> Option<SmolStr> {
		text.filter(|text| !text.trim().is_empty())
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// The two disagree, so either reads.
	#[beet::test]
	fn reads_money_as_shown_and_as_described() {
		for currency in [
			json!("USD"),
			json!({ "currencyCode": "USD", "symbol": "$" }),
		] {
			for value in [json!(49.99), json!("49.99")] {
				serde_json::from_value::<WireMoney>(
					json!({ "currency": currency, "value": value }),
				)
				.unwrap()
				.read()
				.unwrap()
				.minor_units()
				.xpect_eq(4_999);
			}
		}
	}

	#[beet::test]
	fn never_turns_in_a_circle() {
		let page = |cursor: Option<&str>| WirePagination {
			has_next_page: true,
			next_page_cursor: cursor.map(SmolStr::from),
		};
		let first = PageCursor::new("one");
		page(Some("two"))
			.next(Some(&first))
			.unwrap()
			.unwrap()
			.as_str()
			.xpect_eq("two");
		page(Some("one")).next(Some(&first)).xpect_err();
		page(None).next(None).xpect_err();
		WirePagination::default()
			.next(Some(&first))
			.unwrap()
			.xpect_none();
	}
}
