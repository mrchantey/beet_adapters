//! [`Workbook`], the requests more than one part of the adapter makes.
use super::table::*;
use super::types::*;
use crate::graph::*;
use crate::graph_drive::*;
use async_lock::Mutex;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::OnceLock;

/// One workbook of a drive.
///
/// Every request is of one session, so that what is written is there for the
/// next to read
/// ([Manage sessions](https://learn.microsoft.com/en-us/graph/excel-manage-sessions)).
#[derive(Clone)]
pub(super) struct Workbook {
	pub api: GraphApi,
	drive: GraphDrive,
	/// From the top of the drive.
	path: Vec<SmolStr>,
	/// The file's id, asked for once a run.
	found: Arc<OnceLock<SmolStr>>,
	session: Arc<Mutex<Option<HeldSession>>>,
	/// Held over a write and the reads it goes by, so no other of this tag's
	/// comes between.
	pub writing: Arc<Mutex<()>>,
}

#[derive(Clone)]
struct HeldSession {
	id: SmolStr,
	used: Timestamp,
}

/// A request of a workbook, which may be asked again under another session.
pub(super) struct BookCall {
	action: &'static str,
	method: HttpMethod,
	/// Beneath the workbook.
	path: Vec<SmolStr>,
	/// The properties wanted, all where `None`.
	select: Option<&'static str>,
	body: Option<Json>,
}

impl BookCall {
	pub fn new<'a>(
		action: &'static str,
		method: HttpMethod,
		path: impl IntoIterator<Item = &'a str>,
	) -> Self {
		Self {
			action,
			method,
			path: path.into_iter().map(SmolStr::new).collect(),
			select: None,
			body: None,
		}
	}

	/// Of the cells `range` of `sheet`.
	pub fn range(
		action: &'static str,
		method: HttpMethod,
		sheet: &str,
		range: &CellRange,
	) -> Self {
		let range = format!("range(address='{range}')");
		Self::new(action, method, ["worksheets", sheet, &range])
	}

	pub fn with_select(mut self, select: &'static str) -> Self {
		self.select = Some(select);
		self
	}

	pub fn with_body(mut self, body: Json) -> Self {
		self.body = Some(body);
		self
	}

	fn request(&self, workbook: Url) -> Result<Request> {
		let url = self.path.iter().cloned().fold(workbook, Url::push);
		let mut request = Request::new(self.method, url);
		if let Some(select) = self.select {
			request = request.with_param("$select", select);
		}
		match &self.body {
			Some(body) => request.with_json_body(body),
			None => request.xok(),
		}
	}
}

impl Workbook {
	const SESSION: &'static str = "workbook-session-id";
	/// How long a session may go unused, one lapsing after five minutes or so.
	const IDLE: Duration = Duration::from_secs(4 * 60);
	/// Where what became of a write shows.
	pub const LOOK: &'static str = "look in the workbook";

	/// The workbook at `path` of the drive of `site`, else of the person's own.
	///
	/// # Errors
	/// Errors where `path` names none, or one Graph does not open.
	pub fn new(api: GraphApi, site: Option<&str>, path: &str) -> Result<Self> {
		let path = path
			.split('/')
			.filter(|segment| !segment.is_empty())
			.map(SmolStr::new)
			.collect::<Vec<_>>();
		let is_open = path.last().is_some_and(|name| {
			let name = name.to_lowercase();
			[".xlsx", ".xlsm"]
				.iter()
				.any(|kind| name.ends_with(kind))
		});
		if !is_open {
			bevybail!(
				"`{}` is no workbook's path in its drive, ie \
				 `Shop/Orders.xlsx`, Graph opening only Office Open XML, which \
				 `.xls` and `.xlsb` are not",
				path.join("/")
			);
		}
		Self {
			drive: GraphDrive::new(api.clone(), site)?,
			api,
			path,
			found: default(),
			session: default(),
			writing: default(),
		}
		.xok()
	}

	pub fn describe(&self) -> String {
		let path = self.path.join("/");
		match self.drive.site() {
			Some(site) => format!("workbook {path} of sharepoint {site}"),
			None => format!("workbook {path}"),
		}
	}

	/// The path of the workbook. A file renamed meanwhile is still the one.
	async fn path(&self) -> Result<Url> {
		let drive = self.drive.path().await?;
		if self.found.get().is_none() {
			let path = self
				.path
				.iter()
				.cloned()
				.fold(drive.clone().push("root:"), Url::push);
			let request = Request::get(path).with_param("$select", "id");
			let found = self
				.api
				.find::<GraphId>("get workbook", request)
				.await?
				.ok_or_else(|| {
					self.api.failure(
						"get workbook",
						ApiFailureKind::NotFound,
						format!("there is no {}", self.describe()),
					)
				})?;
			self.found.get_or_init(|| found.id);
		}
		let id = self.found.get().cloned().unwrap_or_default();
		drive.push("items").push(id).push("workbook").xok()
	}

