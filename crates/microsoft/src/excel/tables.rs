//! [`ExcelTables`], a workbook's tables on the contract.
use super::table::*;
use super::workbook::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The tables of one workbook.
#[derive(Clone)]
pub(super) struct ExcelTables {
	pub book: Workbook,
}

impl ExcelTables {
	/// How many rows are read at once, an answer holding 5 MB at the most
	/// ([Resource limits](https://learn.microsoft.com/en-us/office/dev/add-ins/concepts/resource-limits-and-performance-optimization#excel-add-ins)).
	const PAGE: usize = 500;
	/// How often one write is asked for whose answer is lost.
	const TRIES: usize = 3;
	/// Why a sheet is only read. Excel adds a row to a table and removes one
	/// of it itself, and a row of a sheet is no more than its place, which is
	/// another's once a person inserts one above.
	const ONLY_READ: &'static str = "a sheet with no table has no rows of its \
		own, so a write could land on another. In Excel, select the range and \
		choose Insert, Table, then ask for `table/list` again";

	fn moved(table: &BookTable) -> BevyError {
		SharedTablesError::RowMoved {
			table: table.name.clone(),
		}
		.into()
	}

	fn is_lost(err: &BevyError) -> bool {
		GraphApi::is(err, ApiFailureKind::OutcomeUnknown)
	}

	/// An error met after a write that was made, or may have been.
	fn unsure(&self, action: &'static str, err: BevyError) -> BevyError {
		self.book.api.failure(
			action,
			ApiFailureKind::OutcomeUnknown,
			format!("it may be done, and does not read: {err}"),
		)
	}

	/// The row at the place a reference names, `None` where there is none.
	async fn row_at(
		&self,
		table: &BookTable,
		index: usize,
	) -> Result<Option<BookRow>> {
		self.book.rows(table, index..index + 1).await?.pop().xok()
	}

	/// A row as it was read.
	async fn row(&self, table: &BookTable, row: &RowRef) -> Result<BookRow> {
		let index = BookRow::index_of(row)
			.filter(|index| table.body.contains(index))
			.ok_or_else(|| Self::moved(table))?;
		match self.row_at(table, index).await? {
			Some(found) if found.reference()? == *row => found.xok(),
			_ => Err(Self::moved(table)),
		}
	}

	/// The first rows, by which a column is worked out where each of its cells
	/// is.
	async fn first(&self, table: &BookTable) -> Result<Vec<BookRow>> {
		let start = table.body.start;
		let end = table.body.end.min(start + Self::PAGE);
		self.book.rows(table, start..end).await
	}

	/// The end of the last row that holds something, read from the last back.
	async fn end(&self, table: &BookTable) -> Result<usize> {
		let mut end = table.body.end;
		while end > table.body.start {
			let start = end.saturating_sub(Self::PAGE).max(table.body.start);
			let rows = self.book.rows(table, start..end).await?;
			if let Some(last) = rows.iter().rfind(|row| !row.is_blank(table)) {
				return (last.index + 1).xok();
			}
			end = start;
		}
		end.xok()
	}

	/// The rows given, where they stand one after another from `since` on,
	/// another's perhaps before them.
	async fn given(
		&self,
		table: &BookTable,
		since: usize,
		given: &[Map],
	) -> Result<Option<Vec<SharedRow>>> {
		let end = self.book.end(table).await?;
		let mut rows = Vec::new();
		let mut start = since;
		while start < end {
			let next = end.min(start + Self::PAGE);
			rows.extend(self.book.rows(table, start..next).await?);
			start = next;
			let place = rows.windows(given.len()).position(|rows| {
				rows.iter()
					.zip(given)
					.all(|(row, given)| row.holds(table, given))
			});
			if let Some(place) = place {
				return rows[place..place + given.len()]
					.iter()
					.map(|row| row.read(table))
					.collect::<Result<Vec<_>>>()?
					.xsome()
					.xok();
			}
		}
		None.xok()
	}

	fn check_writable(
		table: &BookTable,
		cells: &Map,
		is_computed: impl Fn(usize) -> bool,
	) -> Result {
		for (name, _) in cells.iter() {
			if is_computed(table.column(name)?.place) {
				return Err(SharedTablesError::NotWritable {
					column: name.clone(),
				}
				.into());
			}
		}
		OK
	}
}

impl ProductProvider for ExcelTables {
	fn id(&self) -> &'static str { "excel" }
	fn describe(&self) -> String { self.book.describe() }
}

impl SharedTablesProvider for ExcelTables {
	fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str> {
		match ability {
			SharedTableAbility::StableRows => {
				Some("a row is its place, and has no id even in a table")
			}
			SharedTableAbility::TypedColumns => {
				Some("each cell has a type of its own, and no column has one")
			}
			SharedTableAbility::Find => Some(
				"a filter hides rows from everybody who has the workbook open, \
				 and a function that looks one up answers the first alone",
			),
			SharedTableAbility::Upsert => {
				Some("no method writes a row by what one holds")
			}
			// not by the token: the rows are looked for before another try
			SharedTableAbility::Keyed => None,
		}
	}

