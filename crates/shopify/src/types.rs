//! How the Admin API is asked, and the parts of its answers read here.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Asks a document of the shop, each named by itself.
#[derive(Clone)]
pub(crate) struct ShopifyGraph(GraphQlClient);

impl ShopifyGraph {
	/// Longer than any one call is asked again for.
	const REPEATABLE: Duration = Duration::from_secs(60 * 60);

	pub fn new(api: ApiClient) -> Self {
		Self(GraphQlClient {
			api,
			path: ShopifyAccount::GRAPH.into(),
		})
	}

	/// The name of the operation `document` holds, ie `ReadShop`.
	fn operation(document: &'static str) -> &'static str {
		document
			.split(|char: char| !char.is_ascii_alphanumeric())
			.filter(|word| !word.is_empty())
			.nth(1)
			.unwrap_or("Shopify")
	}

	/// Whatever was refused beside the data is an error, since a field hidden
	/// reads as one that is empty.
	pub async fn read<T: DeserializeOwned>(
		&self,
		document: &'static str,
		variables: Value,
	) -> Result<T> {
		self.send(document, variables, Resend::Safe, &[]).await
	}

	/// As [`read`](Self::read), but for the fields `may_hide`, which an app
	/// may not be allowed and its caller can do without.
	pub async fn read_hiding<T: DeserializeOwned>(
		&self,
		document: &'static str,
		variables: Value,
		may_hide: &[&str],
	) -> Result<T> {
		self.send(document, variables, Resend::Safe, may_hide).await
	}

	pub async fn write<T: DeserializeOwned>(
		&self,
		document: &'static str,
		variables: Value,
		resend: Resend,
	) -> Result<T> {
		// a mutation says whether it was done in its answer alone, so one that
		// does not read leaves its outcome unknown, however harmless to repeat
		let resend = match resend {
			Resend::Safe => Resend::Keyed {
				until: Timestamp::now() + Self::REPEATABLE,
			},
			resend => resend,
		};
		self.send(document, variables, resend, &[]).await
	}

	async fn send<T: DeserializeOwned>(
		&self,
		document: &'static str,
		variables: Value,
		resend: Resend,
		may_hide: &[&str],
	) -> Result<T> {
		let operation = Self::operation(document);
		let reply = self
			.0
			.send::<T>(operation, document, variables, resend)
			.await?;
		let is_hidden = |failure: &ApiFailure| {
			failure.kind == ApiFailureKind::MissingScope
				&& failure.field.as_ref().is_some_and(|path| {
					path.split('.').any(|part| may_hide.contains(&part))
				})
		};
		match reply
			.refused
			.into_iter()
			.find(|failure| !is_hidden(failure))
		{
			Some(failure) => Err(self.error(document, failure)),
			None => reply.data.xok(),
		}
	}

	/// The error `failure` is, naming what `document` asked.
	pub fn error(
		&self,
		document: &'static str,
		failure: ApiFailure,
	) -> BevyError {
		ApiError {
			product: Shopify::ID.into(),
			action: Self::operation(document).into(),
			failure,
		}
		.into()
	}
}

/// Shopify's [global ids](https://shopify.dev/docs/api/usage/gids), of which
/// the number is told and kept, as its admin and its webhooks have it.
pub(crate) struct Gid;

impl Gid {
	/// `gid://shopify/{kind}/{id}`.
	pub fn write(kind: &str, id: impl core::fmt::Display) -> String {
		format!("gid://shopify/{kind}/{id}")
	}

	/// The number of `gid`, less any parameters after it.
	pub fn read(gid: &str) -> Result<SmolStr> {
		let id = gid.rsplit('/').next().unwrap_or_default();
		let id = id.split('?').next().unwrap_or_default();
		match gid.starts_with("gid://shopify/") && !id.is_empty() {
			true => SmolStr::new(id).xok(),
			false => bevybail!("Shopify gave an id that is not its own"),
		}
	}
}

/// How [search](https://shopify.dev/docs/api/usage/search-syntax) is written.
pub(crate) struct ShopifyQuery;

impl ShopifyQuery {
	/// `text` as one word of a search.
	pub fn quoted(text: &str) -> String {
		format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
	}

	/// Whatever changed at or after `since`, as near as whole seconds tell it.
	pub fn since(since: Timestamp) -> String {
		format!("updated_at:>='{}'", since.format_iso8601_secs())
	}

