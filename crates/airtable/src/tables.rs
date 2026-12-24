//! The tables of an [`AirtableBase`].
use crate::base::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

impl AirtableBase {
	/// The most rows one request writes.
	const BATCH: usize = 10;

	/// The rows of a page that hold something.
	fn read(
		table: &AirtableTable,
		records: Vec<WireRecord>,
	) -> Result<Vec<SharedRow>> {
		records
			.into_iter()
			.filter(|record| !table.is_blank(record))
			.map(|record| table.row(record))
			.collect()
	}

	fn no_row(action: &str, table: &AirtableTable, row: &RowRef) -> BevyError {
		Self::failure(
			action,
			ApiFailureKind::NotFound,
			format!("`{}` has no row `{row}`", table.name),
		)
	}

	/// The row by a listing of `table` alone,
	/// [Get record](https://airtable.com/developers/web/api/get-record)
	/// answering a row of any table of the base.
	async fn read_row(
		&self,
		action: &'static str,
		table: &AirtableTable,
		row: &RowRef,
	) -> Result<SharedRow> {
		let formula = format!(r#"RECORD_ID()="{row}""#);
		let record = self
			.records(action, &table.id, RowQuery {
				formula: Some(&formula),
				..default()
			})
			.await?
			.records
			.into_iter()
			.next()
			.ok_or_else(|| Self::no_row(action, table, row))?;
		table.row(record)
	}

	/// The address of a row, one of another product's being no row here.
	async fn row_path(
		&self,
		action: &str,
		table: &AirtableTable,
		row: &RowRef,
	) -> Result<String> {
		match WireId::is_of(WireId::RECORD, row.as_str()) {
			true => self.path(&table.id, &format!("/{row}")).await,
			false => Err(Self::no_row(action, table, row)),
		}
	}
}

impl SharedTablesProvider for AirtableBase {
	fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str> {
		match ability {
			SharedTableAbility::Keyed => {
				Some("a request to append carries no key of ours")
			}
			SharedTableAbility::StableRows
			| SharedTableAbility::TypedColumns
			| SharedTableAbility::Find
			| SharedTableAbility::Upsert => None,
		}
	}

	fn tables(&self) -> Reply<Vec<SharedTable>> {
		let this = self.clone();
		Box::pin(async move {
			this.all_tables("list tables")
				.await?
				.into_iter()
				.map(|table| {
					SharedTable {
						id: SharedTableId::parse(&table.id)?,
						name: table.name,
					}
					.xok()
				})
				.collect()
		})
	}

	fn columns(&self, table: SharedTableId) -> Reply<Vec<SharedColumn>> {
		let this = self.clone();
		Box::pin(async move {
			this.table("list columns", &table)
				.await?
				.fields
				.iter()
				.map(|field| field.column())
				.collect::<Vec<_>>()
				.xok()
		})
	}

