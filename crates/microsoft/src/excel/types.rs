//! The wire types, each the fields the adapter reads of a resource of Graph's.
use beet::prelude::*;
use serde_json::Value as Json;

/// A [workbookWorksheet](https://learn.microsoft.com/en-us/graph/api/resources/worksheet)
/// or a [workbookTable](https://learn.microsoft.com/en-us/graph/api/resources/workbooktable).
#[derive(Debug, Clone, Deserialize)]
pub(super) struct BookNamed {
	/// The same after a rename.
	pub id: SmolStr,
	pub name: SmolStr,
}

/// A [workbookTableColumn](https://learn.microsoft.com/en-us/graph/api/resources/workbooktablecolumn).
#[derive(Debug, Clone, Deserialize)]
pub(super) struct BookTableColumn {
	pub name: SmolStr,
	/// Its place in the table, from zero.
	pub index: usize,
}

/// A [workbookRange](https://learn.microsoft.com/en-us/graph/api/resources/workbookrange),
/// each a row of cells, and only what was asked for of it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct BookRange {
	/// Its sheet and cells, ie `'Ann''s orders'!A1:B4`.
	pub address: String,
	/// What each comes to, blank as empty text.
	pub values: Vec<Vec<Json>>,
	/// The formula of each that has one, and its value where it has none.
	pub formulas: Vec<Vec<Json>>,
	/// What each shows a person.
	pub text: Vec<Vec<String>>,
}

/// A [workbookSessionInfo](https://learn.microsoft.com/en-us/graph/api/resources/workbooksessioninfo).
#[derive(Deserialize)]
pub(super) struct BookSession {
	pub id: SmolStr,
}
