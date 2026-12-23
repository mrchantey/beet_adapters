//! A stand-in for one spreadsheet, answering as the
//! [discovery document](https://sheets.googleapis.com/$discovery/rest?version=v4)
//! and the [reference](https://developers.google.com/workspace/sheets/api/reference/rest)
//! have each method. Its refusals are of the form
//! [AIP-193](https://google.aip.dev/193) gives, the reference showing none.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

/// A pottery's spreadsheet: a tab of orders, a tab with a table of bookings, one
/// whose columns share a name and one that is a chart.
#[derive(Clone)]
struct GoogleSheetsMock(Arc<Mutex<Book>>);

#[derive(Clone, Default)]
struct Book {
	tabs: Vec<Tab>,
	/// By id, the key and the value.
	metadata: BTreeMap<i64, (String, String)>,
	/// A person's own change, made as the next write arrives.
	meanwhile: Option<Json>,
}

#[derive(Clone, Default)]
struct Tab {
	id: i64,
	title: &'static str,
	kind: &'static str,
	rows: usize,
	columns: usize,
	/// What was entered, an `ExtendedValue` or null, by row and column.
	cells: Vec<Vec<Json>>,
	table: Option<MockTable>,
}

#[derive(Clone)]
struct MockTable {
	/// The first row, and the first past the footer.
	rows: [usize; 2],
	columns: [usize; 2],
	names: Vec<(&'static str, &'static str)>,
	has_footer: bool,
}

