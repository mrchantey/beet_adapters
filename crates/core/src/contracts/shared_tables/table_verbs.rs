//! The shared tables contract's routes.
use crate::prelude::*;
use beet::prelude::*;

/// The tables of this container.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableList(cx: ActionContext<RequestParts>) -> Result<MediaBytes> {
	let tables = SharedTables::of(&cx.caller).await?.tables().await?;
	MediaBytes::serialize(MediaType::Json, &tables)
}

/// A table's columns, what each holds and whether it may be written.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableColumns(
	/// The table's id.
	#[param(path)]
	table: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let columns = SharedTables::of(&cx.caller)
		.await?
		.columns(SharedTableId::parse(&table)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &columns)
}

/// A table's rows, blank ones left out.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableRows(
	/// The table's id.
	#[param(path)]
	table: SmolStr,
	/// Where to go on from, a last answer's `next`.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let rows = SharedTables::of(&cx.caller)
		.await?
		.rows(SharedTableId::parse(&table)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &rows)
}

/// What [`TableFind`] reads as its JSON body, a cell being in no log.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableFindInput {
	pub table: SharedTableId,
	pub column: SmolStr,
	pub value: Value,
}

/// The rows holding a value in a column.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableFind(
	cx: ActionContext<TableFindInput>,
) -> Result<MediaBytes> {
	let rows = SharedTables::of(&cx.caller)
		.await?
		.find(cx.input.table, cx.input.column, cx.input.value)
		.await?;
	MediaBytes::serialize(MediaType::Json, &rows)
}

/// What [`TableAppend`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableAppendInput {
	pub table: SharedTableId,
	/// Each row's cells by column.
	pub rows: Vec<Map>,
	/// Names this act, so asking again appends once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Add rows at the end of a table.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableAppend(
	cx: ActionContext<TableAppendInput>,
) -> Result<MediaBytes> {
	let tables = SharedTables::of(&cx.caller).await?;
	let input = cx.input;
	let token = input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let rows = tables.append(input.table, input.rows, token).await?;
	MediaBytes::serialize(MediaType::Json, &rows)
}

/// What [`TableUpdate`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableUpdateInput {
	pub table: SharedTableId,
	pub row: RowRef,
	/// The cells to write by column, `null` clearing one.
	pub cells: Map,
}

/// Write some of a row's cells, the rest left alone.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableUpdate(
	cx: ActionContext<TableUpdateInput>,
) -> Result<MediaBytes> {
	let row = SharedTables::of(&cx.caller)
		.await?
		.update(cx.input.table, cx.input.row, cx.input.cells)
		.await?;
	MediaBytes::serialize(MediaType::Json, &row)
}

/// What [`TableUpsert`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableUpsertInput {
	pub table: SharedTableId,
	/// The column a row is found by, its value among `cells`.
	pub key: SmolStr,
	pub cells: Map,
}

/// Write the one row a column's value names, or append it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableUpsert(
	cx: ActionContext<TableUpsertInput>,
) -> Result<MediaBytes> {
	let row = SharedTables::of(&cx.caller)
		.await?
		.upsert(cx.input.table, cx.input.key, cx.input.cells)
		.await?;
	MediaBytes::serialize(MediaType::Json, &row)
}

/// Remove a row.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TableRemove(
	/// The table's id.
	#[param(path)]
	table: SmolStr,
	/// The row's `reference`.
	#[param(path)]
	row: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SharedTables::of(&cx.caller)
		.await?
		.remove(SharedTableId::parse(&table)?, RowRef::parse(&row)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The table and the cells of the row a call names, for whoever is asked to
/// consent to it. No product reads one row by its reference, so its table is
/// read until it is met.
pub(super) async fn describe_row(cx: ActionContext<Request>) -> Result<String> {
	let table = SharedTableId::parse(&Verb::argument(&cx.input, "table")?)?;
	let row = RowRef::parse(&Verb::argument(&cx.input, "row")?)?;
	let tables = SharedTables::of(&cx.caller).await?;
	let name = tables
		.tables()
		.await?
		.into_iter()
		.find(|found| found.id == table)
		.map(|found| found.name)
		.ok_or_else(|| bevyhow!("there is no table `{table}`"))?;
	let mut found = None;
	tables
		.each_row(table, |read| {
			if read.reference == row {
				found = Some(read.cells);
			}
			found.is_none()
		})
		.await?;
	let cells = found
		.ok_or_else(|| bevyhow!("the table `{name}` has no row `{row}`"))?;
	format!("a row of `{name}`: {cells}").xok()
}
