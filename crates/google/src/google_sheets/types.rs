//! What the Sheets API answers, as much as is read of it
//! ([Discovery document](https://sheets.googleapis.com/$discovery/rest?version=v4)).
use beet::prelude::*;

/// `Spreadsheet`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Spreadsheet {
	pub sheets: Vec<Sheet>,
	pub developer_metadata: Vec<DeveloperMetadata>,
}

impl Spreadsheet {
	/// What tells its tables.
	pub const SHAPE: &'static str = "sheets(properties(sheetId,title,sheetType,\
		gridProperties(rowCount,columnCount)),tables(tableId,name,range,\
		rowsProperties(footerColorStyle),columnProperties))";
	/// What tells the marks of writes.
	pub const MARKS: &'static str =
		"developerMetadata(metadataId,metadataKey,metadataValue)";
	/// What tells its cells.
	pub const CELLS: &'static str = "sheets(properties(sheetId),data(startRow,\
		startColumn,rowData(values(userEnteredValue,effectiveValue,\
		formattedValue))))";
}

/// `DeveloperMetadata`, what an app keeps beside a spreadsheet and nobody sees.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct DeveloperMetadata {
	pub metadata_id: i64,
	pub metadata_key: SmolStr,
	pub metadata_value: SmolStr,
}

/// `Sheet`, a tab.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Sheet {
	pub properties: SheetProperties,
	pub tables: Vec<Table>,
	pub data: Vec<GridData>,
}

/// `SheetProperties`, a first tab's id being the zero that is left out.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct SheetProperties {
	pub sheet_id: i64,
	pub title: SmolStr,
	/// `GRID` where it is left out.
	pub sheet_type: Option<SmolStr>,
	pub grid_properties: GridProperties,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GridProperties {
	pub row_count: usize,
	pub column_count: usize,
}

/// `Table`, a range of a tab with a name and typed columns.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Table {
	pub table_id: SmolStr,
	pub name: SmolStr,
	pub range: GridRange,
	pub rows_properties: TableRowsProperties,
	pub column_properties: Vec<TableColumn>,
}

/// `GridRange`, from zero, each end the first past it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GridRange {
	pub start_row_index: usize,
	pub end_row_index: usize,
	pub start_column_index: usize,
	pub end_column_index: usize,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TableRowsProperties {
	/// "If this field is not set a footer is not added".
	pub footer_color_style: Option<serde_json::Value>,
}

/// `TableColumnProperties`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TableColumn {
	pub column_index: usize,
	pub column_name: SmolStr,
	pub column_type: Option<SmolStr>,
	pub data_validation_rule: Option<TableColumnRule>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TableColumnRule {
	pub condition: BooleanCondition,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct BooleanCondition {
	pub allow_multiple_selections: bool,
	pub values: Vec<ConditionValue>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ConditionValue {
	pub user_entered_value: SmolStr,
}

/// `GridData`, one for each range asked for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct GridData {
	pub start_row: usize,
	pub row_data: Vec<RowData>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct RowData {
	pub values: Vec<CellData>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct CellData {
	/// What was typed, a formula as itself.
	pub user_entered_value: Option<ExtendedValue>,
	/// What it comes to.
	pub effective_value: Option<ExtendedValue>,
	/// What a person sees.
	pub formatted_value: SmolStr,
}

/// `ExtendedValue`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ExtendedValue {
	NumberValue(f64),
	StringValue(SmolStr),
	BoolValue(bool),
	FormulaValue(SmolStr),
	ErrorValue(CellError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct CellError {
	pub r#type: SmolStr,
}

/// `BatchUpdateSpreadsheetResponse`, holding the cells a write asked back.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Updated {
	pub updated_spreadsheet: Spreadsheet,
}