struct SheetsRefusal(u16, &'static str, String);

impl SheetsRefusal {
	fn invalid(message: impl Into<String>) -> Self {
		Self(400, "INVALID_ARGUMENT", message.into())
	}

	fn not_found() -> Self {
		Self(
			404,
			"NOT_FOUND",
			"Requested entity was not found.".to_string(),
		)
	}

	fn body(&self) -> Json {
		json!({"error": {
			"code": self.0, "status": self.1, "message": self.2,
		}})
	}

	fn respond(&self, body: &Json) -> Response {
		let mut response = Response::with_json(body).unwrap();
		response.parts.status = StatusCode::new(self.0);
		response
	}
}

type Answered<T = Json> = Result<T, SheetsRefusal>;

impl GoogleSheetsMock {
	const ID: &'static str = "1OrdersOfThePottery";
	const ADDRESS: &'static str = "ann@example.com";
	const ORDERS: &'static str = "tab-0";
	const BOOKINGS: &'static str = "table-1234567890";
	const TWINS: &'static str = "tab-9";
	/// Rows enough that each is read in three pages.
	const ROWS: usize = 2_600;
	const STATES: [&'static str; 3] = ["Asked", "Paid", "=Done"];

	fn text(text: impl Into<String>) -> Json {
		json!({ "stringValue": text.into() })
	}

	fn number(number: f64) -> Json { json!({ "numberValue": number }) }

	fn new() -> Self {
		let text = |text: &str| Self::text(text);
		// 1. orders, a blank row among them and a cell under no name
		let mut orders = Tab {
			id: 0,
			title: "Orders, Ann's",
			kind: "GRID",
			rows: Self::ROWS,
			columns: 26,
			..default()
		};
		orders.set(0, 0, text("Name"));
		orders.set(0, 1, text("Cups"));
		orders.set(0, 2, text("Double"));
		orders.set(0, 4, text("Note"));
		for (number, row) in Self::places().into_iter().enumerate() {
			orders.set(row, 0, text(&format!("Order {number}")));
			orders.set(row, 1, Self::number(number as f64 + 1.0));
			orders.set(row, 2, json!({ "formulaValue": "=2*B" }));
			orders.set(row, 3, text("under no name"));
			if number % 2 == 0 {
				orders.set(row, 4, text("Blue"));
			}
		}
		// what is empty text is seen as nothing
		orders.set(20, 0, text(""));
		// 2. bookings, beneath a title and beside a note
		let mut bookings = Tab {
			id: 7,
			title: "Bookings board",
			kind: "GRID",
			rows: Self::ROWS + 40,
			columns: 12,
			table: Some(MockTable {
				rows: [2, 2 + Self::ROWS],
				columns: [1, 9],
				names: vec![
					("Guest", "TEXT"),
					("Seats", "DOUBLE"),
					("Shown", "BOOLEAN"),
					("State", "DROPDOWN"),
					("Day", "DATE"),
					("Arrives", "DATE_TIME"),
					("Potter", "PEOPLE_CHIP"),
					("Stars", "RATINGS_CHIP"),
				],
				has_footer: true,
			}),
			..default()
		};
		bookings.set(0, 1, text("What is booked"));
		bookings.set(1 + Self::ROWS, 1, text("The footer"));
		for (number, row) in Self::places().into_iter().enumerate() {
			let row = row + 2;
			bookings.set(row, 0, text(&format!("beside {number}")));
			bookings.set(row, 1, text(&format!("Guest {number}")));
			bookings.set(row, 2, Self::number(number as f64 + 1.5));
			bookings.set(row, 3, json!({ "boolValue": number % 2 == 0 }));
			bookings.set(row, 4, text("Asked"));
			bookings.set(row, 5, Self::number(46_447.0 + number as f64));
			bookings.set(row, 6, Self::number(46_447.375));
			bookings.set(row, 7, text("Robin Reed"));
			bookings.set(row, 8, Self::number(4.0));
		}
		// as a new row is filled by itself
		bookings.set(30, 3, json!({ "boolValue": false }));
		bookings.set(30, 8, Self::number(0.0));
		// 3. two columns of one name, and a chart
		let mut twins = Tab {
			id: 9,
			title: "Twins",
			kind: "GRID",
			rows: 10,
			columns: 3,
			..default()
		};
		twins.set(0, 0, text("Name"));
		twins.set(0, 1, text("Name"));
		let chart = Tab {
			id: 11,
			title: "Chart",
			kind: "OBJECT",
			..default()
		};
		Self(Arc::new(Mutex::new(Book {
			tabs: vec![orders, bookings, twins, chart],
			metadata: [(5, ("another".to_string(), "app's".to_string()))]
				.into(),
			meanwhile: None,
		})))
	}

	/// The rows that hold something, from the first beneath a header.
	fn places() -> Vec<usize> {
		(1..13)
			.filter(|row| *row != 6)
			.chain([1_200, 1_201, 2_300])
			.collect()
	}

	fn book(&self) -> std::sync::MutexGuard<'_, Book> { self.0.lock().unwrap() }

	/// The ids of the orders, or of the bookings.
	fn ids(&self, is_table: bool) -> SharedTableMockIds {
		let id = |id: &str| SharedTableId::parse(id).unwrap();
		let mock = self.clone();
		let insert = move |label: &str| {
			let mut book = mock.book();
			let tab = &mut book.tabs[usize::from(is_table)];
			let [row, column] = match is_table {
				true => [3, 1],
				false => [1, 0],
			};
			match &mut tab.table {
				Some(table) => {
					table.rows[1] += 1;
					let columns = table.columns;
					tab.shift(row, columns, 1);
				}
				None => tab.cells.insert(row, Vec::new()),
			}
			tab.rows += 1;
			tab.set(row, column, Self::text(label));
		};
		SharedTableMockIds {
			table: id(if is_table {
				Self::BOOKINGS
			} else {
				Self::ORDERS
			}),
			name: if is_table {
				"Bookings"
			} else {
				"Orders, Ann's"
			}
			.into(),
			rows: Self::places().len(),
			label: if is_table { "Guest" } else { "Name" }.into(),
			number: if is_table { "Seats" } else { "Cups" }.into(),
			computed: (!is_table).then(|| "Double".into()),
			choice: is_table.then(|| {
				("State".into(), Self::STATES.map(SmolStr::new).to_vec())
			}),
			day: is_table.then(|| "Day".into()),
			twins: Some(id(Self::TWINS)),
			insert_first: Arc::new(insert),
		}
	}

	fn reply(&self, parts: &RequestParts, body: &str) -> Answered {
		let mut book = self.book();
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let fields = parts.get_param("fields").unwrap_or_default();
		match (*parts.method(), path.as_slice()) {
			(HttpMethod::Get, ["oauth2", "v2", "userinfo"]) => {
				Ok(json!({"id": "1100", "email": Self::ADDRESS}))
			}
			// v4/spreadsheets/get
			(HttpMethod::Get, ["v4", "spreadsheets", Self::ID]) => {
				let ranges = parts
					.get_params("ranges")
					.into_iter()
					.map(ToString::to_string)
					.collect::<Vec<_>>();
				book.show(fields, &ranges)
			}
			// v4/spreadsheets.developerMetadata/get
			(
				HttpMethod::Get,
				["v4", "spreadsheets", Self::ID, "developerMetadata", id],
			) => id
				.parse::<i64>()
				.ok()
				.and_then(|id| book.mark(&id))
				.ok_or_else(SheetsRefusal::not_found),
			// v4/spreadsheets/batchUpdate
			(HttpMethod::Post, ["v4", "spreadsheets", last])
				if *last == format!("{}:batchUpdate", Self::ID) =>
			{
				let asked = serde_json::from_str::<Json>(body)
					.map_err(|_| SheetsRefusal::invalid("Invalid JSON"))?;
				if let Some(change) = book.meanwhile.take() {
					book.apply(&change)?;
				}
				// "If any request is not valid, no requests will be applied"
				let mut changed = book.clone();
				let replies = asked["requests"]
					.as_array()
					.ok_or_else(|| SheetsRefusal::invalid("no requests"))?
					.iter()
					.map(|request| changed.apply(request))
					.collect::<Answered<Vec<_>>>()?;
				*book = changed;
				let mut answer =
					json!({"spreadsheetId": Self::ID, "replies": replies});
				if asked["includeSpreadsheetInResponse"] == true {
					let ranges = asked["responseRanges"]
						.as_array()
						.into_iter()
						.flatten()
						.map(|range| range.as_str().unwrap().to_string())
						.collect::<Vec<_>>();
					answer["updatedSpreadsheet"] =
						book.show(fields, &ranges)?;
				}
				Ok(answer)
			}
			_ => Err(SheetsRefusal::not_found()),
		}
	}
}

impl Book {
	fn mark(&self, id: &i64) -> Option<Json> {
		self.metadata.get(id).map(|(key, value)| {
			json!({
				"metadataId": id, "metadataKey": key, "metadataValue": value,
				"location": {
					"locationType": "SPREADSHEET", "spreadsheet": true,
				},
				"visibility": "PROJECT",
			})
		})
	}

	/// What a mask names, and "only the portions of the spreadsheet that
	/// intersect the requested ranges".
	fn show(&self, fields: &str, ranges: &[String]) -> Answered {
		let ranges = ranges
			.iter()
			.map(|range| self.range(range))
			.collect::<Answered<Vec<_>>>()?;
		let mut shown = json!({});
		if fields.contains("developerMetadata(") && !self.metadata.is_empty() {
			shown["developerMetadata"] =
				self.metadata.keys().map(|id| self.mark(id)).collect();
		}
		if !fields.contains("sheets(") {
			return Ok(shown);
		}
		shown["sheets"] = self
			.tabs
			.iter()
			.enumerate()
			.filter(|(place, _)| {
				ranges.is_empty()
					|| ranges.iter().any(|range| range.0 == *place)
			})
			.map(|(place, tab)| {
				let mut sheet = tab.shape();
				if fields.contains("rowData(") {
					sheet.as_object_mut().unwrap().remove("tables");
					sheet["data"] = ranges
						.iter()
						.filter(|range| range.0 == place)
						.map(|(_, rows, columns)| tab.data(rows, columns))
						.collect();
				}
				sheet
			})
			.collect();
		Ok(shown)
	}

	/// The tab, rows and columns of A1 notation, ie `'Sheet 1'!A5:Z`.
	fn range(&self, range: &str) -> Answered<(usize, [usize; 2], [usize; 2])> {
		let refuse = || {
			SheetsRefusal::invalid(format!("Unable to parse range: {range}"))
		};
		let (title, cells) = range.rsplit_once('!').ok_or_else(refuse)?;
		let title = title
			.strip_prefix('\'')
			.and_then(|title| title.strip_suffix('\''))
			.ok_or_else(refuse)?
			.replace("''", "'");
		let place = self
			.tabs
			.iter()
			.position(|tab| tab.title == title)
			.ok_or_else(refuse)?;
		let (first, last) = cells.split_once(':').ok_or_else(refuse)?;
		let read = |cell: &str| {
			let split = cell
				.find(|letter: char| letter.is_ascii_digit())
				.unwrap_or(cell.len());
			let (letters, digits) = cell.split_at(split);
			let column = letters.bytes().fold(0, |column, letter| {
				column * 26 + usize::from(letter - b'A') + 1
			});
			(column, digits.parse::<usize>().ok())
		};
		let (first_column, Some(first_row)) = read(first) else {
			return Err(refuse());
		};
		let (last_column, last_row) = read(last);
		// "exceeds grid limits" where one starts past the end
		let tab = &self.tabs[place];
		let last_row = last_row.unwrap_or(tab.rows);
		if first_column == 0
			|| last_column < first_column
			|| last_column > tab.columns
			|| first_row > tab.rows
			|| last_row > tab.rows
		{
			return Err(SheetsRefusal::invalid(format!(
				"Range ({range}) exceeds grid limits."
			)));
		}
		Ok((place, [first_row - 1, last_row], [
			first_column - 1,
			last_column,
		]))
	}

	fn tab(&mut self, id: &Json) -> Answered<&mut Tab> {
		self.tabs
			.iter_mut()
			.find(|tab| *id == tab.id)
			.ok_or_else(|| SheetsRefusal::invalid("No grid with that id"))
	}

	/// One of `requests`, and its reply.
	fn apply(&mut self, request: &Json) -> Answered {
		let request = request.as_object().unwrap();
		let (name, asked) = request.iter().next().unwrap();
		let index = |json: &Json| {
			json.as_u64()
				.map(|index| index as usize)
				.ok_or_else(|| SheetsRefusal::invalid("no index"))
		};
		let cells = |row: &Json| {
			row["values"]
				.as_array()
				.into_iter()
				.flatten()
				.map(|cell| cell["userEnteredValue"].clone())
				.collect::<Vec<_>>()
		};
		match name.as_str() {
			"createDeveloperMetadata" => {
				let asked = &asked["developerMetadata"];
				let id = asked["metadataId"].as_i64().unwrap_or_default();
				let [Some(key), Some(value), Some(_)] =
					["metadataKey", "metadataValue", "visibility"]
						.map(|field| asked[field].as_str())
				else {
					return Err(SheetsRefusal::invalid("missing a field"));
				};
				// "Must be positive", "unique", 30,000 characters in all
				let known = self
					.metadata
					.values()
					.map(|(key, value)| key.len() + value.len())
					.sum::<usize>();
				if !(1..=i64::from(i32::MAX)).contains(&id)
					|| self.metadata.contains_key(&id)
					|| known + key.len() + value.len() > 30_000
				{
					return Err(SheetsRefusal::invalid("Invalid metadata"));
				}
				self.metadata
					.insert(id, (key.to_string(), value.to_string()));
				Ok(json!({"createDeveloperMetadata": {
					"developerMetadata": self.mark(&id),
				}}))
			}
			"deleteDeveloperMetadata" => {
				let id = asked["dataFilter"]["developerMetadataLookup"]
					["metadataId"]
					.as_i64()
					.unwrap();
				self.metadata
					.remove(&id)
					.ok_or_else(|| SheetsRefusal::invalid("no metadata"))?;
				Ok(json!({"deleteDeveloperMetadata": {}}))
			}
			"updateCells" => {
				assert_eq!(asked["fields"], "userEnteredValue");
				let start = &asked["start"];
				let tab = self.tab(&start["sheetId"])?;
				let row = index(&start["rowIndex"])?;
				let column = index(&start["columnIndex"])?;
				for (more, cells) in asked["rows"]
					.as_array()
					.unwrap()
					.iter()
					.map(cells)
					.enumerate()
				{
					for (beside, cell) in cells.into_iter().enumerate() {
						tab.set(row + more, column + beside, cell);
					}
				}
				Ok(json!({}))
			}
			// "after the last row with data in a sheet, inserting new rows into
			// the sheet if necessary" (`AppendCellsRequest`), or to a table
			// "the first free row", rows being inserted before any footer
			// where there is none
			// (https://developers.google.com/workspace/sheets/api/guides/tables#append-values)
			"appendCells" => {
				assert_eq!(asked["fields"], "userEnteredValue");
				let is_table = asked["tableId"].is_string();
				let tab = self.tab(&asked["sheetId"])?;
				let added = asked["rows"].as_array().unwrap().iter().map(cells);
				match tab.table.as_ref().map(|table| table.columns) {
					Some(columns) if is_table => {
						for cells in added {
							let row = tab.free_row();
							for (beside, cell) in cells.into_iter().enumerate()
							{
								tab.set(row, columns[0] + beside, cell);
							}
						}
					}
					_ => {
						let mut row = (0..tab.rows)
							.rev()
							.find(|row| {
								(0..tab.columns).any(|column| {
									!tab.get(*row, column).is_null()
								})
							})
							.map_or(0, |row| row + 1);
						for cells in added {
							if row >= tab.rows {
								tab.rows += 1;
							}
							for (beside, cell) in cells.into_iter().enumerate()
							{
								tab.set(row, beside, cell);
							}
							row += 1;
						}
					}
				}
				Ok(json!({}))
			}
			// a table grows by what is inserted within it
			// (https://developers.google.com/workspace/sheets/api/guides/tables#modify-table-size)
			"insertRange" => {
				assert_eq!(asked["shiftDimension"], "ROWS");
				let range = &asked["range"];
				let rows = [
					index(&range["startRowIndex"])?,
					index(&range["endRowIndex"])?,
				];
				let columns = [
					index(&range["startColumnIndex"])?,
					index(&range["endColumnIndex"])?,
				];
				let tab = self.tab(&range["sheetId"])?;
				for _ in rows[0]..rows[1] {
					tab.shift(rows[0], columns, 1);
					tab.rows += 1;
					if let Some(table) = &mut tab.table
						&& rows[0] > table.rows[0]
						&& rows[0] < table.rows[1]
					{
						table.rows[1] += 1;
					}
				}
				Ok(json!({}))
			}
			"deleteDimension" => {
				let range = &asked["range"];
				assert_eq!(range["dimension"], "ROWS");
				let row = index(&range["startIndex"])?;
				assert_eq!(range["endIndex"], row + 1);
				let tab = self.tab(&range["sheetId"])?;
				if row >= tab.rows {
					return Err(SheetsRefusal::invalid("no such row"));
				}
				tab.rows -= 1;
				if row < tab.cells.len() {
					tab.cells.remove(row);
				}
				Ok(json!({}))
			}
			"deleteRange" => {
				assert_eq!(asked["shiftDimension"], "ROWS");
				let range = &asked["range"];
				let row = index(&range["startRowIndex"])?;
				assert_eq!(range["endRowIndex"], row + 1);
				let columns = [
					index(&range["startColumnIndex"])?,
					index(&range["endColumnIndex"])?,
				];
				let tab = self.tab(&range["sheetId"])?;
				tab.shift(row, columns, -1);
				if let Some(table) = &mut tab.table {
					table.rows[1] -= 1;
				}
				Ok(json!({}))
			}
			name => {
				Err(SheetsRefusal::invalid(format!("Unknown name \"{name}\"")))
			}
		}
	}
}

impl Tab {
	fn get(&self, row: usize, column: usize) -> &Json {
		static NONE: Json = Json::Null;
		self.cells
			.get(row)
			.and_then(|row| row.get(column))
			.unwrap_or(&NONE)
	}

	fn set(&mut self, row: usize, column: usize, value: Json) {
		if self.cells.len() <= row {
			self.cells.resize(row + 1, Vec::new());
		}
		let cells = &mut self.cells[row];
		if cells.len() <= column {
			cells.resize(column + 1, Json::Null);
		}
		cells[column] = value;
	}

	/// Insert a row of blank cells at `row`, or take one away, leaving what is
	/// beside `columns`.
	fn shift(&mut self, row: usize, columns: [usize; 2], by: isize) {
		let last = self.cells.len();
		let moved = (row..=last)
			.map(|row| {
				(columns[0]..columns[1])
					.map(|column| self.get(row, column).clone())
					.collect::<Vec<_>>()
			})
			.collect::<Vec<_>>();
		let moved = match by {
			1 => [vec![Json::Null; columns[1] - columns[0]]]
				.into_iter()
				.chain(moved)
				.collect(),
			_ => moved[1..].to_vec(),
		};
		for (more, cells) in moved.into_iter().enumerate() {
			for (beside, cell) in cells.into_iter().enumerate() {
				self.set(row + more, columns[0] + beside, cell);
			}
		}
	}

	/// The first empty row of its table's body, an unticked box and no stars
	/// being what a new row holds, or one inserted before any footer.
	fn free_row(&mut self) -> usize {
		let table = self.table.clone().unwrap();
		let end = table.rows[1] - usize::from(table.has_footer);
		let is_empty = |value: &Json| {
			value.is_null()
				|| value["boolValue"] == false
				|| value["numberValue"] == 0.0
		};
		let free = (table.rows[0] + 1..end).find(|row| {
			(table.columns[0]..table.columns[1])
				.all(|column| is_empty(self.get(*row, column)))
		});
		free.unwrap_or_else(|| {
			self.shift(end, table.columns, 1);
			self.rows += 1;
			if let Some(table) = &mut self.table {
				table.rows[1] += 1;
			}
			end
		})
	}

	/// `Sheet`, a zero, an empty text and a false being left out as Google
	/// leaves out a default.
	fn shape(&self) -> Json {
		let mut properties = json!({"title": self.title});
		if self.id != 0 {
			properties["sheetId"] = self.id.into();
		}
		properties["sheetType"] = self.kind.into();
		if self.kind == "GRID" {
			properties["gridProperties"] =
				json!({"rowCount": self.rows, "columnCount": self.columns});
		}
		let mut shape = json!({"properties": properties});
		if let Some(table) = &self.table {
			let columns = table
				.names
				.iter()
				.enumerate()
				.map(|(place, (name, kind))| {
					let mut column =
						json!({"columnName": name, "columnType": kind});
					if place != 0 {
						column["columnIndex"] = place.into();
					}
					if *kind == "DROPDOWN" {
						let values = GoogleSheetsMock::STATES
							.map(|state| json!({"userEnteredValue": state}));
						column["dataValidationRule"] = json!({"condition": {
							"type": "ONE_OF_LIST", "values": values,
						}});
					}
					column
				})
				.collect::<Vec<_>>();
			shape["tables"] = json!([{
				"tableId": "1234567890",
				"name": "Bookings",
				"range": {
					"sheetId": self.id,
					"startRowIndex": table.rows[0],
					"endRowIndex": table.rows[1],
					"startColumnIndex": table.columns[0],
					"endColumnIndex": table.columns[1],
				},
				"rowsProperties": {},
				"columnProperties": columns,
			}]);
			if table.has_footer {
				shape["tables"][0]["rowsProperties"]["footerColorStyle"] =
					json!({"themeColor": "ACCENT1"});
			}
		}
		shape
	}

	/// `GridData`, blank rows and cells at its end left out.
	fn data(&self, rows: &[usize; 2], columns: &[usize; 2]) -> Json {
		let mut row_data = (rows[0]..rows[1].min(self.cells.len()))
			.map(|row| {
				let mut cells = (columns[0]..columns[1])
					.map(|column| self.cell(row, column))
					.collect::<Vec<_>>();
				while cells.last().is_some_and(|cell| *cell == json!({})) {
					cells.pop();
				}
				match cells.is_empty() {
					true => json!({}),
					false => json!({"values": cells}),
				}
			})
			.collect::<Vec<_>>();
		while row_data.last().is_some_and(|row| *row == json!({})) {
			row_data.pop();
		}
		let mut data = json!({"rowData": row_data});
		if rows[0] != 0 {
			data["startRow"] = rows[0].into();
		}
		if columns[0] != 0 {
			data["startColumn"] = columns[0].into();
		}
		data
	}

	/// `CellData`, the one formula there is being twice the cell before it.
	fn cell(&self, row: usize, column: usize) -> Json {
		let entered = self.get(row, column);
		if entered.is_null() {
			return json!({});
		}
		let (entered, effective) = match entered["formulaValue"].as_str() {
			Some(_) => {
				let before = self.get(row, column - 1)["numberValue"]
					.as_f64()
					.unwrap_or_default();
				(
					json!({"formulaValue": format!("=2*B{}", row + 1)}),
					GoogleSheetsMock::number(before * 2.0),
				)
			}
			None => (entered.clone(), entered.clone()),
		};
		let formatted = effective
			.as_object()
			.unwrap()
			.values()
			.next()
			.map(|value| match value {
				Json::String(text) => text.clone(),
				value => value.to_string().to_uppercase(),
			})
			.unwrap();
		json!({
			"userEnteredValue": entered,
			"effectiveValue": effective,
			"formattedValue": formatted,
		})
	}
}

impl VendorMock for GoogleSheetsMock {
	fn install(&self, app: &mut App) { app.add_plugins(GooglePlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				let request = Request::from_parts(parts, body);
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			let body = body.into_bytes().await?;
			let body = core::str::from_utf8(&body)?;
			match this.reply(&parts, body) {
				Ok(reply) => Response::with_json(&reply),
				Err(refusal) => refusal.respond(&refusal.body()).xok(),
			}
		})
	}

	/// By <https://developers.google.com/workspace/sheets/api/limits> and
	/// <https://developers.google.com/workspace/sheets/api/troubleshoot-api-errors>,
	/// neither naming a time to wait, so `retry-after` stands in for one. A
	/// refused scope is as
	/// <https://github.com/googleapis/googleapis/blob/master/google/api/error_reason.proto>
	/// has it.
	fn refuse(
		&self,
		_request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = |code: u16, status: &'static str, message: &str| {
			SheetsRefusal(code, status, message.to_string())
		};
		let refused = match refusal {
			MockRefusal::LapsedToken => refused(
				401,
				"UNAUTHENTICATED",
				"Request had invalid authentication credentials.",
			),
			MockRefusal::RefusedScope => refused(
				403,
				"PERMISSION_DENIED",
				"Request had insufficient authentication scopes.",
			),
			MockRefusal::Forbidden => refused(
				403,
				"PERMISSION_DENIED",
				"The caller does not have permission",
			),
			MockRefusal::Throttled { .. } => refused(
				429,
				"RESOURCE_EXHAUSTED",
				"Quota exceeded for quota metric 'Read requests'",
			),
			MockRefusal::NotFound => SheetsRefusal::not_found(),
			MockRefusal::Unavailable => refused(
				503,
				"UNAVAILABLE",
				"The service is currently unavailable.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		};
		let mut body = refused.body();
		if refusal == MockRefusal::RefusedScope {
			body["error"]["details"] = json!([{
				"@type": "type.googleapis.com/google.rpc.ErrorInfo",
				"reason": "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
				"domain": "googleapis.com",
			}]);
		}
		let response = refused.respond(&body);
		match refusal {
			MockRefusal::Throttled { wait } => response.with_header(
				"retry-after",
				&wait.as_secs_f64().ceil().to_string(),
			),
			_ => response,
		}
		.xsome()
	}

	/// It has no feed.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the tables of the spreadsheet and their account.
async fn with_tables<Fut>(
	mock: &GoogleSheetsMock,
	test: impl 'static + FnOnce(MockScene, SharedTables) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let scene = format!(
		r#"
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com" secret="OFFICE_GOOGLE"/>
<Router>
	<GoogleSheets account=$entity:office spreadsheet="{}"/>
</Router>
"#,
		GoogleSheetsMock::ID
	);
	MockTransport::new(mock.clone())
		.run(&scene, async move |scene| {
			let tables = scene.handle::<SharedTables>().await?;
			test(scene, tables).await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 60_000)]
async fn a_tab_conforms() {
	let mock = GoogleSheetsMock::new();
	let ids = mock.ids(false);
	with_tables(&mock, |scene, tables| {
		SharedTables::run(tables, scene.mock, ids)
	})
	.await;
}

#[beet::test(timeout_ms = 60_000)]
async fn a_table_conforms() {
	let mock = GoogleSheetsMock::new();
	let ids = mock.ids(true);
	with_tables(&mock, |scene, tables| {
		SharedTables::run(tables, scene.mock, ids)
	})
	.await;
	// what is beside it stood still, and its footer is there
	let book = mock.book();
	let tab = &book.tabs[1];
	for (number, row) in GoogleSheetsMock::places().into_iter().enumerate() {
		tab.get(row + 2, 0)
			.clone()
			.xpect_eq(GoogleSheetsMock::text(format!("beside {number}")));
	}
	let footer = tab.table.as_ref().unwrap().rows[1] - 1;
	tab.get(footer, 1)
		.clone()
		.xpect_eq(GoogleSheetsMock::text("The footer"));
}

/// A day, a time and what a person is shown.
#[beet::test]
async fn reads_a_tables_types() {
	with_tables(&GoogleSheetsMock::new(), |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		let mut rows = tables.rows(table, None).await?.items;
		let row = rows.remove(1);
		for (column, value) in [
			("Guest", Value::Str("Guest 1".into())),
			("Seats", Value::Float(2.5)),
			("Shown", Value::Bool(false)),
			("State", "Asked".into()),
			("Day", "2027-03-02".into()),
			("Arrives", "2027-03-01T09:00:00".into()),
			("Potter", "Robin Reed".into()),
			("Stars", Value::Int(4)),
		] {
			row.cells.get(column)?.clone().xpect_eq(value);
		}
		// a tab of its own around the table is none, nor is a chart
		tables
			.tables()
			.await?
			.into_iter()
			.map(|table| table.name)
			.collect::<Vec<_>>()
			.xpect_eq(vec!["Orders, Ann's", "Bookings", "Twins"]);
		OK
	})
	.await;
}

/// The marks of old writes are taken away, and no other app's.
#[beet::test]
async fn forgets_old_writes() {
	let mock = GoogleSheetsMock::new();
	mock.book().metadata.extend((100..500).map(|id| {
		(
			id,
			(
				"beet-write".to_string(),
				format!("{id}-1-000000000000000{}", id % 10),
			),
		)
	}));
	let seen = mock.clone();
	with_tables(&mock, |_, tables| async move {
		// one of the ten that tidy
		let token = (0..)
			.map(|number| CallToken::new(format!("order-{number}")))
			.find(|token| {
				(token.vendor_key().as_u128() & 0x7fff_ffff) % 10 == 0
			})
			.unwrap();
		let row = Map::new([("Name", "Wren")]);
		let table = tables.table("Orders, Ann's").await?.id;
		tables.append(table, vec![row], token).await?;
		let book = seen.book();
		book.metadata.len().xpect_eq(151);
		book.metadata.contains_key(&5).xpect_true();
		book.metadata.contains_key(&499).xpect_true();
		book.metadata.contains_key(&100).xpect_false();
		OK
	})
	.await;
}

/// A row a person adds as another is appended stands beside it, and is not
/// answered for it.
#[beet::test]
async fn tells_its_row_from_anothers() {
	let mock = GoogleSheetsMock::new();
	let cell = json!({"userEnteredValue": GoogleSheetsMock::text("Ash")});
	mock.book().meanwhile = Some(json!({"appendCells": {
		"sheetId": 0,
		"fields": "userEnteredValue",
		"rows": [{"values": [cell]}],
	}}));
	with_tables(&mock, |_, tables| async move {
		let table = tables.table("Orders, Ann's").await?.id;
		let row = Map::new([("Name", "Wren")]);
		let added = tables
			.append(table.clone(), vec![row], CallToken::mint())
			.await?;
		added.len().xpect_eq(1);
		added[0].cells.get("Name")?.clone().xpect_eq("Wren".into());
		for name in ["Ash", "Wren"] {
			tables
				.find(table.clone(), "Name".into(), name.into())
				.await?
				.len()
				.xpect_eq(1);
		}
		OK
	})
	.await;
}

/// A table's empty rows are where Google adds to it, so rows for its end are
/// inserted there.
#[beet::test]
async fn appends_below_a_tables_empty_rows() {
	let mock = GoogleSheetsMock::new();
	let seen = mock.clone();
	with_tables(&mock, |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		let row = Map::new([("Guest", "Wren")]);
		tables.append(table, vec![row], CallToken::mint()).await?;
		let book = seen.book();
		let tab = &book.tabs[1];
		tab.get(8, 1).is_null().xpect_true();
		tab.get(2_303, 1)
			.clone()
			.xpect_eq(GoogleSheetsMock::text("Wren"));
		OK
	})
	.await;
}

/// A table with no footer that is full to its last row cannot be inserted past,
/// so its empty rows are filled, and the rows answered from where they stand.
#[beet::test]
async fn answers_rows_that_filled_empty_ones() {
	let mock = GoogleSheetsMock::new();
	if let Some(table) = &mut mock.book().tabs[1].table {
		table.rows[1] = 2_303;
		table.has_footer = false;
	}
	with_tables(&mock, |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		let rows = ["Wren", "Teal"]
			.map(|name| Map::new([("Guest", name)]))
			.to_vec();
		let added = tables.append(table, rows, CallToken::mint()).await?;
		added.len().xpect_eq(2);
		added[0].cells.get("Guest")?.clone().xpect_eq("Wren".into());
		added[1].cells.get("Guest")?.clone().xpect_eq("Teal".into());
		OK
	})
	.await;
}
