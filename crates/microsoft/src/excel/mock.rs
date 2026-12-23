//! [`ExcelMock`], a workbook as Graph's documentation has it, and the suite run
//! over it.
//!
//! Each reply cites its page under <https://learn.microsoft.com/en-us/graph/>.
//! What no page says is marked `assumed`.
use super::workbook::*;
use crate::graph::*;
use crate::graph_mock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

/// A pottery's workbook: a sheet of orders, one with a table of bookings, one
/// whose columns share a name and one that is empty.
#[derive(Clone)]
struct ExcelMock {
	state: Arc<Mutex<BookState>>,
	/// Whether it is in the library of a SharePoint site, else in a person's own
	/// drive.
	is_site: bool,
}

#[derive(Default)]
struct BookState {
	sheets: Vec<MockSheet>,
	/// The one session there is, and how many were made.
	session: Option<String>,
	made: usize,
	/// The name of the workbook, which a person may change.
	name: String,
	/// Whether the next write meets a `502`.
	is_gateway_down: bool,
}

#[derive(Default)]
struct MockSheet {
	id: &'static str,
	name: &'static str,
	/// What was typed, by row and column.
	cells: BTreeMap<(usize, usize), Typed>,
	table: Option<MockTable>,
}

/// What a cell was given, as Excel took it.
#[derive(Clone, PartialEq, Debug)]
enum Typed {
	Value(Json),
	/// With its `=`.
	Formula(String),
}

struct MockTable {
	id: &'static str,
	name: &'static str,
	/// Its header the first.
	rows: Range<usize>,
	columns: Range<usize>,
	/// Which it fills in each new row by itself.
	calculated: usize,
}

/// The codes of `workbook-error-codes`, and the detailed one within.
struct ExcelRefusal {
	status: u16,
	code: &'static str,
	detail: &'static str,
	message: &'static str,
}

const MISSING: ExcelRefusal = ExcelRefusal {
	status: 404,
	code: "notFound",
	detail: "notFoundUncategorized",
	message: "The resource couldn't be found.",
};
const INVALID: ExcelRefusal = ExcelRefusal {
	status: 400,
	code: "badRequest",
	detail: "badRequestUncategorized",
	message: "The request is malformed or incorrect.",
};
/// `assumed`: the status, and what is beneath the detail.
const LAPSED: ExcelRefusal = ExcelRefusal {
	status: 404,
	code: "notFound",
	detail: "invalidSessionReCreatable",
	message: "The session specified in the request does not exist.",
};

/// `workbook-error-codes`, the detail `assumed` to be one that
/// `workbook-error-handling` gives no instructions for.
const BAD_GATEWAY: ExcelRefusal = ExcelRefusal {
	status: 502,
	code: "badGateway",
	detail: "badGatewayUncategorized",
	message: "The server encountered a temporary error and couldn't complete \
		your request.",
};

type Answered = Result<(u16, Json), ExcelRefusal>;

impl ExcelRefusal {
	/// By `workbook-error-handling`, "Types of error responses".
	fn respond(&self) -> Response {
		Response::with_json(&json!({"error": {
			"code": self.code,
			"message": self.message,
			"innerError": {
				"code": self.detail,
				"message": self.message,
				"innerError": {"code": "diagnosticsAlone"},
			},
		}}))
		.unwrap()
		.with_status(StatusCode::new(self.status))
	}
}

impl MockSheet {
	fn set(&mut self, row: usize, column: usize, value: impl Into<Json>) {
		self.cells.insert((row, column), Typed::Value(value.into()));
	}

	/// What is made of a value written, `null` ignored and empty text clearing
	/// (`resources/excel`, "Work with nulls").
	///
	/// `assumed`: that a value is read as one a person types, an apostrophe
	/// before it keeping it text and no part of it.
	fn write(&mut self, row: usize, column: usize, value: &Json) {
		let Some(text) = value.as_str() else {
			if !value.is_null() {
				self.set(row, column, value.clone());
			}
			return;
		};
		if text.is_empty() {
			self.cells.remove(&(row, column));
			return;
		}
		if let Some(text) = text.strip_prefix('\'') {
			return self.set(row, column, text);
		}
		if text.starts_with(['=', '+', '-', '@'])
			&& text.parse::<f64>().is_err()
		{
			let typed = Typed::Formula(format!("={}", text.trim_matches('=')));
			self.cells.insert((row, column), typed);
			return;
		}
		let is_day = text.len() == 10 && text.split('-').count() == 3;
		let typed = match text.trim().to_uppercase().as_str() {
			"TRUE" => true.into(),
			"FALSE" => false.into(),
			_ if is_day => 46_389.0.into(),
			other => match other.parse::<f64>() {
				Ok(number) => number.into(),
				Err(_) => Json::from(text),
			},
		};
		self.set(row, column, typed);
	}

