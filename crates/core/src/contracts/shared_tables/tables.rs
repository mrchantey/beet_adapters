//! [`SharedTablesProvider`], what an adapter writes, and [`SharedTables`], the
//! handle over it.
use crate::prelude::*;
use beet::prelude::*;

/// The tables of one container people also edit by hand: a spreadsheet, a
/// workbook, a base or a database.
pub trait SharedTablesProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str>;

	/// Why nothing may be written to `table`, and what to do about it, `None`
	/// where it may. Told by its id alone, before anything is sent.
	fn read_only(&self, table: &SharedTableId) -> Option<&'static str> {
		let _ = table;
		None
	}

	fn tables(&self) -> Reply<Vec<SharedTable>>;
	/// In the product's order. Two of one name are refused.
	fn columns(&self, table: SharedTableId) -> Reply<Vec<SharedColumn>>;
	/// Blank rows left out.
	fn rows(
		&self,
		table: SharedTableId,
		page: Option<PageCursor>,
	) -> Reply<Paged<SharedRow>>;
	/// The rows holding `value` in `column`. For a product without
	/// [`SharedTableAbility::Find`], [`SharedTables::find`] reads every row.
	fn find(
		&self,
		table: SharedTableId,
		column: SmolStr,
		value: Value,
	) -> Reply<Vec<SharedRow>> {
		let _ = (table, column, value);
		Unsupported::reply(self, SharedTableAbility::Find)
	}
	/// At the end, answered in the order given.
	fn append(
		&self,
		table: SharedTableId,
		rows: Vec<Map>,
		token: CallToken,
	) -> Reply<Vec<SharedRow>>;
	/// The cells named, a `Null` clearing, an absent column left alone.
	fn update(
		&self,
		table: SharedTableId,
		row: RowRef,
		cells: Map,
	) -> Reply<SharedRow>;
	/// Update the one row whose `key` column holds the value in `cells`, or
	/// append it, as one step. For a product without
	/// [`SharedTableAbility::Upsert`], [`SharedTables::upsert`] finds then
	/// writes.
	fn upsert(
		&self,
		table: SharedTableId,
		key: SmolStr,
		cells: Map,
	) -> Reply<SharedRow> {
		let _ = (table, key, cells);
		Unsupported::reply(self, SharedTableAbility::Upsert)
	}
	fn remove(&self, table: SharedTableId, row: RowRef) -> Reply;
}

/// What not every table people share has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum SharedTableAbility {
	/// A [`RowRef`] names its row for as long as it exists.
	StableRows,
	/// The product enforces every column's schema.
	TypedColumns,
	/// The product filters rows itself. Every handle finds them all the same.
	Find,
	/// The product updates or appends as one step. Every handle upserts all the
	/// same, two at once then being able to both append.
	Upsert,
	/// An append whose reply is lost is sent again, the vendor taking its token
	/// once.
	Keyed,
}

/// What only a table people share can answer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SharedTablesError {
	/// The row is not where, or not as, it was read: read it again.
	#[error("a row of `{table}` moved since it was read: read it again")]
	RowMoved { table: SmolStr },
	#[error("{count} rows hold that value in `{column}`, so none is the one")]
	Ambiguous { column: SmolStr, count: usize },
	/// The reply was lost after these were written.
	#[error("only {} of the rows are known to be written", .confirmed.len())]
	PartlyWritten { confirmed: Vec<RowRef> },
	#[error("the column `{column}` is worked out by the product")]
	NotWritable { column: SmolStr },
	/// Nothing was sent.
	#[error("`{table}` is only read: {why}")]
	ReadOnly {
		table: SharedTableId,
		why: &'static str,
	},
}

vendor_ids! {
	/// The same after a rename.
	pub struct SharedTableId;
	/// The vendor's id, or a position and a digest of the row read there.
	pub struct RowRef;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SharedTable {
	pub id: SharedTableId,
	pub name: SmolStr,
}

/// `schema` is Beet's, its key the column's name, `Any` for what a spreadsheet
/// holds. `writable` is false for a formula column, and for each of a table
/// that is only read.
///
/// A schema is `String`, `F64`, `Bool`, an `EnumSchema` of its choices or a
/// `ListSchema` of one, a day or an instant ISO 8601 text as Beet writes its own
/// [`Date`], its description saying which. A kind the core does not know is
/// `Any`, its description the vendor's word for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SharedColumn {
	pub schema: NamedFieldSchema,
	pub writable: bool,
}