	/// Whatever changed before `until`, as near as whole seconds tell it.
	pub fn until(until: Timestamp) -> String {
		let whole = until + Duration::from_millis(999);
		format!("updated_at:<'{}'", whole.format_iso8601_secs())
	}
}

/// A page of a list.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound = "T: DeserializeOwned")]
pub(crate) struct Connection<T> {
	pub nodes: Vec<T>,
	#[serde(default)]
	pub page_info: PageInfo,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PageInfo {
	has_next_page: bool,
	end_cursor: Option<SmolStr>,
}

impl PageInfo {
	/// The variable a document goes on from.
	pub fn after(page: Option<&PageCursor>) -> Value {
		match page {
			Some(page) => Value::str(page.as_str()),
			None => Value::null(),
		}
	}

	pub fn next(self) -> Option<PageCursor> {
		self.end_cursor
			.filter(|_| self.has_next_page)
			.map(PageCursor::new)
	}
}

impl<T> Connection<T> {
	pub fn paged<O>(
		self,
		func: impl FnMut(T) -> Result<O>,
	) -> Result<Paged<O>> {
		Paged {
			next: self.page_info.next(),
			items: self.nodes.into_iter().map(func).collect::<Result<_>>()?,
		}
		.xok()
	}
}

/// What a mutation answers, whatever it names what it made.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireUserError {
	#[serde(default)]
	pub field: Option<Vec<SmolStr>>,
	pub message: String,
}

impl WireUserError {
	/// The field blamed, ie `email`, empty for none.
	pub fn blamed(&self) -> &str {
		self.field
			.as_ref()
			.and_then(|path| path.last())
			.map(SmolStr::as_str)
			.unwrap_or_default()
	}

	/// The refusal the first of `errors` is, `None` where there are none.
	pub fn failure(errors: Vec<Self>) -> Option<ApiFailure> {
		let error = errors.into_iter().next()?;
		// an id of nothing, the only fault of an id alone
		let kind = match error.field.as_deref() {
			Some([field]) if field == "id" || field == "customerId" => {
				ApiFailureKind::NotFound
			}
			_ => ApiFailureKind::Invalid,
		};
		ApiFailure {
			field: error.field.map(|path| path.join(".").into()),
			..ApiFailure::new(kind, error.message)
		}
		.xsome()
	}
}

#[derive(Deserialize)]
pub(crate) struct WireId {
	pub id: SmolStr,
}

/// The answer of a document that asks for nothing but the shop.
#[derive(Deserialize)]
pub(crate) struct WireShop {
	pub shop: WireShopName,
}

#[derive(Deserialize)]
pub(crate) struct WireShopName {
	pub id: SmolStr,
	pub name: SmolStr,
}

/// An amount as its buyer was shown it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireMoneyBag {
	presentment_money: WireMoney,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMoney {
	amount: SmolStr,
	currency_code: SmolStr,
}

impl WireMoneyBag {
	pub fn read(&self) -> Result<Money> {
		let WireMoney {
			amount,
			currency_code,
		} = &self.presentment_money;
		Decimal::parse(amount)?.to_money(Currency::parse(currency_code)?)
	}
}

/// An item of a list by when it changed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireChanged {
	pub id: SmolStr,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub updated_at: Timestamp,
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn keeps_the_number_of_an_id() {
		Gid::read("gid://shopify/Order/148977776")
			.unwrap()
			.xpect_eq("148977776");
		Gid::read("gid://shopify/InventoryLevel/523?inventory_item_id=43")
			.unwrap()
			.xpect_eq("523");
		Gid::read("148977776").xpect_err();
		Gid::read("gid://shopify/Order/").xpect_err();
	}

	/// Every document is named, which is how a refusal says what was asked.
	#[beet::test]
	fn names_a_document_by_itself() {
		ShopifyGraph::operation(crate::documents::READ_SHOP)
			.xpect_eq("ReadShop");
		ShopifyGraph::operation(crate::documents::CREATE_REFUND)
			.xpect_eq("CreateRefund");
	}

	/// A range in whole seconds holds every instant of the one asked for.
	#[beet::test]
	fn widens_a_range_to_whole_seconds() {
		let time =
			Timestamp::parse_iso8601("2026-12-01T10:00:00.250Z").unwrap();
		ShopifyQuery::since(time)
			.xpect_eq("updated_at:>='2026-12-01T10:00:00Z'");
		ShopifyQuery::until(time)
			.xpect_eq("updated_at:<'2026-12-01T10:00:01Z'");
		let whole = Timestamp::parse_iso8601("2026-12-01T10:00:00Z").unwrap();
		ShopifyQuery::until(whole)
			.xpect_eq("updated_at:<'2026-12-01T10:00:00Z'");
	}

	#[beet::test]
	fn quotes_what_is_searched_for() {
		ShopifyQuery::quoted(r#"a" OR id:1 \"#).xpect_eq(r#""a\" OR id:1 \\""#);
	}
}
