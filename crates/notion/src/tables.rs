//! The data sources of a workspace as the tables of [`SharedTablesProvider`].
use crate::client::*;
use crate::column::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Where a listing goes on from, a minute.
pub(crate) struct PageMinute;

impl PageMinute {
	pub fn write(minute: Timestamp) -> PageCursor {
		PageCursor::new(minute.format_iso8601_secs())
	}

	pub fn read(cursor: &PageCursor) -> Result<Timestamp> {
		let text = cursor.as_str();
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no page of a listing here"))
	}
}

impl NotionClient {
	/// The columns of a table, each of the name of its property.
	async fn table_columns(
		&self,
		table: &SharedTableId,
	) -> Result<Vec<PropertyColumn>> {
		PropertyColumn::all(self.source(table.as_str()).await?)
	}

	/// A page as a row.
	fn row(columns: &[PropertyColumn], page: &WirePage) -> Result<SharedRow> {
		let mut cells = Map::default();
		for column in columns {
			cells.insert(column.name().clone(), column.read(page));
		}
		SharedRow {
			reference: RowRef::parse(&page.id)?,
			cells,
		}
		.xok()
	}

	/// Whether nobody has written anything in a row.
	fn is_blank(columns: &[PropertyColumn], row: &SharedRow) -> bool {
		columns
			.iter()
			.filter(|column| column.is_writable())
			.all(|column| {
				matches!(
					row.cells.get(column.name()),
					Ok(Value::Null | Value::Bool(false)) | Err(_)
				)
			})
	}

	/// The rows of `table` that `filters` leave, and where to go on from.
	async fn table_rows(
		&self,
		table: &SharedTableId,
		columns: &[PropertyColumn],
		filters: Vec<Json>,
		since: Option<Timestamp>,
	) -> Result<(Vec<SharedRow>, Option<Timestamp>)> {
		let query = PageQuery {
			source: table.as_str().into(),
			properties: columns
				.iter()
				.map(|column| column.name().clone())
				.collect(),
			filters,
			time: PageTime::Created,
		};
		let (pages, next) = self.pages(&query, since).await?;
		let mut rows = Vec::with_capacity(pages.len());
		for page in pages {
			let row = Self::row(columns, &self.completed(page).await?)?;
			if !Self::is_blank(columns, &row) {
				rows.push(row);
			}
		}
		(rows, next).xok()
	}

	/// What a page is to be given for `cells`.
	///
	/// # Errors
	/// Errors for a column there is none of, one Notion works out and a value
	/// it does not hold.
	fn write_cells(columns: &[PropertyColumn], cells: &Map) -> Result<Json> {
		cells
			.iter()
			.map(|(name, value)| {
				let column = columns
					.iter()
					.find(|column| column.name() == name)
					.ok_or_else(|| {
						let names = columns
							.iter()
							.map(|column| format!("`{}`", column.name()))
							.collect::<Vec<_>>()
							.join(", ");
						bevyhow!("there is no column `{name}`, only {names}")
					})?;
				(name.clone(), column.write(value)?).xok()
			})
			.collect::<Result<Vec<_>>>()?
			.xmap(Self::object)
			.xok()
	}

	/// The properties of a page, each by its name.
	pub fn object(values: impl IntoIterator<Item = (SmolStr, Json)>) -> Json {
		values
			.into_iter()
			.map(|(name, value)| (name.to_string(), value))
			.collect::<serde_json::Map<_, _>>()
			.into()
	}

	/// Put a page in the trash, one there already being as asked.
	pub async fn trash(&self, page: &WirePage) -> Result {
		if page.in_trash {
			return OK;
		}
		let body = json!({ "in_trash": true });
		match self.update_page(&page.id, body).await {
			Ok(_) => OK,
			// asked again for want of an answer, a page in the trash may be
			// refused
			Err(err) => match self.any_page(&page.id).await {
				Ok(page) if page.in_trash => OK,
				_ => Err(err),
			},
		}
	}

	fn moved(table: &SharedTableId) -> BevyError {
		SharedTablesError::RowMoved {
			table: table.as_str().into(),
		}
		.into()
	}
}

