//! [`GoogleSheetsTables`], a spreadsheet's tables on the contract.
use super::api::*;
use super::table::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The tables of one spreadsheet.
#[derive(Clone)]
pub(super) struct GoogleSheetsTables {
	pub api: SheetsApi,
}

impl GoogleSheetsTables {
	/// How many rows are read at once, some 2 MB of them being as many as
	/// Google advises
	/// ([Usage limits](https://developers.google.com/workspace/sheets/api/limits)).
	const PAGE: usize = 1_000;

	fn moved(table: &SheetTable) -> BevyError {
		SharedTablesError::RowMoved {
			table: table.name.clone(),
		}
		.into()
	}

	/// A row as it was read, and the columns it has.
	async fn row(
		&self,
		table: &SheetTable,
		row: &RowRef,
	) -> Result<(Vec<SheetColumn>, SheetRow)> {
		let index = SheetRow::index_of(row)
			.filter(|index| table.body.contains(index))
			.ok_or_else(|| Self::moved(table))?;
		let range = index..index + 1;
		let (columns, [found]) = self.api.rows(table, [range]).await?;
		let found =
			found.into_iter().next().ok_or_else(|| Self::moved(table))?;
		match found.reference()? == *row {
			true => (columns, found).xok(),
			false => Err(Self::moved(table)),
		}
	}

	/// The first rows, by which a column is worked out where each of its cells
	/// is.
	async fn first(
		&self,
		table: &SheetTable,
	) -> Result<(Vec<SheetColumn>, Vec<SheetRow>)> {
		let start = table.body.start;
		let end = table.body.end.min(start + Self::PAGE);
		let (columns, [rows]) = self.api.rows(table, [start..end]).await?;
		(columns, rows).xok()
	}

	/// The first empty row of a table, where Google begins to add to one
	/// ([Tables](https://developers.google.com/workspace/sheets/api/guides/tables#append-values)),
	/// else `end`, as for any tab. `first` is its first page of rows.
	async fn free(
		&self,
		table: &SheetTable,
		columns: &[SheetColumn],
		first: Vec<SheetRow>,
		end: usize,
	) -> Result<usize> {
		if !table.is_typed() {
			return end.xok();
		}
		let mut start = table.body.start;
		let mut rows = first;
		while start < end {
			let next = end.min(start + Self::PAGE);
			if start > table.body.start {
				let (_, [page]) =
					self.api.rows(table, [start..next]).await?;
				rows = page;
			}
			let full = rows
				.iter()
				.filter(|row| !row.is_blank(columns))
				.map(|row| row.index)
				.collect::<HashSet<_>>();
			if let Some(free) =
				(start..next).find(|index| !full.contains(index))
			{
				return free.xok();
			}
			start = next;
		}
		end.xok()
	}

	fn not_writable(column: &SheetColumn) -> BevyError {
		SharedTablesError::NotWritable {
			column: column.name.clone(),
		}
		.into()
	}

	/// The end of the last row that holds something, read from the last back.
	async fn end(
		&self,
		table: &SheetTable,
	) -> Result<(Vec<SheetColumn>, usize)> {
		let mut end = table.body.end;
		loop {
			let start = end.saturating_sub(Self::PAGE).max(table.body.start);
			let (columns, [rows]) = self.api.rows(table, [start..end]).await?;
			let last = rows.iter().rfind(|row| !row.is_blank(&columns));
			match last {
				Some(last) => return (columns, last.index + 1).xok(),
				None if start == table.body.start => {
					return (columns, start).xok();
				}
				None => end = start,
			}
		}
	}

	/// Each of `cells` by its column.
	///
	/// # Errors
	/// Errors where the table has no such column.
	fn cells<'a>(
		table: &SheetTable,
		columns: &'a [SheetColumn],
		cells: &Map,
	) -> Result<Vec<(&'a SheetColumn, Option<ExtendedValue>)>> {
		cells
			.iter()
			.map(|(name, value)| {
				let column = columns
					.iter()
					.find(|column| column.name == *name)
					.ok_or_else(|| {
						let names = columns
							.iter()
							.map(|column| format!("`{}`", column.name))
							.collect::<Vec<_>>()
							.join(", ");
						bevyhow!(
							"`{}` has no column `{name}`, only {names}",
							table.name
						)
					})?;
				(column, column.kind.write(name, value)?).xok()
			})
			.collect()
	}
}

impl ProductProvider for GoogleSheetsTables {
	fn id(&self) -> &'static str { "google_sheets" }
	fn describe(&self) -> String {
		format!("google spreadsheet {}", self.api.spreadsheet)
	}
}

impl SharedTablesProvider for GoogleSheetsTables {
	fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str> {
		match ability {
			SharedTableAbility::StableRows => Some(
				"a row is its place, and what an app may leave on one is too \
				 little for every row",
			),
			SharedTableAbility::TypedColumns => {
				Some("a tab types nothing, only a table in one does")
			}
			SharedTableAbility::Find => {
				Some("no method reads rows by what they hold")
			}
			SharedTableAbility::Upsert => {
				Some("no method writes a row by what one holds")
			}
			SharedTableAbility::Keyed => None,
		}
	}

