//! [`SheetTable`], where a table is, and [`SheetRow`], one of its rows.
use super::cell::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;

/// A table of Google's, or a whole tab that holds none, its first row naming
/// its columns.
#[derive(Debug, Clone)]
pub(super) struct SheetTable {
	pub id: SharedTableId,
	pub name: SmolStr,
	/// The id of its tab, and its title.
	pub tab: i64,
	title: SmolStr,
	/// Google's own of a table, `None` for a tab.
	table_id: Option<SmolStr>,
	/// Whether a row of totals closes it, past `body`.
	has_footer: bool,
	/// The rows beneath its header, from zero, blank ones among them.
	pub body: Range<usize>,
	columns: Range<usize>,
	typed: Vec<TableColumn>,
}

/// A column by its name.
#[derive(Debug, Clone)]
pub(super) struct SheetColumn {
	pub name: SmolStr,
	pub kind: SheetKind,
	/// Its place in a [`SheetRow`].
	pub place: usize,
}

/// A row as it stands.
#[derive(Debug, Clone)]
pub(super) struct SheetRow {
	/// In its tab, from zero.
	pub index: usize,
	/// As many as there are up to the last that holds something.
	pub cells: Vec<CellData>,
}

impl SheetTable {
	/// Every table there is, in the order of the tabs.
	pub fn all(shape: &Spreadsheet) -> Result<Vec<Self>> {
		let mut found = Vec::new();
		for sheet in &shape.sheets {
			let tab = &sheet.properties;
			if tab.sheet_type.as_deref().is_some_and(|kind| kind != "GRID") {
				continue;
			}
			// a tab that holds tables is what is around them
			if sheet.tables.is_empty() {
				found.push(Self {
					id: SharedTableId::parse(&format!("tab-{}", tab.sheet_id))?,
					name: tab.title.clone(),
					tab: tab.sheet_id,
					title: tab.title.clone(),
					table_id: None,
					has_footer: false,
					body: 1..tab.grid_properties.row_count.max(1),
					columns: 0..tab.grid_properties.column_count,
					typed: Vec::new(),
				});
			}
			for table in &sheet.tables {
				let range = &table.range;
				let start = range.start_row_index + 1;
				let has_footer =
					table.rows_properties.footer_color_style.is_some();
				let end = range.end_row_index - usize::from(has_footer);
				found.push(Self {
					id: SharedTableId::parse(&format!(
						"table-{}",
						table.table_id
					))?,
					name: table.name.clone(),
					tab: tab.sheet_id,
					title: tab.title.clone(),
					table_id: Some(table.table_id.clone()),
					has_footer,
					body: start..end.max(start),
					columns: range.start_column_index..range.end_column_index,
					typed: table.column_properties.clone(),
				});
			}
		}
		found.xok()
	}

	/// Its columns, by the header row of a tab or as a table has them.
	///
	/// # Errors
	/// Errors where two are of one name.
	pub fn columns(&self, header: &[CellData]) -> Result<Vec<SheetColumn>> {
		let columns = match self.table_id.is_some() {
			true => self
				.typed
				.iter()
				.map(|column| SheetColumn {
					name: column.column_name.clone(),
					kind: SheetKind::of(column),
					place: column.column_index,
				})
				.collect::<Vec<_>>(),
			// one with no name can be called nothing
			false => header
				.iter()
				.enumerate()
				.filter(|(_, cell)| !cell.formatted_value.is_empty())
				.map(|(place, cell)| SheetColumn {
					name: cell.formatted_value.clone(),
					kind: SheetKind::Any { named: None },
					place,
				})
				.collect(),
		};
		let mut names = HashSet::new();
		for column in &columns {
			if !names.insert(column.name.clone()) {
				bevybail!(
					"two columns of `{}` are named `{}`: rename one",
					self.name,
					column.name
				);
			}
		}
		columns.xok()
	}

	/// Whether it is a table of Google's rather than a tab.
	pub fn is_typed(&self) -> bool { self.table_id.is_some() }

	/// Whether a row inserted at `row` comes to be part of it.
	pub fn has_room_at(&self, row: usize) -> bool {
		row < self.body.end || self.has_footer
	}

	/// The row naming the columns, which only a tab has to be asked for.
	pub fn header(&self) -> Option<Range<usize>> {
		self.table_id.is_none().then_some(0..1)
	}

	/// Rows of it in A1 notation, to the end of the tab where `rows` has none
	/// ([Cell](https://developers.google.com/workspace/sheets/api/guides/concepts#cell)).
	pub fn range(&self, start: usize, end: Option<usize>) -> String {
		let range = CellRange {
			start_row: start,
			end_row: end,
			columns: self.columns.clone(),
		};
		format!("'{}'!{range}", self.title.replace('\'', "''"))
	}

	/// The request adding rows after the last of a tab that holds something,
	/// and to a table from its first empty one (`AppendCellsRequest`).
	pub fn append(&self, rows: &[Vec<Option<ExtendedValue>>]) -> Json {
		let mut append = json!({
			"rows": Self::row_data(rows),
			"fields": "userEnteredValue",
			"sheetId": self.tab,
		});
		if let Some(table) = &self.table_id {
			append["tableId"] = table.as_str().into();
		}
		json!({ "appendCells": append })
	}