	/// What a cell comes to: the one formula there is doubles the cell to its
	/// left.
	fn value(&self, row: usize, column: usize) -> Json {
		match self.cells.get(&(row, column)) {
			None => "".into(),
			Some(Typed::Value(value)) => value.clone(),
			Some(Typed::Formula(formula)) if formula.ends_with("*2") => {
				let left = self.value(row, column - 1);
				(left.as_f64().unwrap_or_default() * 2.0).into()
			}
			Some(Typed::Formula(_)) => "#NAME?".into(),
		}
	}

	fn formula(&self, row: usize, column: usize) -> Json {
		match self.cells.get(&(row, column)) {
			Some(Typed::Formula(formula)) => formula.as_str().into(),
			_ => self.value(row, column),
		}
	}

	/// `resources/workbookrange`, a whole number told without its point.
	fn range(&self, range: &CellRange) -> Json {
		let tidy = |value: Json| match value.as_f64() {
			Some(number) if number.fract() == 0.0 => Json::from(number as i64),
			_ => value,
		};
		let grid = |cell: &dyn Fn(usize, usize) -> Json| {
			(range.start_row..range.end_row.unwrap())
				.map(|row| {
					range
						.columns
						.clone()
						.map(|column| cell(row, column))
						.collect::<Json>()
				})
				.collect::<Json>()
		};
		json!({
			"address": self.address(range),
			"values": grid(&|row, column| tidy(self.value(row, column))),
			"formulas": grid(&|row, column| tidy(self.formula(row, column))),
			"text": grid(&|row, column| {
				match tidy(self.value(row, column)) {
					Json::String(text) => text,
					value => value.to_string().to_uppercase(),
				}
				.into()
			}),
		})
	}

	fn address(&self, range: &CellRange) -> String {
		// assumed: in quotes where a formula has it so
		match self.name.chars().all(char::is_alphanumeric) {
			true => format!("{}!{range}", self.name),
			false => format!("'{}'!{range}", self.name.replace('\'', "''")),
		}
	}

	/// `api/worksheet-usedrange`, "If the worksheet is blank, this function
	/// returns the top left cell".
	fn used(&self) -> CellRange {
		let ends = |mut places: Vec<usize>| {
			places.sort();
			match (places.first(), places.last()) {
				(Some(first), Some(last)) => *first..last + 1,
				_ => 0..1,
			}
		};
		CellRange::new(
			ends(self.cells.keys().map(|cell| cell.0).collect()),
			ends(self.cells.keys().map(|cell| cell.1).collect()),
		)
	}

	/// Move the cells of `columns` from `row` on one row down, or up over it.
	fn shift(&mut self, row: usize, columns: Range<usize>, is_down: bool) {
		self.cells = std::mem::take(&mut self.cells)
			.into_iter()
			.filter(|((at_row, column), _)| {
				is_down || *at_row != row || !columns.contains(column)
			})
			.map(|((at_row, column), typed)| {
				let is_moved = columns.contains(&column) && at_row >= row;
				let at_row = match (is_moved, is_down) {
					(false, _) => at_row,
					(true, true) => at_row + 1,
					(true, false) => at_row - 1,
				};
				((at_row, column), typed)
			})
			.collect();
	}
}

impl BookState {
	/// The most on a page, `assumed` to be so few that each is followed.
	const PAGE: usize = 2;

	fn sheet(&mut self, key: &str) -> Result<&mut MockSheet, ExcelRefusal> {
		self.sheets
			.iter_mut()
			.find(|sheet| sheet.id == key || sheet.name == key)
			.ok_or(MISSING)
	}