/// Every column by name, `Null` where empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SharedRow {
	pub reference: RowRef,
	pub cells: Map,
}

contract_handle! {
	/// The tables of one container, whichever product keeps it.
	pub struct SharedTables(SharedTablesProvider, SharedTableAbility);

	fn tables() -> Vec<SharedTable>;
	fn columns(table: SharedTableId) -> Vec<SharedColumn>;
	fn rows(table: SharedTableId, page: Option<PageCursor>) -> Paged<SharedRow>;
}

impl SharedTables {
	/// The most rows read to find one, where the product cannot filter.
	pub const FIND_LIMIT: usize = 10_000;

	/// The table of this name, an error listing those there are.
	pub async fn table(&self, name: &str) -> Result<SharedTable> {
		let tables = self.tables().await?;
		tables
			.iter()
			.find(|table| table.name == name)
			.cloned()
			.ok_or_else(|| {
				let names = tables
					.iter()
					.map(|table| format!("`{}`", table.name))
					.collect::<Vec<_>>()
					.join(", ");
				bevyhow!("there is no table `{name}`, only {names}")
			})
	}

	/// The rows holding `value` in `column`. Where the product cannot filter it
	/// reads every page, refusing past [`FIND_LIMIT`](Self::FIND_LIMIT) rows.
	pub fn find(
		&self,
		table: SharedTableId,
		column: SmolStr,
		value: Value,
	) -> Reply<Vec<SharedRow>> {
		if self.supports(SharedTableAbility::Find) {
			return self.provider.find(table, column, value);
		}
		let this = self.clone();
		Box::pin(async move {
			let mut found = Vec::new();
			this.each_row(table, |row| {
				if row
					.cells
					.get(&column)
					.is_ok_and(|cell| Self::is_same(cell, &value))
				{
					found.push(row);
				}
				true
			})
			.await?;
			found.xok()
		})
	}

	/// Whether nothing may be written to `table`.
	pub fn is_only_read(&self, table: &SharedTableId) -> bool {
		self.provider.read_only(table).is_some()
	}

	/// # Errors
	/// Errors where [nothing may be written](SharedTablesProvider::read_only)
	/// to `table`.
	fn check_written(&self, table: &SharedTableId) -> Result {
		match self.provider.read_only(table) {
			Some(why) => Err(SharedTablesError::ReadOnly {
				table: table.clone(),
				why,
			}
			.into()),
			None => OK,
		}
	}

	/// [`SharedTablesProvider::update`], of a table that may be written.
	pub fn update(
		&self,
		table: SharedTableId,
		row: RowRef,
		cells: Map,
	) -> Reply<SharedRow> {
		match self.check_written(&table) {
			Ok(()) => self.provider.update(table, row, cells),
			Err(err) => Box::pin(async move { Err(err) }),
		}
	}

	/// [`SharedTablesProvider::remove`], of a table that may be written.
	pub fn remove(&self, table: SharedTableId, row: RowRef) -> Reply {
		match self.check_written(&table) {
			Ok(()) => self.provider.remove(table, row),
			Err(err) => Box::pin(async move { Err(err) }),
		}
	}

	/// Whether a cell holds `value`, a number being the same however it is
	/// written.
	pub fn is_same(cell: &Value, value: &Value) -> bool {
		cell == value
			|| matches!(
				(cell, value),
				(
					Value::Int(_) | Value::Uint(_) | Value::Float(_),
					Value::Int(_) | Value::Uint(_) | Value::Float(_)
				)
			) && cell.as_f64().ok() == value.as_f64().ok()
	}