	/// The requests putting rows at `row`, moving down what of the table is
	/// there and beneath (`InsertRangeRequest`, `UpdateCellsRequest`).
	pub fn insert(
		&self,
		row: usize,
		rows: &[Vec<Option<ExtendedValue>>],
	) -> [Json; 2] {
		[
			json!({ "insertRange": {
				"range": {
					"sheetId": self.tab,
					"startRowIndex": row,
					"endRowIndex": row + rows.len(),
					"startColumnIndex": self.columns.start,
					"endColumnIndex": self.columns.end,
				},
				"shiftDimension": "ROWS",
			}}),
			json!({ "updateCells": {
				"rows": Self::row_data(rows),
				"fields": "userEnteredValue",
				"start": {
					"sheetId": self.tab,
					"rowIndex": row,
					"columnIndex": self.columns.start,
				},
			}}),
		]
	}

	/// The request writing one cell and nothing beside it
	/// (`UpdateCellsRequest`).
	pub fn write(
		&self,
		row: usize,
		column: &SheetColumn,
		value: &Option<ExtendedValue>,
	) -> Json {
		json!({ "updateCells": {
			"rows": [{ "values": [Self::cell(value)] }],
			"fields": "userEnteredValue",
			"start": {
				"sheetId": self.tab,
				"rowIndex": row,
				"columnIndex": self.columns.start + column.place,
			},
		}})
	}

	/// The request removing a row: a whole one of a tab, and of a table no more
	/// than is its own (`DeleteRangeRequest`).
	pub fn remove(&self, row: usize) -> Json {
		match self.table_id.is_some() {
			false => json!({ "deleteDimension": { "range": {
				"sheetId": self.tab,
				"dimension": "ROWS",
				"startIndex": row,
				"endIndex": row + 1,
			}}}),
			true => json!({ "deleteRange": {
				"range": {
					"sheetId": self.tab,
					"startRowIndex": row,
					"endRowIndex": row + 1,
					"startColumnIndex": self.columns.start,
					"endColumnIndex": self.columns.end,
				},
				"shiftDimension": "ROWS",
			}}),
		}
	}

	/// `RowData` for each row.
	fn row_data(rows: &[Vec<Option<ExtendedValue>>]) -> Vec<Json> {
		rows.iter()
			.map(|row| {
				let cells = row.iter().map(Self::cell).collect::<Vec<_>>();
				json!({ "values": cells })
			})
			.collect()
	}

	/// One that is cleared says nothing of its value, which is masked.
	fn cell(value: &Option<ExtendedValue>) -> Json {
		match value {
			Some(value) => json!({ "userEnteredValue": value }),
			None => json!({}),
		}
	}
}

impl SheetRow {
	/// Whether a person sees nothing in it, an unticked box and no stars being
	/// what Google puts in a new row.
	pub fn is_blank(&self, columns: &[SheetColumn]) -> bool {
		columns.iter().all(|column| {
			let value = column.kind.read(self.cell(column));
			match (&column.kind, value) {
				(SheetKind::Bool, Value::Bool(false)) => true,
				(SheetKind::Number { named }, Value::Int(0)) => {
					named == "RATINGS_CHIP"
				}
				(_, value) => value == Value::Null,
			}
		})
	}

	pub fn cell(&self, column: &SheetColumn) -> &CellData {
		static NONE: CellData = CellData {
			user_entered_value: None,
			effective_value: None,
			formatted_value: SmolStr::new_static(""),
		};
		self.cells.get(column.place).unwrap_or(&NONE)
	}

	/// Whether the cell is worked out, by its own formula or by one beside it
	/// that spills into it.
	pub fn is_computed(&self, column: &SheetColumn) -> bool {
		let cell = self.cell(column);
		match &cell.user_entered_value {
			Some(value) => matches!(value, ExtendedValue::FormulaValue(_)),
			None => cell.effective_value.is_some(),
		}
	}

	/// Whether every cell of a column that holds anything is worked out, one or
	/// more doing so.
	pub fn is_column_computed(rows: &[Self], column: &SheetColumn) -> bool {
		let mut held = rows
			.iter()
			.filter(|row| row.cell(column).effective_value.is_some())
			.peekable();
		held.peek().is_some() && held.all(|row| row.is_computed(column))
	}

	/// Whether each cell holds what it was given.
	pub fn holds(&self, given: &[Option<ExtendedValue>]) -> bool {
		given.iter().enumerate().all(|(place, given)| {
			let held = self
				.cells
				.get(place)
				.and_then(|cell| cell.user_entered_value.as_ref());
			given.is_none() || held == given.as_ref()
		})
	}

	/// The rows of `found` holding each of `given` in turn: together where
	/// they are, else apart, as where they filled a table's empty rows.
	pub fn landed(
		mut found: Vec<Self>,
		given: &[Vec<Option<ExtendedValue>>],
	) -> Option<Vec<Self>> {
		let together = found.windows(given.len()).position(|rows| {
			rows.iter().zip(given).all(|(row, given)| row.holds(given))
		});
		if let Some(place) = together {
			return found
				.drain(place..place + given.len())
				.collect::<Vec<_>>()
				.xsome();
		}
		let mut found = found.into_iter();
		given
			.iter()
			.map(|given| found.find(|row| row.holds(given)))
			.collect()
	}

	/// Its number as a person counts, and a digest of what was typed in it,
	/// which a formula's changing answer does not change.
	pub fn reference(&self) -> Result<RowRef> {
		let mut typed = self
			.cells
			.iter()
			.map(|cell| cell.user_entered_value.as_ref())
			.collect::<Vec<_>>();
		while typed.last().is_some_and(Option::is_none) {
			typed.pop();
		}
		let digest = digest_ext::stable_id(&serde_json::to_vec(&typed)?);
		RowRef::parse(&format!("{}-{digest}", self.index + 1))
	}

	pub fn read(self, columns: &[SheetColumn]) -> Result<SharedRow> {
		SharedRow {
			reference: self.reference()?,
			cells: Map::new(columns.iter().map(|column| {
				(column.name.clone(), column.kind.read(self.cell(column)))
			})),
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