	fn with_table(&mut self, id: &str) -> Result<&mut MockSheet, ExcelRefusal> {
		self.sheets
			.iter_mut()
			.find(|sheet| {
				sheet
					.table
					.as_ref()
					.is_some_and(|table| table.id == id || table.name == id)
			})
			.ok_or(MISSING)
	}

	fn page(parts: &RequestParts, mut items: Vec<Json>) -> (u16, Json) {
		let skip = parts
			.get_param("$skip")
			.map_or(0, |skip| skip.parse::<usize>().unwrap());
		let mut items = items.split_off(skip.min(items.len()));
		let mut page = json!({});
		if items.len() > Self::PAGE {
			items.truncate(Self::PAGE);
			let skip = (skip + Self::PAGE).to_string();
			page["@odata.nextLink"] = parts
				.url()
				.clone()
				.set_param("$skip", skip)
				.to_string()
				.into();
		}
		page["value"] = items.into();
		(200, page)
	}

	/// A request under `workbook`.
	fn answer(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Answered {
		use HttpMethod::*;
		let method = *parts.method();
		let body = match body.is_empty() {
			true => Json::Null,
			false => serde_json::from_slice(body).map_err(|_| INVALID)?,
		};
		// 1. api/workbook-createsession
		if (method, path) == (Post, ["createSession"].as_slice()) {
			assert_eq!(body, json!({ "persistChanges": true }));
			self.made += 1;
			let id = format!("cluster=PUS7&session=15.SN{}", self.made);
			self.session = Some(id.clone());
			return Ok((201, json!({ "id": id, "persistChanges": true })));
		}
		// 2. excel-manage-sessions
		let session = parts.headers.first_raw("workbook-session-id");
		assert!(session.is_some(), "asked under no session");
		if session.map(str::to_string) != self.session {
			return Err(LAPSED);
		}
		if method != Get && std::mem::take(&mut self.is_gateway_down) {
			return Err(BAD_GATEWAY);
		}
		// 3. the rest
		match (method, path) {
			// api/worksheet-list
			(Get, ["worksheets"]) => {
				let sheets = self
					.sheets
					.iter()
					.enumerate()
					.map(|(place, sheet)| {
						json!({
							"id": sheet.id,
							"name": sheet.name,
							"position": place,
							"visibility": "Visible",
						})
					})
					.collect();
				Ok(Self::page(parts, sheets))
			}
			(Get, ["worksheets", id]) => {
				let sheet = self.sheet(id)?;
				Ok((200, json!({"id": sheet.id, "name": sheet.name})))
			}
			// api/table-list
			(Get, ["worksheets", id, "tables"]) => {
				let tables = self
					.sheet(id)?
					.table
					.iter()
					.map(|table| json!({"id": table.id, "name": table.name}))
					.collect();
				Ok(Self::page(parts, tables))
			}
			// api/worksheet-usedrange
			(Get, ["worksheets", id, "usedRange(valuesOnly=true)"]) => {
				let sheet = self.sheet(id)?;
				Ok((200, json!({"address": sheet.address(&sheet.used())})))
			}
			// api/worksheet-range, api/range-update
			(Get | Patch, ["worksheets", id, range]) => {
				let range = Self::cells(range)?;
				let sheet = self.sheet(id)?;
				if method == Patch {
					Self::fill(sheet, &range, &body)?;
				}
				Ok((200, sheet.range(&range)))
			}
			// api/table-get
			(Get, ["tables", id]) => {
				let table = self.with_table(id)?.table.as_ref().unwrap();
				Ok((200, json!({"id": table.id, "name": table.name})))
			}
			// api/tablecolumn-list
			(Get, ["tables", id, "columns"]) => {
				let sheet = self.with_table(id)?;
				let table = sheet.table.as_ref().unwrap();
				let columns = table
					.columns
					.clone()
					.enumerate()
					.map(|(index, column)| {
						json!({
							"id": (index + 1).to_string(),
							"name": sheet.value(table.rows.start, column),
							"index": index,
						})
					})
					.collect();
				Ok(Self::page(parts, columns))
			}
			// api/table-databodyrange
			(Get, ["tables", id, "dataBodyRange"]) => {
				let sheet = self.with_table(id)?;
				let table = sheet.table.as_ref().unwrap();
				let range = CellRange::new(
					table.rows.start + 1..table.rows.end,
					table.columns.clone(),
				);
				Ok((200, json!({"address": sheet.address(&range)})))
			}
			// api/table-post-rows, "at the end" where no index is given
			(Post, ["tables", id, "rows"]) => {
				let sheet = self.with_table(id)?;
				let table = sheet.table.as_mut().unwrap();
				let count = body["values"].as_array().ok_or(INVALID)?.len();
				let first = table.rows.end;
				let index = first - table.rows.start - 1;
				table.rows.end += count;
				let columns = table.columns.clone();
				let calculated = table.calculated;
				for row in first..first + count {
					// what stands beneath the table is moved down
					sheet.shift(row, columns.clone(), true);
					let formula = Typed::Formula("=[@Seats]*2".into());
					sheet.cells.insert((row, calculated), formula);
				}
				let range = CellRange::new(first..first + count, columns);
				Self::fill(sheet, &range, &body)?;
				Ok((
					201,
					json!({
						"index": index,
						"values": sheet.range(&range)["values"],
					}),
				))
			}
			// api/tablerow-delete
			(Delete, ["tables", id, "rows", index]) => {
				let index = index.parse::<usize>().map_err(|_| INVALID)?;
				let sheet = self.with_table(id)?;
				let table = sheet.table.as_mut().unwrap();
				let row = table.rows.start + 1 + index;
				if row >= table.rows.end {
					return Err(MISSING);
				}
				table.rows.end -= 1;
				let columns = table.columns.clone();
				sheet.shift(row, columns, false);
				Ok((200, Json::Null))
			}
			_ => Err(MISSING),
		}
	}

	fn cells(range: &str) -> Result<CellRange, ExcelRefusal> {
		range
			.strip_prefix("range(address='")
			.and_then(|range| range.strip_suffix("')"))
			.and_then(|range| CellRange::parse(range).ok())
			.filter(|range| range.end_row.is_some())
			.ok_or(INVALID)
	}

	/// The values of `body`, which are to be of the shape of `range`
	/// (`resources/excel`, "Update a range").
	fn fill(
		sheet: &mut MockSheet,
		range: &CellRange,
		body: &Json,
	) -> Result<(), ExcelRefusal> {
		let rows = body["values"].as_array().ok_or(INVALID)?;
		if rows.len() != range.end_row.unwrap() - range.start_row {
			return Err(INVALID);
		}
		for (row, cells) in (range.start_row..).zip(rows) {
			let cells = cells.as_array().ok_or(INVALID)?;
			if cells.len() != range.columns.len() {
				return Err(INVALID);
			}
			for (column, cell) in range.columns.clone().zip(cells) {
				sheet.write(row, column, cell);
			}
		}
		Ok(())
	}
}

impl ExcelMock {
	const ADDRESS: &'static str = "https://contoso.sharepoint.com/sites/garden";
	/// By the example of `api/site-getbypath`.
	const SITE: &'static str = "contoso.sharepoint.com,2C712604-1370-44E7-A1F5-426573FDA80A,2D2244C3-251A-49EA-93A8-39E1C3A060FE";
	const DRIVE: &'static str = "b!t18F8ybsHUq1z3LTz8xvZqP8zaSWjkFNhsME";
	/// By the example of `api/table-post-rows`.
	const FILE: &'static str = "01CCETFLK7GVZTZHSQNRD2AEI5XWTCU6FJ";
	const ORDERS: &'static str = "{00000000-0001-0000-0000-000000000000}";
	const BOOKINGS: &'static str = "{7C2E5F0A-91D4-4B7E-8A53-0C1D2E3F4A5B}";
	const TWINS: &'static str = "{00000000-0001-0000-0200-000000000000}";
	/// Rows enough that they are read in three pages.
	const ROWS: usize = 1_100;