	/// The session to ask under, another where the last went unused.
	///
	/// ([Create session](https://learn.microsoft.com/en-us/graph/api/workbook-createsession)).
	async fn session(&self) -> Result<SmolStr> {
		let mut held = self.session.lock().await;
		let now = Timestamp::now();
		if let Some(held) = held.as_mut()
			&& held.used + Self::IDLE > now
		{
			held.used = now;
			return held.id.clone().xok();
		}
		let request = Request::post(self.path().await?.push("createSession"))
			.with_json_body(&json!({ "persistChanges": true }))?;
		// one opened and never used lapses by itself
		let id = self
			.api
			.read::<BookSession>("open workbook", request)
			.await?
			.id;
		*held = Some(HeldSession {
			id: id.clone(),
			used: now,
		});
		id.xok()
	}

	/// The answer to `call`. One refused for its session was not made, and is
	/// under another. A session that met a `500`, `502` or `503` is left for a
	/// new one
	/// ([Error handling](https://learn.microsoft.com/en-us/graph/workbook-error-handling)).
	async fn ask(
		&self,
		call: &BookCall,
		resend: Resend,
	) -> Result<ApiResponse> {
		let mut is_again = false;
		loop {
			let session = self.session().await?;
			let request = call
				.request(self.path().await?)?
				.with_header_raw(Self::SESSION, &session);
			let answer = self.api.api.send(call.action, request, resend).await;
			let (code, status) = answer
				.as_ref()
				.err()
				.and_then(GraphApi::refusal)
				.map(|refusal| (refusal.code.to_lowercase(), refusal.status))
				.unwrap_or_default();
			// nor is one that met a `500` to be used again, and after a `502`
			// or a `503` another is to be opened
			if !matches!(status, 500 | 502 | 503)
				&& !code.starts_with("invalidsession")
			{
				return answer;
			}
			let mut held = self.session.lock().await;
			if held.as_ref().is_some_and(|held| held.id == session) {
				*held = None;
			}
			if is_again || code != "invalidsessionrecreatable" {
				return answer;
			}
			is_again = true;
		}
	}

	pub async fn read<T: DeserializeOwned>(&self, call: BookCall) -> Result<T> {
		self.ask(&call, Resend::Safe).await?.json::<T>()
	}

	/// Do what would happen twice were it sent again.
	pub async fn act(&self, call: BookCall) -> Result {
		self.ask(&call, Resend::Once { look: Self::LOOK })
			.await
			.map(drop)
	}