	fn read_only(&self, table: &SharedTableId) -> Option<&'static str> {
		matches!(BookPlace::of(table), Some(BookPlace::Sheet(_)))
			.then_some(Self::ONLY_READ)
	}

	fn tables(&self) -> Reply<Vec<SharedTable>> {
		let book = self.book.clone();
		Box::pin(async move { book.tables().await })
	}

	/// A column is worked out where each of its first cells is.
	fn columns(&self, table: SharedTableId) -> Reply<Vec<SharedColumn>> {
		let this = self.clone();
		let is_written = self.read_only(&table).is_none();
		Box::pin(async move {
			let table = this.book.table(&table).await?;
			let rows = this.first(&table).await?;
			table
				.columns
				.iter()
				.map(|column| SharedColumn {
					schema: NamedFieldSchema::new(
						column.name.clone(),
						ValueSchema::Any,
					)
					.optional(),
					writable: is_written
						&& !BookRow::is_column_computed(&rows, column.place),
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
			let table = this.book.table(&table).await?;
			let start = match page {
				Some(page) => page.as_str().parse::<usize>()?,
				None => table.body.start,
			};
			let end = table.body.end.min(start.saturating_add(Self::PAGE));
			Paged {
				items: this
					.book
					.rows(&table, start..end)
					.await?
					.iter()
					.filter(|row| !row.is_blank(&table))
					.map(|row| row.read(&table))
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
		_token: CallToken,
	) -> Reply<Vec<SharedRow>> {
		const ACTION: &str = "append rows";
		let this = self.clone();
		Box::pin(async move {
			if rows.is_empty() {
				return Vec::new().xok();
			}
			let _writing = this.book.writing.lock().await;
			// 1. what each is to hold
			let table = this.book.table(&table).await?;
			let known = this.first(&table).await?;
			let mut entries = Vec::new();
			for row in &rows {
				Self::check_writable(&table, row, |place| {
					BookRow::is_column_computed(&known, place)
				})?;
				let row = table.entries(row)?;
				if row.iter().all(|cell| cell.is_null() || *cell == "") {
					bevybail!("a row to append to `{}` is empty", table.name);
				}
				entries.push(row);
			}
			// 2. at the end, asked again only where they are not there, since
			// what an answer was lost of may be done
			let since = this.end(&table).await?;
			for tries in 1.. {
				let answer = this.book.act(table.append(&entries)?).await;
				let lost = match answer {
					Ok(()) => None,
					Err(err) if Self::is_lost(&err) => Some(err),
					Err(err) => return Err(err),
				};
				let given = this
					.given(&table, since, &rows)
					.await
					.map_err(|err| this.unsure(ACTION, err))?;
				match (given, lost) {
					(Some(rows), _) => return rows.xok(),
					(None, None) => bevybail!(
						"the rows were appended to `{}`, and have been moved \
						 or changed since",
						table.name
					),
					(None, Some(err)) if tries == Self::TRIES => {
						return Err(err);
					}
					(None, Some(_)) => {}
				}
				GraphApi::pause().await;
			}
			unreachable!("the last try answers");
		})
	}

	fn update(
		&self,
		table: SharedTableId,
		row: RowRef,
		cells: Map,
	) -> Reply<SharedRow> {
		const ACTION: &str = "update row";
		let this = self.clone();
		Box::pin(async move {
			let _writing = this.book.writing.lock().await;
			// 1. the row as it was read, or none
			let table = this.book.table(&table).await?;
			let found = this.row(&table, &row).await?;
			let entries = table.entries(&cells)?;
			// 2. none worked out, an empty one going by the rest of its column
			let known = this.first(&table).await?;
			Self::check_writable(&table, &cells, |place| {
				found.is_computed(place)
					|| BookRow::is_column_computed(&known, place)
			})?;
			if cells.is_empty() {
				return found.read(&table);
			}
			// 3. those cells alone, asked again only where the row is still as
			// it was
			for tries in 1.. {
				let call = table.update(found.index, &entries);
				let lost = match this.book.act(call).await {
					Ok(()) => None,
					Err(err) if Self::is_lost(&err) => Some(err),
					Err(err) => return Err(err),
				};
				let now = this
					.row_at(&table, found.index)
					.await
					.map_err(|err| this.unsure(ACTION, err))?
					.ok_or_else(|| Self::moved(&table))?;
				match lost {
					_ if now.holds(&table, &cells) => return now.read(&table),
					None => bevybail!(
						"the row of `{}` was written, and has been moved or \
						 changed since",
						table.name
					),
					Some(err)
						if tries == Self::TRIES || now.reference()? != row =>
					{
						return Err(err);
					}
					Some(_) => GraphApi::pause().await,
				}
			}
			unreachable!("the last try answers");
		})
	}

	fn remove(&self, table: SharedTableId, row: RowRef) -> Reply {
		const ACTION: &str = "remove row";
		let this = self.clone();
		Box::pin(async move {
			let _writing = this.book.writing.lock().await;
			let table = this.book.table(&table).await?;
			let index = this.row(&table, &row).await?.index;
			for tries in 1.. {
				let err = match this.book.act(table.remove(index)?).await {
					Err(err) if Self::is_lost(&err) => err,
					answer => return answer,
				};
				// the one beneath it may be its very like, so by how many there
				// are, a table never having fewer than one
				let unsure = |err| this.unsure(ACTION, err);
				if this.book.end(&table).await.map_err(unsure)? < table.body.end
				{
					return OK;
				}
				let now = this.row_at(&table, index).await.map_err(unsure)?;
				match now {
					Some(now) if now.is_blank(&table) => return OK,
					Some(now)
						if tries < Self::TRIES && now.reference()? == row => {}
					_ => return Err(err),
				}
				GraphApi::pause().await;
			}
			unreachable!("the last try answers");
		})
	}
}