	/// The rows that are not blank, counted from beneath a header.
	fn places() -> Vec<usize> {
		(0..Self::ROWS).filter(|place| place % 90 != 7).collect()
	}

	fn new(is_site: bool) -> Self {
		// 1. orders, blank rows among them and a cell under no name
		let mut orders = MockSheet {
			id: Self::ORDERS,
			name: "Orders, Ann's",
			..default()
		};
		for (column, name) in [(0, "Name"), (1, "Cups"), (2, "Double")] {
			orders.set(0, column, name);
		}
		orders.set(0, 4, "Note");
		for (number, place) in Self::places().into_iter().enumerate() {
			let row = place + 1;
			orders.set(row, 0, format!("Order {number}"));
			orders.set(row, 1, number as f64 + 1.0);
			let formula = Typed::Formula(format!("=B{}*2", row + 1));
			orders.cells.insert((row, 2), formula);
			orders.set(row, 3, "under no name");
			if number % 2 == 0 {
				orders.set(row, 4, "Blue");
			}
		}
		// 2. bookings, beneath a title, beside a note and above another
		let mut bookings = MockSheet {
			id: "{00000000-0001-0000-0100-000000000000}",
			name: "Board",
			table: Some(MockTable {
				id: Self::BOOKINGS,
				name: "Bookings",
				rows: 2..3 + Self::ROWS,
				columns: 1..5,
				calculated: 3,
			}),
			..default()
		};
		bookings.set(0, 1, "What is booked");
		for (column, name) in
			[(1, "Guest"), (2, "Seats"), (3, "Double"), (4, "Shown")]
		{
			bookings.set(2, column, name);
		}
		for (number, place) in Self::places().into_iter().enumerate() {
			let row = place + 3;
			bookings.set(row, 0, format!("beside {number}"));
			bookings.set(row, 1, format!("Guest {number}"));
			bookings.set(row, 2, number as f64 + 1.5);
			let formula = Typed::Formula("=[@Seats]*2".into());
			bookings.cells.insert((row, 3), formula);
			bookings.set(row, 4, number % 2 == 0);
		}
		bookings.set(4 + Self::ROWS, 1, "The footer");
		// 3. two columns of one name, and nothing at all
		let mut twins = MockSheet {
			id: Self::TWINS,
			name: "Twins",
			..default()
		};
		for (column, name) in [(0, "Name"), (1, "Name")] {
			twins.set(3, column, name);
		}
		let empty = MockSheet {
			id: "{00000000-0001-0000-0300-000000000000}",
			name: "Empty",
			..default()
		};
		Self {
			state: Arc::new(Mutex::new(BookState {
				sheets: vec![orders, bookings, twins, empty],
				name: "Orders 2027.xlsx".into(),
				..default()
			})),
			is_site,
		}
	}