	/// Every item listed at `path`, over all its pages.
	async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &[&str],
		select: &'static str,
	) -> Result<Vec<T>> {
		let call = BookCall::new(action, HttpMethod::Get, path.iter().copied())
			.with_select(select);
		let first = self.read::<GraphPage<T>>(call).await?;
		let (mut items, mut next) = (first.value, first.next);
		while let Some(page) = next {
			let request = GraphApi::follow(&page)?
				.with_header_raw(Self::SESSION, &self.session().await?);
			let page = self.api.read::<GraphPage<T>>(action, request).await?;
			items.extend(page.value);
			next = page.next;
		}
		items.xok()
	}

	/// The tables there are, in the order of their sheets: each a person made,
	/// and each sheet that holds none.
	pub async fn tables(&self) -> Result<Vec<SharedTable>> {
		const NAMED: &str = "id,name";
		let sheets = self
			.all::<BookNamed>("list sheets", &["worksheets"], NAMED)
			.await?;
		let mut found = Vec::new();
		for sheet in sheets {
			let path = ["worksheets", sheet.id.as_str(), "tables"];
			let tables =
				self.all::<BookNamed>("list tables", &path, NAMED).await?;
			if tables.is_empty() {
				found.push((BookPlace::Sheet(sheet.id), sheet.name));
			}
			found.extend(
				tables
					.into_iter()
					.map(|table| (BookPlace::Table(table.id), table.name)),
			);
		}
		found
			.into_iter()
			.map(|(place, name)| {
				SharedTable {
					id: place.id()?,
					name,
				}
				.xok()
			})
			.collect()
	}

	/// The table `id` names, where it is now.
	pub async fn table(&self, id: &SharedTableId) -> Result<BookTable> {
		const NAMED: &str = "id,name";
		let get = |path: &[&str]| {
			BookCall::new("get table", HttpMethod::Get, path.iter().copied())
				.with_select(NAMED)
		};
		match BookPlace::of(id) {
			None => Err(self.api.failure(
				"get table",
				ApiFailureKind::NotFound,
				format!("there is no table `{id}`"),
			)),
			Some(BookPlace::Table(id)) => {
				let named =
					self.read::<BookNamed>(get(&["tables", &id])).await?;
				let columns = self
					.all::<BookTableColumn>(
						"list columns",
						&["tables", &id, "columns"],
						"name,index",
					)
					.await?
					.into_iter()
					.map(|column| BookColumn {
						name: column.name,
						place: column.index,
					})
					.collect();
				let place = BookPlace::Table(id);
				let (sheet, range) = self.extent(&place).await?;
				BookTable {
					columns: BookTable::check_names(&named.name, columns)?,
					name: named.name,
					sheet,
					body: Self::rows_of(&range),
					cells: range.columns,
					place,
				}
				.xok()
			}
			Some(BookPlace::Sheet(id)) => {
				let named =
					self.read::<BookNamed>(get(&["worksheets", &id])).await?;
				let place = BookPlace::Sheet(id);
				let (sheet, range) = self.extent(&place).await?;
				// the first row that holds anything names the columns
				let header = Self::rows_of(&range).start;
				let shown = self
					.read::<BookRange>(
						BookCall::range(
							"list columns",
							HttpMethod::Get,
							&sheet,
							&CellRange::new(
								header..header + 1,
								range.columns.clone(),
							),
						)
						.with_select("text"),
					)
					.await?;
				let columns = shown
					.text
					.into_iter()
					.flatten()
					.enumerate()
					// one with no name can be called nothing
					.filter(|(_, name)| !name.is_empty())
					.map(|(place, name)| BookColumn {
						name: name.into(),
						place,
					})
					.collect();
				BookTable {
					columns: BookTable::check_names(&named.name, columns)?,
					name: named.name,
					sheet,
					body: header + 1..Self::rows_of(&range).end,
					cells: range.columns,
					place,
				}
				.xok()
			}
		}
	}

	/// The sheet and the cells of a table's rows, or of all a sheet holds, its
	/// header among them
	/// ([Get data body range](https://learn.microsoft.com/en-us/graph/api/table-databodyrange),
	/// [usedRange](https://learn.microsoft.com/en-us/graph/api/worksheet-usedrange)).
	async fn extent(&self, place: &BookPlace) -> Result<(SmolStr, CellRange)> {
		let path = match place {
			BookPlace::Table(id) => ["tables", id, "dataBodyRange"],
			BookPlace::Sheet(id) => {
				["worksheets", id, "usedRange(valuesOnly=true)"]
			}
		};
		let call = BookCall::new("get table", HttpMethod::Get, path)
			.with_select("address");
		let address = self.read::<BookRange>(call).await?.address;
		let Some((sheet, range)) = address.rsplit_once('!') else {
			bevybail!("a table is at `{address}`, which names no sheet");
		};
		let sheet = match place {
			BookPlace::Sheet(id) => id.clone(),
			// in quotes where its name holds more than letters
			BookPlace::Table(_) => sheet
				.strip_prefix('\'')
				.and_then(|sheet| sheet.strip_suffix('\''))
				.map(|sheet| sheet.replace("''", "'").into())
				.unwrap_or_else(|| sheet.into()),
		};
		(sheet, CellRange::parse(range)?).xok()
	}

	fn rows_of(range: &CellRange) -> Range<usize> {
		range.start_row..range.end_row.unwrap_or(range.start_row + 1)
	}

	/// The end of the rows `table` has by now.
	pub async fn end(&self, table: &BookTable) -> Result<usize> {
		let (_, range) = self.extent(&table.place).await?;
		Self::rows_of(&range).end.xok()
	}

	/// The rows of `table` in `rows`, none where it is empty.
	pub async fn rows(
		&self,
		table: &BookTable,
		rows: Range<usize>,
	) -> Result<Vec<BookRow>> {
		if rows.is_empty() {
			return Vec::new().xok();
		}
		let start = rows.start;
		let range = CellRange::new(rows, table.cells.clone());
		let call =
			BookCall::range("read rows", HttpMethod::Get, &table.sheet, &range)
				.with_select("formulas,values");
		BookRow::all(start, self.read::<BookRange>(call).await?).xok()
	}
}
