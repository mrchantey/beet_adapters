//! [`BookTable`], where a table is, and [`BookRow`], one of its rows.
use super::cell::*;
use super::types::*;
use super::workbook::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;

/// A table a person made, or a whole sheet that holds none.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum BookPlace {
	/// By Excel's id of it.
	Table(SmolStr),
	Sheet(SmolStr),
}

/// Where a table is now, and what names its columns.
#[derive(Debug, Clone)]
pub(super) struct BookTable {
	pub place: BookPlace,
	pub name: SmolStr,
	/// Its sheet, by id or by name.
	pub sheet: SmolStr,
	/// Its rows beneath the header, of the sheet's from zero, blank ones among
	/// them.
	pub body: Range<usize>,
	/// Of the sheet's, from zero.
	pub cells: Range<usize>,
	pub columns: Vec<BookColumn>,
}

/// A column by its name.
#[derive(Debug, Clone)]
pub(super) struct BookColumn {
	pub name: SmolStr,
	/// Its place in a [`BookRow`].
	pub place: usize,
}

/// A row as it stands, each of its cells whether named or not.
#[derive(Debug, Clone)]
pub(super) struct BookRow {
	/// In its sheet, from zero.
	pub index: usize,
	typed: Vec<Json>,
	shown: Vec<Json>,
}

impl BookPlace {
	const TABLE: &'static str = "table-";
	const SHEET: &'static str = "sheet-";

	pub fn of(id: &SharedTableId) -> Option<Self> {
		let id = id.as_str();
		id.strip_prefix(Self::TABLE)
			.map(|id| Self::Table(id.into()))
			.or_else(|| {
				id.strip_prefix(Self::SHEET)
					.map(|id| Self::Sheet(id.into()))
			})
	}

	pub fn id(&self) -> Result<SharedTableId> {
		match self {
			Self::Table(id) => format!("{}{id}", Self::TABLE),
			Self::Sheet(id) => format!("{}{id}", Self::SHEET),
		}
		.xmap(|id| SharedTableId::parse(&id))
	}
}

impl BookTable {
	/// # Errors
	/// Errors where two columns are of one name, or one has none that can be
	/// told from another.
	pub fn check_names(
		name: &str,
		columns: Vec<BookColumn>,
	) -> Result<Vec<BookColumn>> {
		let mut names = HashSet::new();
		for column in &columns {
			if !names.insert(column.name.clone()) {
				bevybail!(
					"two columns of `{name}` are named `{}`: rename one",
					column.name
				);
			}
		}
		columns.xok()
	}

	pub fn column(&self, name: &str) -> Result<&BookColumn> {
		self.columns
			.iter()
			.find(|column| column.name == name)
			.ok_or_else(|| {
				let names = self
					.columns
					.iter()
					.map(|column| format!("`{}`", column.name))
					.collect::<Vec<_>>()
					.join(", ");
				bevyhow!("`{}` has no column `{name}`, only {names}", self.name)
			})
	}

	/// A whole row of cells to write `cells` by, the rest left as they are:
	/// "null input inside a two-dimensional array is ignored"
	/// ([Work with nulls](https://learn.microsoft.com/en-us/graph/api/resources/excel#work-with-nulls)).
	///
	/// # Errors
	/// Errors where the table has no such column.
	pub fn entries(&self, cells: &Map) -> Result<Vec<Json>> {
		let mut row = vec![Json::Null; self.cells.len()];
		for (name, value) in cells.iter() {
			row[self.column(name)?.place] = BookCell::write(name, value)?;
		}
		row.xok()
	}

	/// The request adding `rows` at the end: of a table by Excel itself
	/// ([Create TableRow](https://learn.microsoft.com/en-us/graph/api/table-post-rows)),
	/// and of a sheet beneath its last, at `end`.
	pub fn append(&self, end: usize, rows: &[Vec<Json>]) -> BookCall {
		let body = json!({ "values": rows });
		match &self.place {
			BookPlace::Table(id) => {
				BookCall::new("append rows", HttpMethod::Post, [
					"tables", id, "rows",
				])
				.with_body(body)
			}
			BookPlace::Sheet(_) => {
				self.write("append rows", end..end + rows.len(), body)
			}
		}
	}

	/// The request writing some of a row's cells
	/// ([Update range](https://learn.microsoft.com/en-us/graph/api/range-update)).
	pub fn update(&self, row: usize, cells: &[Json]) -> BookCall {
		self.write("update row", row..row + 1, json!({ "values": [cells] }))
	}