	fn state(&self) -> std::sync::MutexGuard<'_, BookState> {
		self.state.lock().unwrap()
	}

	/// The ids of the orders, or of the bookings.
	fn ids(&self, is_table: bool) -> SharedTableMockIds {
		let id = |id: String| SharedTableId::parse(&id).unwrap();
		let mock = self.clone();
		let insert = move |label: &str| {
			let mut state = mock.state();
			let sheet = &mut state.sheets[usize::from(is_table)];
			let (row, column, columns) = match &mut sheet.table {
				Some(table) => {
					table.rows.end += 1;
					(table.rows.start + 1, 1, table.columns.clone())
				}
				None => (1, 0, 0..usize::MAX),
			};
			sheet.shift(row, columns, true);
			sheet.set(row, column, label);
		};
		SharedTableMockIds {
			table: id(match is_table {
				true => format!("table-{}", Self::BOOKINGS),
				false => format!("sheet-{}", Self::ORDERS),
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
			computed: Some("Double".into()),
			choice: None,
			day: None,
			twins: Some(id(format!("sheet-{}", Self::TWINS))),
			insert_first: Arc::new(insert),
		}
	}

	fn reply(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<(u16, Json), Response> {
		let missing = || GraphRefusal::NOT_FOUND.respond();
		let path = parts.url().path().clone();
		let path = path.iter().map(SmolStr::as_str).collect::<Vec<_>>();
		let ["v1.0", path @ ..] = path.as_slice() else {
			return Err(missing());
		};
		let is_get = *parts.method() == HttpMethod::Get;
		let path = match path {
			["me"] if is_get => {
				let person =
					json!({"id": "1", "userPrincipalName": "ann@example.com"});
				return Ok((200, person));
			}
			// api/site-getbypath
			["sites", "contoso.sharepoint.com:", "sites", "garden"]
				if is_get && self.is_site =>
			{
				return Ok((200, json!({ "id": Self::SITE })));
			}
			["sites", Self::SITE, "drive"] if is_get && self.is_site => {
				return Ok((200, json!({ "id": Self::DRIVE })));
			}
			["drives", Self::DRIVE, rest @ ..] if self.is_site => rest,
			["me", "drive", rest @ ..] if !self.is_site => rest,
			_ => return Err(missing()),
		};
		let mut state = self.state();
		match path {
			// onedrive-addressing-driveitems
			["root:", "Shop", name] if is_get && *name == state.name => {
				Ok((200, json!({ "id": Self::FILE })))
			}
			["items", Self::FILE, "workbook", rest @ ..] => state
				.answer(parts, rest, body)
				.map_err(|refusal| refusal.respond()),
			_ => Err(missing()),
		}
	}
}

impl VendorMock for ExcelMock {
	fn install(&self, app: &mut App) { app.add_plugins(MicrosoftPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			let is_known = parts
				.headers
				.first_raw("authorization")
				.is_some_and(|sent| sent.contains(MockTransport::CREDENTIAL));
			if !is_known {
				let request = Request::from_parts(parts, body.into());
				return this
					.refuse(&request, MockRefusal::LapsedToken)
					.unwrap()
					.xok();
			}
			match this.reply(&parts, &body) {
				Ok((status, Json::Null)) => {
					Response::from_status(StatusCode::new(status)).xok()
				}
				Ok((status, json)) => Response::with_json(&json)?
					.with_status(StatusCode::new(status))
					.xok(),
				Err(refusal) => refusal.xok(),
			}
		})
	}

	/// By `workbook-error-codes`, and what it leaves out as any of Graph's.
	fn refuse(
		&self,
		request: &Request,
		refusal: MockRefusal,
	) -> Option<Response> {
		let refused = |status, code, detail, message| ExcelRefusal {
			status,
			code,
			detail,
			message,
		};
		match refusal {
			MockRefusal::LapsedToken => {
				return GraphRefusal::answer(request, refusal);
			}
			MockRefusal::RefusedScope | MockRefusal::Forbidden => refused(
				403,
				"forbidden",
				"forbiddenUncategorized",
				"The caller doesn't have permission to perform the action.",
			),
			MockRefusal::NotFound => MISSING,
			MockRefusal::Throttled { wait } => {
				return refused(
					429,
					"tooManyRequests",
					"tooManyRequestsUncategorized",
					"The app or user has been throttled.",
				)
				.respond()
				.with_header("Retry-After", &wait.as_secs().to_string())
				.xsome();
			}
			MockRefusal::Unavailable => refused(
				503,
				"serviceUnavailable",
				"serviceUnavailableUncategorized",
				"The service isn't available. Try your request again.",
			),
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	/// It has no feed.
	fn happen(&self, _event: MockEvent) {}
}

/// Run `test` with the tables of the workbook.
async fn with_tables<Fut>(
	mock: &ExcelMock,
	test: impl 'static + FnOnce(MockScene, SharedTables) -> Fut,
) where
	Fut: 'static + Future<Output = Result>,
{
	let site = match mock.is_site {
		true => format!(r#"site="{}""#, ExcelMock::ADDRESS),
		false => String::new(),
	};
	let scene = format!(
		r#"
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	scopes=["Sites.ReadWrite.All"] secret="OFFICE_MICROSOFT"/>
<Router>
	<Excel account=$entity:office workbook="Shop/Orders 2027.xlsx" {site}/>
</Router>
"#
	);
	MockTransport::new(mock.clone())
		.run(&scene, async move |scene| {
			let tables = scene.handle::<SharedTables>().await?;
			test(scene, tables).await
		})
		.await
		.unwrap();
}

/// It is only read, saying how to have it written to, and stands as it was.
#[beet::test(timeout_ms = 120_000)]
async fn a_sheet_conforms() {
	let mock = ExcelMock::new(false);
	let ids = mock.ids(false);
	let cells = mock.state().sheets[0].cells.clone();
	with_tables(&mock, |scene, tables| async move {
		let table = ids.table.clone();
		SharedTables::run(tables.clone(), scene.mock, ids).await?;
		tables
			.append(
				table,
				vec![Map::new([("Name", "Wren")])],
				CallToken::mint(),
			)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("choose Insert, Table");
		OK
	})
	.await;
	(mock.state().sheets[0].cells == cells).xpect_true();
}

#[beet::test(timeout_ms = 120_000)]
async fn a_table_conforms() {
	let mock = ExcelMock::new(true);
	let ids = mock.ids(true);
	with_tables(&mock, |scene, tables| {
		SharedTables::run(tables, scene.mock, ids)
	})
	.await;
	// what is beside it stood still, and what is beneath still is
	let state = mock.state();
	let sheet = &state.sheets[1];
	for (number, place) in ExcelMock::places().into_iter().enumerate() {
		sheet
			.value(place + 3, 0)
			.xpect_eq(json!(format!("beside {number}")));
	}
	let end = sheet.table.as_ref().unwrap().rows.end;
	(end..end + 9)
		.any(|row| sheet.value(row, 1) == "The footer")
		.xpect_true();
}

/// Each table is one, and each sheet that holds none.
#[beet::test]
async fn lists_tables_and_sheets() {
	with_tables(&ExcelMock::new(false), |_, tables| async move {
		let all = tables.tables().await?;
		all.iter()
			.map(|table| table.name.as_str())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["Orders, Ann's", "Bookings", "Twins", "Empty"]);
		// what nothing is in has no columns and no rows
		let empty = all[3].id.clone();
		tables.columns(empty.clone()).await?.len().xpect_eq(0);
		tables.rows(empty, None).await?.items.len().xpect_eq(0);
		OK
	})
	.await;
}

/// A session that lapsed is opened again, and what was refused for it done
/// once. A workbook renamed meanwhile is still the one.
#[beet::test]
async fn opens_another_session() {
	let mock = ExcelMock::new(false);
	let seen = mock.clone();
	with_tables(&mock, |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		{
			let mut state = seen.state();
			state.made.xpect_eq(1);
			state.session = None;
			state.name = "Renamed.xlsx".into();
		}
		tables.rows(table.clone(), None).await?;
		seen.state().made.xpect_eq(2);
		seen.state().session = None;
		let row = Map::new([("Guest", "Wren")]);
		tables
			.append(table.clone(), vec![row], CallToken::mint())
			.await?;
		seen.state().made.xpect_eq(3);
		tables
			.find(table, "Guest".into(), "Wren".into())
			.await?
			.len()
			.xpect_eq(1);
		OK
	})
	.await;
}

/// A `502` that names no code to act on has another session opened
/// (`workbook-error-handling`, "Special case handling").
#[beet::test]
async fn leaves_a_session_after_a_bad_gateway() {
	let mock = ExcelMock::new(false);
	let seen = mock.clone();
	with_tables(&mock, |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		let row = tables.rows(table.clone(), None).await?.items.remove(0);
		seen.state().is_gateway_down = true;
		let cells = Map::new([("Guest", "Wren")]);
		tables.update(table, row.reference, cells).await?;
		seen.state().made.xpect_eq(2);
		OK
	})
	.await;
}

/// Excel works out a calculated column of a row it adds.
#[beet::test]
async fn fills_calculated_columns() {
	with_tables(&ExcelMock::new(false), |_, tables| async move {
		let table = tables.table("Bookings").await?.id;
		let row = Map::new([
			("Guest", Value::Str("Wren".into())),
			("Seats", Value::Int(4)),
		]);
		let added = tables.append(table, vec![row], CallToken::mint()).await?;
		added[0]
			.cells
			.get("Double")?
			.clone()
			.xpect_eq(Value::Int(8));
		OK
	})
	.await;
}

/// Only a workbook's path will do.
#[beet::test]
fn refuses_what_is_no_workbook() {
	for path in [
		"",
		"Shop/",
		"Shop/Orders.xls",
		"Shop/Orders.xlsb",
		"Shop/Orders.csv",
	] {
		let link = GraphApi {
			api: ApiClient::new(
				Excel::ID,
				Url::parse(MicrosoftAccount::GRAPH).unwrap(),
				Arc::new(NoAuth),
				MicrosoftReader,
			),
		};
		Workbook::new(link, None, path)
			.map(drop)
			.unwrap_err()
			.to_string()
			.xpect_contains("is no workbook's path");
	}
}
