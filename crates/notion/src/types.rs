//! What Notion answers, and [`NotionId`], what names any of it.
use beet::prelude::*;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// An id as Notion writes one, ie `59833787-2cf9-4fdf-8782-e53db20768a5`.
pub(crate) struct NotionId;

impl NotionId {
	/// `text` as Notion writes it, which may be as an address ends, with no
	/// dashes.
	pub fn check(what: &str, text: &str) -> Result<SmolStr> {
		let digits = text.replace('-', "").to_ascii_lowercase();
		if digits.len() != 32
			|| !digits.bytes().all(|digit| digit.is_ascii_hexdigit())
		{
			bevybail!(
				"`{text}` is no {what} of Notion's, whose ids are 32 \
				 hexadecimal digits"
			);
		}
		[
			&digits[..8],
			&digits[8..12],
			&digits[12..16],
			&digits[16..20],
			&digits[20..],
		]
		.join("-")
		.xmap(SmolStr::from)
		.xok()
	}

	/// Whether the two name one thing.
	pub fn is_same(left: &str, right: &str) -> bool {
		let digits = |text: &str| text.replace('-', "").to_ascii_lowercase();
		digits(left) == digits(right)
	}
}

/// A page of anything, by
/// [pagination](https://developers.notion.com/reference/pagination).
#[derive(Deserialize)]
pub(crate) struct WireList<T> {
	pub results: Vec<T>,
	#[serde(default)]
	pub next_cursor: Option<SmolStr>,
	pub has_more: bool,
	/// What a list of
	/// [property items](https://developers.notion.com/reference/property-item-object)
	/// says of its property, `Null` for any other list.
	#[serde(default)]
	pub property_item: Json,
	#[serde(default)]
	request_status: Option<WireRequestStatus>,
}

#[derive(Deserialize)]
struct WireRequestStatus {
	#[serde(rename = "type")]
	kind: SmolStr,
}

impl<T> WireList<T> {
	/// Whether there is more that no cursor reaches, a query answering 10,000
	/// at most, by
	/// [query large data sources](https://developers.notion.com/guides/data-apis/query-large-data-sources).
	pub fn is_cut_short(&self) -> bool {
		self.request_status
			.as_ref()
			.is_some_and(|status| status.kind == "incomplete")
	}
}

/// The owner of a token.
#[derive(Deserialize)]
pub(crate) struct WireBot {
	pub id: SmolStr,
	#[serde(default)]
	pub name: Option<SmolStr>,
	#[serde(default)]
	pub bot: WireBotOwner,
}

#[derive(Default, Deserialize)]
pub(crate) struct WireBotOwner {
	#[serde(default)]
	pub workspace_name: Option<SmolStr>,
}

/// A piece of
/// [rich text](https://developers.notion.com/reference/rich-text), of which
/// its words alone are read.
#[derive(Deserialize)]
pub(crate) struct WireText {
	pub plain_text: String,
}

impl WireText {
	pub fn join(pieces: &[Self]) -> String {
		pieces
			.iter()
			.map(|piece| piece.plain_text.as_str())
			.collect()
	}
}

/// A [data source](https://developers.notion.com/reference/data-source), what
/// people call a database.
#[derive(Deserialize)]
pub(crate) struct WireSource {
	pub id: SmolStr,
	pub title: Vec<WireText>,
	pub properties: BTreeMap<SmolStr, WireProperty>,
}

impl WireSource {
	/// As Notion shows one nobody named.
	pub fn name(&self) -> SmolStr {
		match WireText::join(&self.title) {
			name if name.is_empty() => "Untitled".into(),
			name => name.into(),
		}
	}
}

/// A [property](https://developers.notion.com/reference/property-object) of a
/// data source.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireProperty {
	/// Encoded for a url already.
	pub id: SmolStr,
	pub name: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	#[serde(default)]
	pub description: Option<SmolStr>,
	/// What is kept under its own `kind`.
	#[serde(flatten)]
	pub settings: HashMap<SmolStr, Json>,
}

/// What a select, a multi-select and a status choose from.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub(crate) struct WireChoices {
	pub options: Vec<WireOption>,
	/// Of a status alone, in their order.
	pub groups: Vec<WireGroup>,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
pub(crate) struct WireOption {
	pub id: SmolStr,
	pub name: SmolStr,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct WireGroup {
	pub name: SmolStr,
	pub option_ids: Vec<SmolStr>,
}

/// A [page](https://developers.notion.com/reference/page), what a row is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WirePage {
	pub id: SmolStr,
	pub created_time: SmolStr,
	pub last_edited_time: SmolStr,
	#[serde(default)]
	pub in_trash: bool,
	pub parent: WireParent,
	pub url: Url,
	/// Each by the name of its property, holding its `id`, its `type` and
	/// under that its value.
	pub properties: HashMap<SmolStr, Json>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireParent {
	#[serde(default)]
	pub data_source_id: Option<SmolStr>,
}

/// Either of the times a page has, each of which Notion rounds down to the
/// [minute](https://developers.notion.com/guides/resources/historical-changelog#june-28-2021).
#[derive(Debug, Clone, Copy)]
pub(crate) enum PageTime {
	Created,
	Edited,
}

impl PageTime {
	/// The name a sort and a filter have for it.
	pub fn name(self) -> &'static str {
		match self {
			Self::Created => "created_time",
			Self::Edited => "last_edited_time",
		}
	}

	pub fn of(self, page: &WirePage) -> Result<Timestamp> {
		let text = match self {
			Self::Created => &page.created_time,
			Self::Edited => &page.last_edited_time,
		};
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("Notion answered `{text}` for a time"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn checks_an_id() {
		let id = "59833787-2cf9-4fdf-8782-e53db20768a5";
		NotionId::check("page", "598337872CF94fdf8782e53db20768a5")
			.unwrap()
			.as_str()
			.xpect_eq(id);
		for text in ["", "../users", "59833787-2cf9-4fdf-8782-e53db20768aé"] {
			NotionId::check("page", text).xpect_err();
		}
		NotionId::is_same(id, "598337872cf94fdf8782e53db20768a5").xpect_true();
	}
}