	fn rows(
		&self,
		table: SharedTableId,
		page: Option<PageCursor>,
	) -> Reply<Paged<SharedRow>> {
		const ACTION: &str = "list rows";
		let this = self.clone();
		Box::pin(async move {
			let table = this.table(ACTION, &table).await?;
			let records = this
				.records(ACTION, &table.id, RowQuery {
					page: page.as_ref().map(PageCursor::as_str),
					..default()
				})
				.await?;
			Paged {
				items: Self::read(&table, records.records)?,
				next: records.offset.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// By a formula where one is known to find every such row, else by reading
	/// them all. Either way each is looked at here, a formula minding neither
	/// case nor a cell with nothing in it.
	fn find(
		&self,
		table: SharedTableId,
		column: SmolStr,
		value: Value,
	) -> Reply<Vec<SharedRow>> {
		const ACTION: &str = "find rows";
		let this = self.clone();
		Box::pin(async move {
			let table = this.table(ACTION, &table).await?;
			let formula = table.field(&column)?.formula(&value);
			let mut found = Vec::new();
			let (mut offset, mut read) = (None::<SmolStr>, 0);
			loop {
				let page = this
					.records(ACTION, &table.id, RowQuery {
						page: offset.as_deref(),
						formula: formula.as_deref(),
						..default()
					})
					.await?;
				read += page.records.len();
				if read > SharedTables::FIND_LIMIT {
					bevybail!(
						"`{}` holds more than {} rows to look through for \
						 that in `{column}`",
						table.name,
						SharedTables::FIND_LIMIT
					);
				}
				found.extend(
					Self::read(&table, page.records)?.into_iter().filter(
						|row| {
							row.cells
								.get(&column)
								.is_ok_and(|cell| cell.numeric_eq(&value))
						},
					),
				);
				offset = page.offset;
				if offset.is_none() {
					return found.xok();
				}
			}
		})
	}

	/// By [Create records](https://airtable.com/developers/web/api/create-records),
	/// ten at a time.
	fn append(
		&self,
		table: SharedTableId,
		rows: Vec<Map>,
		_token: CallToken,
	) -> Reply<Vec<SharedRow>> {
		const ACTION: &str = "append rows";
		let this = self.clone();
		Box::pin(async move {
			// 1. each as it will be written, so none is where one cannot be
			let table = this.table(ACTION, &table).await?;
			let mut records = Vec::new();
			for row in &rows {
				let fields = table.write(row)?;
				if fields.iter().all(|(_, value)| value.is_null()) {
					bevybail!("a row to append to `{}` is empty", table.name);
				}
				records.push(json!({ "fields": fields }));
			}
			// 2. in order, what is written before one fails being said
			let path = this.path(&table.id, "").await?;
			let mut added = Vec::<SharedRow>::new();
			for batch in records.chunks(Self::BATCH) {
				let request = Request::post(&path).with_json_body(&json!({
					"records": batch,
					"returnFieldsByFieldId": true,
				}))?;
				let answer = this
					.api
					.send(ACTION, request, Resend::Once {
						look: "find the rows",
					})
					.await
					.and_then(|answer| answer.json::<WireRecords>());
				match answer {
					Ok(answer) => {
						for record in answer.records {
							added.push(table.row(record)?);
						}
					}
					Err(err) if added.is_empty() => return Err(err),
					Err(err) => {
						warn!(
							"appending to `{}` stopped after {} rows: {err}",
							table.name,
							added.len()
						);
						return Err(SharedTablesError::PartlyWritten {
							confirmed: added
								.into_iter()
								.map(|row| row.reference)
								.collect(),
						}
						.into());
					}
				}
			}
			added.xok()
		})
	}

	/// By [Update record](https://airtable.com/developers/web/api/update-record),
	/// which leaves what is not named as it is.
	fn update(
		&self,
		table: SharedTableId,
		row: RowRef,
		cells: Map,
	) -> Reply<SharedRow> {
		const ACTION: &str = "update row";
		let this = self.clone();
		Box::pin(async move {
			let table = this.table(ACTION, &table).await?;
			let path = this.row_path(ACTION, &table, &row).await?;
			let fields = table.write(&cells)?;
			// nothing to write is a read
			if fields.is_empty() {
				return this.read_row(ACTION, &table, &row).await;
			}
			let request = Request::patch(path).with_json_body(&json!({
				"fields": fields,
				"returnFieldsByFieldId": true,
			}))?;
			let answer = this
				.api
				.send(ACTION, request, Resend::Once {
					look: "read the row, or write it again",
				})
				.await?;
			table.row(answer.json::<WireRecord>()?)
		})
	}

	/// By `performUpsert` of
	/// [Update multiple records](https://airtable.com/developers/web/api/update-multiple-records),
	/// for the columns it takes.
	fn upsert(
		&self,
		table: SharedTableId,
		key: SmolStr,
		cells: Map,
	) -> Reply<SharedRow> {
		const ACTION: &str = "upsert row";
		let this = self.clone();
		Box::pin(async move {
			// 1. a column it finds no row by, ie an email
			let held = this.table(ACTION, &table).await?;
			let field = held.field(&key)?;
			let value = cells.get(&key).cloned().unwrap_or_default();
			if !field.merges() || value.is_null() {
				return SharedTables::new(this)
					.find_then_write(table, key, cells)
					.await;
			}
			// 2. as one step
			let request = Request::patch(this.path(&held.id, "").await?)
				.with_json_body(&json!({
					"performUpsert": { "fieldsToMergeOn": [field.id] },
					"records": [{ "fields": held.write(&cells)? }],
					"returnFieldsByFieldId": true,
				}))?;
			let answer = this
				.api
				.send(ACTION, request, Resend::Once {
					look: "find the row, or ask again",
				})
				.await;
			let answer = match answer {
				Ok(answer) => answer.json::<WireRecords>()?,
				// 3. one it refuses, perhaps as several rows are of that key
				Err(err)
					if Self::refusal(&err) == Some(ApiFailureKind::Invalid) =>
				{
					let count =
						this.find(table, key.clone(), value).await?.len();
					return Err(match count {
						0 | 1 => err,
						count => {
							SharedTablesError::Ambiguous { column: key, count }
								.into()
						}
					});
				}
				Err(err) => return Err(err),
			};
			let record =
				answer.records.into_iter().next().ok_or_else(|| {
					bevyhow!("Airtable answered no row it wrote")
				})?;
			held.row(record)
		})
	}

	fn remove(&self, table: SharedTableId, row: RowRef) -> Reply {
		const ACTION: &str = "remove row";
		let this = self.clone();
		Box::pin(async move {
			let table = this.table(ACTION, &table).await?;
			let path = this.row_path(ACTION, &table, &row).await?;
			this.api
				.send(ACTION, Request::delete(path), Resend::Once {
					look: "find the row, or remove it again",
				})
				.await?;
			OK
		})
	}
}
