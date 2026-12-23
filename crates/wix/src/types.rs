//! What more than one of Wix's
//! [APIs](https://dev.wix.com/docs/api-reference) writes alike.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// An amount in units of a currency said elsewhere.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireAmount {
	pub amount: Decimal,
}

impl WireAmount {
	pub fn read(&self, currency: Currency) -> Result<Money> {
		self.amount.to_money(currency)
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

/// A page of any listing, each naming what it lists in its own way.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct WirePage<T> {
	#[serde(
		alias = "draftPosts",
		alias = "posts",
		alias = "forms",
		alias = "submissions",
		alias = "products",
		alias = "orders",
		alias = "contacts"
	)]
	pub rows: Option<Vec<T>>,
	#[serde(alias = "pagingMetadata", alias = "metadata")]
	pub paging: Option<WirePaging>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePaging {
	cursors: Option<WireCursors>,
	/// Said by some, the others having no cursor at the last.
	has_next: Option<bool>,
}

#[derive(Default, Deserialize)]
struct WireCursors {
	next: Option<SmolStr>,
}

impl WirePaging {
	/// Where the next page begins, `None` at the last.
	///
	/// # Errors
	/// Errors where there is more and no way on to it, ie a cursor that leads
	/// back to the page it came with.
	pub fn next(
		self,
		is_empty: bool,
		page: Option<&PageCursor>,
	) -> Result<Option<PageCursor>> {
		let next = self
			.cursors
			.and_then(|cursors| cursors.next)
			.filter(|next| !next.is_empty());
		match (self.has_next, next) {
			(Some(false), _) | (None, None) => None.xok(),
			// one that does not say, and has no more
			(None, Some(_)) if is_empty => None.xok(),
			(_, Some(next))
				if page.is_none_or(|page| page.as_str() != next) =>
			{
				PageCursor::new(next).xsome().xok()
			}
			_ => bevybail!("there is another page, and nothing says where"),
		}
	}
}

/// Text a person wrote, a blank being none.
pub(crate) struct WireText;

impl WireText {
	pub fn read(text: Option<SmolStr>) -> Option<SmolStr> {
		text.filter(|text| !text.trim().is_empty())
	}

	/// The words of plain text, or of the
	/// [rich content](https://dev.wix.com/docs/api-reference/assets/rich-content/ricos-documents/document-object)
	/// some fields hold in its place.
	pub fn plain(held: &Json) -> Option<SmolStr> {
		let mut words = String::new();
		Self::collect(held, &mut words);
		let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
		(!words.is_empty()).then(|| words.into())
	}

	fn collect(held: &Json, words: &mut String) {
		if let Some(text) = held
			.as_str()
			.or_else(|| held.pointer("/textData/text")?.as_str())
		{
			words.push_str(text);
		}
		for node in held["nodes"].as_array().into_iter().flatten() {
			Self::collect(node, words);
			// a word of one paragraph is none of the next's
			if node["type"] != "TEXT" {
				words.push(' ');
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn next(paging: Json, page: Option<&str>) -> Result<Option<PageCursor>> {
		serde_json::from_value::<WirePaging>(paging)
			.unwrap()
			.next(false, page.map(PageCursor::new).as_ref())
	}

	#[beet::test]
	fn never_turns_in_a_circle() {
		let two = json!({ "cursors": { "next": "two" }, "hasNext": true });
		next(two.clone(), Some("one"))
			.unwrap()
			.unwrap()
			.as_str()
			.xpect_eq("two");
		next(two, Some("two")).xpect_err();
		next(json!({ "hasNext": true }), None).xpect_err();
		// the last, said and not
		let last = json!({ "cursors": { "next": "two" }, "hasNext": false });
		next(last, None).unwrap().xpect_none();
		next(json!({ "cursors": { "next": "" } }), None)
			.unwrap()
			.xpect_none();
	}

	#[beet::test]
	fn reads_rich_text() {
		let node = |text: &str| json!({ "type": "TEXT", "textData": { "text": text } });
		let rich = json!({ "nodes": [
			{ "type": "PARAGRAPH", "nodes": [node("I ag"), node("ree")] },
			{ "type": "PARAGRAPH", "nodes": [node("to all.")] },
		] });
		WireText::plain(&rich).unwrap().xpect_eq("I agree to all.");
		WireText::plain(&json!("I agree"))
			.unwrap()
			.xpect_eq("I agree");
		WireText::plain(&json!({ "nodes": [] })).xpect_none();
	}
}