	fn write(
		&self,
		action: &'static str,
		rows: Range<usize>,
		body: Json,
	) -> BookCall {
		let range = CellRange::new(rows, self.cells.clone());
		BookCall::range(action, HttpMethod::Patch, &self.sheet, &range)
			.with_body(body)
	}

	/// The request removing a row: of a table no more than is its own
	/// ([Delete row](https://learn.microsoft.com/en-us/graph/api/tablerow-delete)),
	/// and a whole one of a sheet
	/// ([Range: delete](https://learn.microsoft.com/en-us/graph/api/range-delete)).
	pub fn remove(&self, row: usize) -> BookCall {
		const ACTION: &str = "remove row";
		match &self.place {
			BookPlace::Table(id) => {
				let index = (row - self.body.start).to_string();
				BookCall::new(ACTION, HttpMethod::Delete, [
					"tables", id, "rows", &index,
				])
			}
			BookPlace::Sheet(id) => {
				let whole = format!("range(address='{0}:{0}')", row + 1);
				BookCall::new(ACTION, HttpMethod::Post, [
					"worksheets",
					id,
					&whole,
					"delete",
				])
				.with_body(json!({ "shift": "Up" }))
			}
		}
	}
}

impl BookRow {
	/// Every row of `range`, the first being the sheet's row `start`.
	pub fn all(start: usize, range: BookRange) -> Vec<Self> {
		range
			.formulas
			.into_iter()
			.zip(range.values)
			.enumerate()
			.map(|(place, (typed, shown))| Self {
				index: start + place,
				typed,
				shown,
			})
			.collect()
	}

	fn value(&self, place: usize) -> Value {
		self.shown
			.get(place)
			.map(BookCell::read)
			.unwrap_or(Value::Null)
	}

	/// Whether a person sees nothing in its named cells.
	pub fn is_blank(&self, table: &BookTable) -> bool {
		table
			.columns
			.iter()
			.all(|column| self.value(column.place) == Value::Null)
	}

	/// Whether the cell is worked out: it comes to other than what is in it. A
	/// text that only looks like a formula comes to itself.
	pub fn is_computed(&self, place: usize) -> bool {
		self.typed.get(place).is_some_and(|typed| {
			typed.as_str().is_some_and(|typed| typed.starts_with('='))
				&& self.shown.get(place) != Some(typed)
		})
	}

	/// Whether each cell of a column that holds anything is worked out, one or
	/// more doing so.
	pub fn is_column_computed(rows: &[Self], place: usize) -> bool {
		let mut held = rows
			.iter()
			.filter(|row| {
				row.typed.get(place).is_some_and(|typed| *typed != "")
			})
			.peekable();
		held.peek().is_some() && held.all(|row| row.is_computed(place))
	}

	/// Whether each cell holds what `cells` gives it.
	pub fn holds(&self, table: &BookTable, cells: &Map) -> bool {
		table.columns.iter().all(|column| {
			let given = match cells.get(&column.name) {
				Ok(Value::Str(text)) if text.is_empty() => &Value::Null,
				Ok(given) => given,
				Err(_) => return true,
			};
			let held = self.value(column.place);
			SharedTables::is_same(&held, given)
				|| BookCell::is_near(&held, given)
		})
	}

	/// Its number as a person counts, and a digest of what was typed in it,
	/// which a formula's changing answer does not change.
	pub fn reference(&self) -> Result<RowRef> {
		let last = self.typed.iter().rposition(|typed| *typed != "");
		let typed = &self.typed[..last.map_or(0, |last| last + 1)];
		let digest = digest_ext::stable_id(&serde_json::to_vec(typed)?);
		RowRef::parse(&format!("{}-{digest}", self.index + 1))
	}

	pub fn read(&self, table: &BookTable) -> Result<SharedRow> {
		SharedRow {
			reference: self.reference()?,
			cells: Map::new(
				table.columns.iter().map(|column| {
					(column.name.clone(), self.value(column.place))
				}),
			),
		}
		.xok()
	}

	/// The place of the row a reference was made of, from zero.
	pub fn index_of(row: &RowRef) -> Option<usize> {
		row.as_str()
			.split_once('-')
			.and_then(|(number, _)| number.parse::<usize>().ok())
			.and_then(|number| number.checked_sub(1))
	}
}