	/// Update the one row whose `key` column holds the value in `cells`, or
	/// append it. Where the product has no such step it
	/// [finds then writes](Self::find_then_write).
	pub fn upsert(
		&self,
		table: SharedTableId,
		key: SmolStr,
		cells: Map,
	) -> Reply<SharedRow> {
		if let Err(err) = self.check_written(&table) {
			return Box::pin(async move { Err(err) });
		}
		match self.supports(SharedTableAbility::Upsert) {
			true => self.provider.upsert(table, key, cells),
			false => self.find_then_write(table, key, cells),
		}
	}

	/// [`upsert`](Self::upsert) in two steps, so two at once may both append.
	/// Also for a product whose own takes some columns and not `key`.
	pub fn find_then_write(
		&self,
		table: SharedTableId,
		key: SmolStr,
		cells: Map,
	) -> Reply<SharedRow> {
		let this = self.clone();
		Box::pin(async move {
			let value = cells.get(&key).cloned().map_err(|_| {
				bevyhow!("the row holds no `{key}`, the column it is found by")
			})?;
			let mut found =
				this.find(table.clone(), key.clone(), value).await?;
			match found.len() {
				0 => this
					.append(table, vec![cells], CallToken::mint())
					.await?
					.pop()
					.ok_or_else(|| {
						bevyhow!("the product answered no row it appended")
					}),
				1 => {
					let row = found.remove(0).reference;
					this.update(table, row, cells).await
				}
				count => {
					Err(SharedTablesError::Ambiguous { column: key, count }
						.into())
				}
			}
		})
	}

	/// [`SharedTablesProvider::append`], once for each token, of a table that
	/// may be written.
	pub fn append(
		&self,
		table: SharedTableId,
		rows: Vec<Map>,
		token: CallToken,
	) -> Reply<Vec<SharedRow>> {
		if let Err(err) = self.check_written(&table) {
			return Box::pin(async move { Err(err) });
		}
		let provider = self.provider.clone();
		let reader = self.clone();
		let read_from = table.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"table/append",
			token,
			(table.clone(), rows.clone()),
			move |token| provider.append(table, rows, token),
			|rows| {
				rows.iter()
					.map(|row| row.reference.to_string().into())
					.collect()
			},
			move |ids| {
				Box::pin(async move {
					let mut found = vec![None; ids.len()];
					reader
						.each_row(read_from.clone(), |row| {
							if let Some(index) = ids
								.iter()
								.position(|id| id == row.reference.as_str())
							{
								found[index] = Some(row);
							}
							found.iter().any(Option::is_none)
						})
						.await?;
					found.into_iter().collect::<Option<Vec<_>>>().ok_or_else(
						|| {
							SharedTablesError::RowMoved {
								table: read_from.to_string().into(),
							}
							.into()
						},
					)
				})
			},
		)
	}

	/// Every row of `table` through `func` until it answers false, refusing
	/// past [`FIND_LIMIT`](Self::FIND_LIMIT).
	pub(super) async fn each_row(
		&self,
		table: SharedTableId,
		mut func: impl Send + FnMut(SharedRow) -> bool,
	) -> Result {
		let mut page = None;
		let mut read = 0;
		loop {
			let rows = self.rows(table.clone(), page).await?;
			read += rows.items.len();
			if read > Self::FIND_LIMIT {
				bevybail!(
					"the table `{table}` holds more than {} rows, too many to \
					 read through",
					Self::FIND_LIMIT
				);
			}
			for row in rows.items {
				if !func(row) {
					return OK;
				}
			}
			match rows.next {
				Some(next) => page = Some(next),
				None => return OK,
			}
		}
	}
}

impl Contract for SharedTables {
	const PREFIX: &'static str = "table";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<TableList>("table/list"),
			Verb::read::<TableColumns>("table/columns/:table"),
			Verb::read::<TableRows>("table/rows/:table"),
			Verb::read::<TableFind>("table/find"),
			Verb::write::<TableAppend>("table/append"),
			Verb::write::<TableUpdate>("table/update"),
			Verb::write::<TableUpsert>("table/upsert"),
			Verb::write::<TableRemove>("table/remove/:table/:row")
				.shows(super::table_verbs::describe_row),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	/// A table in memory, a page to a row, that can neither filter nor upsert.
	#[derive(Clone, Default)]
	struct OneTable(Arc<Mutex<Vec<SharedRow>>>);