	fn tables(&self) -> Reply<Vec<SharedTable>> {
		let this = self.clone();
		Box::pin(async move {
			this.api
				.tables()
				.await?
				.into_iter()
				.map(|table| SharedTable {
					id: table.id,
					name: table.name,
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// A column is worked out where each of its first cells is.
	fn columns(&self, table: SharedTableId) -> Reply<Vec<SharedColumn>> {
		let this = self.clone();
		Box::pin(async move {
			let table = this.api.table(&table).await?;
			let (columns, rows) = this.first(&table).await?;
			columns
				.iter()
				.map(|column| SharedColumn {
					schema: column.kind.schema(&column.name),
					writable: !SheetRow::is_column_computed(&rows, column),
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}

	fn rows(
		&self,
		table: SharedTableId,
		page: Option<PageCursor>,
	) -> Reply<Paged<SharedRow>> {
		let this = self.clone();
		Box::pin(async move {
			let table = this.api.table(&table).await?;
			let start = match page {
				Some(page) => page.as_str().parse::<usize>()?,
				None => table.body.start,
			};
			let end = table.body.end.min(start + Self::PAGE);
			let (columns, [rows]) = this.api.rows(&table, [start..end]).await?;
			Paged {
				items: rows
					.into_iter()
					.filter(|row| !row.is_blank(&columns))
					.map(|row| row.read(&columns))
					.collect::<Result<Vec<_>>>()?,
				next: (end < table.body.end)
					.then(|| PageCursor::new(end.to_string())),
			}
			.xok()
		})
	}

	fn append(
		&self,
		table: SharedTableId,
		rows: Vec<Map>,
		token: CallToken,
	) -> Reply<Vec<SharedRow>> {
		let this = self.clone();
		Box::pin(async move {
			if rows.is_empty() {
				return Vec::new().xok();
			}
			// 1. what each is to hold
			let table = this.api.table(&table).await?;
			let (columns, end) = this.end(&table).await?;
			let (_, known) = this.first(&table).await?;
			let width = columns
				.iter()
				.map(|column| column.place + 1)
				.max()
				.unwrap_or_default();
			let mut given = Vec::new();
			for row in &rows {
				let mut cells = vec![None; width];
				for (column, value) in Self::cells(&table, &columns, row)? {
					if SheetRow::is_column_computed(&known, column) {
						return Err(Self::not_writable(column));
					}
					cells[column.place] = value;
				}
				if cells.iter().all(Option::is_none) {
					bevybail!("a row to append to `{}` is empty", table.name);
				}
				given.push(cells);
			}
			// 2. Google would fill a table's empty rows, so where one stands
			// above the end they are inserted there instead
			let free = this.free(&table, &columns, known, end).await?;
			let (requests, from) = match free < end && table.has_room_at(end) {
				true => (table.insert(end, &given).to_vec(), end),
				false => (vec![table.append(&given)], free),
			};
			// 3. where they came to stand, another's perhaps before them
			let found = this
				.api
				.write("append rows", &table, requests, from, None, &token)
				.await?;
			SheetRow::landed(found, &given)
				.ok_or_else(|| {
					bevyhow!(
						"the rows were appended to `{}`, and have been moved \
						 or changed since",
						table.name
					)
				})?
				.into_iter()
				.map(|row| row.read(&columns))
				.collect::<Result<Vec<_>>>()
		})
	}

	fn update(
		&self,
		table: SharedTableId,
		row: RowRef,
		cells: Map,
	) -> Reply<SharedRow> {
		let this = self.clone();
		Box::pin(async move {
			// 1. the row as it was read, or none
			let table = this.api.table(&table).await?;
			let (columns, found) = this.row(&table, &row).await?;
			let cells = Self::cells(&table, &columns, &cells)?;
			// 2. none worked out, an empty one going by the rest of its column
			let has_empty = cells.iter().any(|(column, _)| {
				found.cell(column).effective_value.is_none()
			});
			let known = match has_empty {
				true => this.first(&table).await?.1,
				false => Vec::new(),
			};
			if let Some((column, _)) = cells.iter().find(|(column, _)| {
				found.is_computed(column)
					|| found.cell(column).effective_value.is_none()
						&& SheetRow::is_column_computed(&known, column)
			}) {
				return Err(Self::not_writable(column));
			}
			// 3. each cell alone, so that no other is touched
			let requests = cells
				.iter()
				.map(|(column, value)| table.write(found.index, column, value))
				.collect::<Vec<_>>();
			if requests.is_empty() {
				return found.read(&columns);
			}
			let token = CallToken::mint();
			this.api
				.write(
					"update row",
					&table,
					requests,
					found.index,
					Some(1),
					&token,
				)
				.await?
				.into_iter()
				.next()
				// a row cleared of all it held
				.unwrap_or(SheetRow {
					index: found.index,
					cells: Vec::new(),
				})
				.read(&columns)
		})
	}

	fn remove(&self, table: SharedTableId, row: RowRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let table = this.api.table(&table).await?;
			let (_, found) = this.row(&table, &row).await?;
			let request = table.remove(found.index);
			let token = CallToken::mint();
			this.api
				.write(
					"remove row",
					&table,
					[request],
					found.index,
					Some(1),
					&token,
				)
				.await?;
			OK
		})
	}
}