impl SharedTablesProvider for NotionClient {
	fn lacks(&self, ability: SharedTableAbility) -> Option<&'static str> {
		match ability {
			SharedTableAbility::StableRows
			| SharedTableAbility::TypedColumns
			| SharedTableAbility::Find => None,
			SharedTableAbility::Upsert => {
				Some("a page is made or updated, never whichever is right")
			}
			SharedTableAbility::Keyed => {
				Some("Notion keeps no key a page is made under")
			}
		}
	}

	fn tables(&self) -> Reply<Vec<SharedTable>> {
		let this = self.clone();
		Box::pin(async move {
			this.all_sources()
				.await?
				.iter()
				.map(|source| {
					SharedTable {
						id: SharedTableId::parse(&source.id)?,
						name: source.name(),
					}
					.xok()
				})
				.collect()
		})
	}

	fn columns(&self, table: SharedTableId) -> Reply<Vec<SharedColumn>> {
		let this = self.clone();
		Box::pin(async move {
			this.table_columns(&table)
				.await?
				.iter()
				.map(PropertyColumn::shared)
				.collect::<Vec<_>>()
				.xok()
		})
	}

	/// In the order they were made.
	fn rows(
		&self,
		table: SharedTableId,
		page: Option<PageCursor>,
	) -> Reply<Paged<SharedRow>> {
		let this = self.clone();
		Box::pin(async move {
			let since = page.as_ref().map(PageMinute::read).transpose()?;
			let columns = this.table_columns(&table).await?;
			let (items, next) =
				this.table_rows(&table, &columns, default(), since).await?;
			Paged {
				items,
				next: next.map(PageMinute::write),
			}
			.xok()
		})
	}

	fn find(
		&self,
		table: SharedTableId,
		column: SmolStr,
		value: Value,
	) -> Reply<Vec<SharedRow>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. what to ask for
			let columns = this.table_columns(&table).await?;
			let sought = columns
				.iter()
				.find(|known| *known.name() == column)
				.ok_or_else(|| bevyhow!("there is no column `{column}`"))?
				.seek(&value);
			let filters = match sought {
				Sought::Nowhere => return Vec::new().xok(),
				Sought::Where(filters) => filters,
				Sought::Everywhere => default(),
			};
			// 2. each of them that does hold it
			let mut found = Vec::new();
			let (mut since, mut read) = (None, 0);
			loop {
				let (rows, next) = this
					.table_rows(&table, &columns, filters.clone(), since)
					.await?;
				read += rows.len();
				found.extend(rows.into_iter().filter(|row| {
					row.cells
						.get(&column)
						.is_ok_and(|cell| SharedTables::is_same(cell, &value))
				}));
				if next.is_none() {
					return found.xok();
				}
				if read > SharedTables::FIND_LIMIT {
					bevybail!(
						"the table `{table}` holds more than {} rows that may \
						 hold it, too many to read through",
						SharedTables::FIND_LIMIT
					);
				}
				since = next;
			}
		})
	}

	/// A page for each, in the order given, once every one is known to be right.
	fn append(
		&self,
		table: SharedTableId,
		rows: Vec<Map>,
		_: CallToken,
	) -> Reply<Vec<SharedRow>> {
		let this = self.clone();
		Box::pin(async move {
			let columns = this.table_columns(&table).await?;
			let written = rows
				.iter()
				.map(|cells| Self::write_cells(&columns, cells))
				.collect::<Result<Vec<_>>>()?;
			let mut made = Vec::with_capacity(written.len());
			for properties in written {
				let page = this
					.create_page(table.as_str(), properties, default())
					.await;
				match page {
					Ok(page) => made.push(Self::row(&columns, &page)?),
					Err(err) if made.is_empty() => return Err(err),
					Err(err) => {
						warn!("a row after {} was not made: {err}", made.len());
						return Err(SharedTablesError::PartlyWritten {
							confirmed: made
								.into_iter()
								.map(|row| row.reference)
								.collect(),
						}
						.into());
					}
				}
			}
			made.xok()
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
			let columns = this.table_columns(&table).await?;
			let properties = Self::write_cells(&columns, &cells)?;
			let page = this
				.page(table.as_str(), row.as_str())
				.await?
				.ok_or_else(|| Self::moved(&table))?;
			let page = match cells.is_empty() {
				true => page,
				false => {
					let body = json!({ "properties": properties });
					this.update_page(&page.id, body).await?
				}
			};
			Self::row(&columns, &page)
		})
	}

	/// To the trash, from which it can be restored.
	fn remove(&self, table: SharedTableId, row: RowRef) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let page = this.any_page(row.as_str()).await?;
			match Self::is_of(&page, table.as_str()) {
				true => this.trash(&page).await,
				false => Err(Self::moved(&table)),
			}
		})
	}
}