	impl OneTable {
		fn id() -> SharedTableId { SharedTableId::parse("t1").unwrap() }
	}

	impl ProductProvider for OneTable {
		fn id(&self) -> &'static str { "one_table" }
		fn describe(&self) -> String { "one table".into() }
	}

	impl SharedTablesProvider for OneTable {
		fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str> {
			matches!(
				ability,
				SharedTableAbility::Find
					| SharedTableAbility::Upsert
					| SharedTableAbility::Keyed
			)
			.then_some("it is a list in memory")
		}
		fn tables(&self) -> Reply<Vec<SharedTable>> {
			Box::pin(async {
				Ok(vec![SharedTable {
					id: Self::id(),
					name: "Orders".into(),
				}])
			})
		}
		fn columns(&self, _table: SharedTableId) -> Reply<Vec<SharedColumn>> {
			Box::pin(async { Ok(Vec::new()) })
		}
		fn rows(
			&self,
			_table: SharedTableId,
			page: Option<PageCursor>,
		) -> Reply<Paged<SharedRow>> {
			let index = page
				.map(|page| page.as_str().parse::<usize>().unwrap())
				.unwrap_or_default();
			let rows = self.0.lock().unwrap();
			let paged = Paged {
				items: rows.get(index).cloned().into_iter().collect(),
				next: (index + 1 < rows.len())
					.then(|| PageCursor::new((index + 1).to_string())),
			};
			Box::pin(async move { Ok(paged) })
		}
		fn append(
			&self,
			_table: SharedTableId,
			cells: Vec<Map>,
			_token: CallToken,
		) -> Reply<Vec<SharedRow>> {
			let mut rows = self.0.lock().unwrap();
			let start = rows.len();
			rows.extend(cells.into_iter().enumerate().map(|(index, cells)| {
				SharedRow {
					reference: RowRef::parse(&format!("r{}", start + index))
						.unwrap(),
					cells,
				}
			}));
			let added = rows[start..].to_vec();
			Box::pin(async move { Ok(added) })
		}
		fn update(
			&self,
			_table: SharedTableId,
			row: RowRef,
			cells: Map,
		) -> Reply<SharedRow> {
			let mut rows = self.0.lock().unwrap();
			let held =
				rows.iter_mut().find(|held| held.reference == row).unwrap();
			held.cells.extend(cells.0);
			let held = held.clone();
			Box::pin(async move { Ok(held) })
		}
		fn remove(&self, _table: SharedTableId, row: RowRef) -> Reply {
			self.0.lock().unwrap().retain(|held| held.reference != row);
			Box::pin(async { OK })
		}
	}

	fn order(name: &str, cups: i64) -> Map {
		Map::new([
			("name", Value::Str(name.into())),
			("cups", Value::Int(cups)),
		])
	}

	/// One row for each key, found past the first page, two being refused.
	#[beet::test]
	async fn upserts_without_a_filter() {
		let tables = SharedTables::new(OneTable::default());
		let upsert =
			|cells: Map| tables.upsert(OneTable::id(), "name".into(), cells);
		upsert(order("Ann", 1)).await.unwrap();
		let first = upsert(order("Bo", 1)).await.unwrap();
		upsert(order("Bo", 2))
			.await
			.unwrap()
			.reference
			.xpect_eq(first.reference);
		let found = tables
			.find(OneTable::id(), "cups".into(), Value::Int(2))
			.await
			.unwrap();
		found.len().xpect_eq(1);
		// a second row of the key, as a person may add one
		tables
			.append(OneTable::id(), vec![order("Bo", 3)], CallToken::mint())
			.await
			.unwrap();
		upsert(order("Bo", 4)).await.unwrap_err();
	}

	#[beet::test]
	async fn a_missing_table_lists_the_others() {
		let tables = SharedTables::new(OneTable::default());
		tables
			.table("Orders")
			.await
			.unwrap()
			.id
			.xpect_eq(OneTable::id());
		tables
			.table("Order")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`Orders`");
	}
}
