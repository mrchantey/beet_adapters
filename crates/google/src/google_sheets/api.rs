//! [`SheetsApi`], the requests more than one part of the adapter makes.
use super::table::*;
use super::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use core::ops::Range;
use serde_json::Value as Json;
use serde_json::json;

/// One spreadsheet.
#[derive(Clone)]
pub(super) struct SheetsApi {
	pub api: ApiClient,
	/// Its id.
	pub spreadsheet: SmolStr,
}

/// What a write leaves in the spreadsheet beside its change, both or neither,
/// so that one asked for twice is known to have been done
/// ([Metadata](https://developers.google.com/workspace/sheets/api/guides/metadata)).
///
/// Google takes an id of metadata once and refuses the whole of a write that
/// uses it again. The API tells only the operator's own project of it, though
/// whoever views the spreadsheet might come across it.
struct WriteMark {
	id: i64,
	value: String,
}

impl WriteMark {
	const KEY: &'static str = "beet-write";
	/// How many are left standing, of the 30,000 characters a spreadsheet has
	/// for all of them.
	const KEPT: usize = 300;

	fn new(token: &CallToken, row: usize) -> Self {
		let key = token.vendor_key();
		Self {
			// "Must be positive", and an `int32`
			id: ((key.as_u128() & 0x7fff_ffff) as i64).max(1),
			value: format!(
				"{}-{row}-{:016x}",
				Timestamp::now().millis(),
				(key.as_u128() >> 64) as u64
			),
		}
	}

	/// The request leaving it, which fails where it is there.
	fn request(&self) -> Json {
		json!({ "createDeveloperMetadata": { "developerMetadata": {
			"metadataId": self.id,
			"metadataKey": Self::KEY,
			"metadataValue": self.value,
			"location": { "spreadsheet": true },
			"visibility": "PROJECT",
		}}})
	}

	/// The time, the row and the token `value` was made of.
	fn parts(value: &str) -> Option<(i64, usize, &str)> {
		let mut parts = value.splitn(3, '-');
		let made = parts.next()?.parse::<i64>().ok()?;
		let row = parts.next()?.parse::<usize>().ok()?;
		(made, row, parts.next()?).xsome()
	}

	/// The row the same write began from, where it was `found`.
	fn row_of(&self, found: &DeveloperMetadata) -> Option<usize> {
		let (_, _, token) = Self::parts(&self.value)?;
		let (_, row, by) = Self::parts(&found.metadata_value)?;
		(by == token).then_some(row)
	}
}

impl SheetsApi {
	/// How long one write goes on trying under its mark.
	const TRIES: Duration = Duration::from_secs(10 * 60);

	fn path(&self, after: &str) -> Url {
		Url::coerce(format!("v4/spreadsheets/{}{after}", self.spreadsheet))
	}

	/// The tables there are.
	pub async fn tables(&self) -> Result<Vec<SheetTable>> {
		let request = Request::get(self.path(""))
			.with_param("fields", Spreadsheet::SHAPE);
		let shape = self
			.api
			.send("get spreadsheet", request, Resend::Safe)
			.await?
			.json::<Spreadsheet>()?;
		SheetTable::all(&shape)
	}

	pub async fn table(&self, id: &SharedTableId) -> Result<SheetTable> {
		self.tables()
			.await?
			.into_iter()
			.find(|table| table.id == *id)
			.ok_or_else(|| {
				ApiError {
					product: self.api.product().into(),
					action: "get table".into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						format!("there is no table `{id}`"),
					),
				}
				.into()
			})
	}

	/// The table's columns, and its rows in each of `ranges`.
	pub async fn rows<const COUNT: usize>(
		&self,
		table: &SheetTable,
		ranges: [Range<usize>; COUNT],
	) -> Result<(Vec<SheetColumn>, [Vec<SheetRow>; COUNT])> {
		// 1. the header is read with them, being of the same moment
		let asked = table.header().into_iter().chain(ranges.clone());
		let request = Request::get(self.path(""))
			.with_param("fields", Spreadsheet::CELLS);
		let request = asked.fold(request, |request, rows| {
			request.with_param(
				"ranges",
				&table.range(rows.start, Some(rows.end.max(rows.start + 1))),
			)
		});
		let found = self
			.api
			.send("read rows", request, Resend::Safe)
			.await?
			.json::<Spreadsheet>()?;
		let found = Self::rows_in(&found, table);
		// 2. each where it was asked for
		let within = |range: &Range<usize>| {
			found
				.iter()
				.filter(|row| range.contains(&row.index))
				.cloned()
				.collect::<Vec<_>>()
		};
		let header = table
			.header()
			.and_then(|header| within(&header).pop())
			.map(|row| row.cells)
			.unwrap_or_default();
		(table.columns(&header)?, ranges.each_ref().map(within)).xok()
	}

	/// Every row of `table`'s tab that `found` holds, once and in order.
	fn rows_in(found: &Spreadsheet, table: &SheetTable) -> Vec<SheetRow> {
		let mut rows = found
			.sheets
			.iter()
			.filter(|sheet| sheet.properties.sheet_id == table.tab)
			.flat_map(|sheet| &sheet.data)
			.flat_map(|data| {
				data.row_data
					.iter()
					.enumerate()
					.map(|(place, row)| SheetRow {
						index: data.start_row + place,
						cells: row.values.clone(),
					})
			})
			.collect::<Vec<_>>();
		rows.sort_by_key(|row| row.index);
		rows.dedup_by_key(|row| row.index);
		rows
	}

	/// Do `requests`, all or none and once for each token, and answer the rows
	/// that then stand from `row` on, `more` of them or to the end.
	pub async fn write(
		&self,
		action: &'static str,
		table: &SheetTable,
		requests: impl IntoIterator<Item = Json>,
		row: usize,
		more: Option<usize>,
		token: &CallToken,
	) -> Result<Vec<SheetRow>> {
		let mark = WriteMark::new(token, row);
		let range = |row: usize| table.range(row, more.map(|more| row + more));
		// 1. the change, its mark first so that nothing else is said of one
		// done before
		let requests = [mark.request()]
			.into_iter()
			.chain(requests)
			.collect::<Vec<_>>();
		let request = Request::post(self.path(":batchUpdate"))
			.with_param(
				"fields",
				&format!("updatedSpreadsheet({})", Spreadsheet::CELLS),
			)
			.with_json_body(&json!({
				"requests": requests,
				"includeSpreadsheetInResponse": true,
				"responseRanges": [range(row)],
			}))?;
		let resend = Resend::Keyed {
			until: Timestamp::now() + Self::TRIES,
		};
		let written = match self.api.send(action, request, resend).await {
			Ok(answer) => answer.json::<Updated>(),
			Err(err) => Err(err),
		};
		let err = match written {
			Ok(written) => {
				// one in ten, or each write would ask twice
				if mark.id % 10 == 0 {
					self.tidy().await;
				}
				return Self::rows_in(&written.updated_spreadsheet, table)
					.xok();
			}
			Err(err) => err,
		};
		// 2. else it was done where its mark is there, by this very call or by
		// one before it
		let is_refused = err.downcast_ref::<ApiError>().is_some_and(|err| {
			!matches!(
				err.failure.kind,
				ApiFailureKind::Invalid | ApiFailureKind::OutcomeUnknown
			)
		});
		let since = match is_refused {
			true => None,
			false => self.marked(&mark).await.unwrap_or_default(),
		};
		let Some(since) = since else {
			return Err(err);
		};
		let request = Request::get(self.path(""))
			.with_param("fields", Spreadsheet::CELLS)
			.with_param("ranges", &range(since));
		let found = self
			.api
			.send("read rows", request, Resend::Safe)
			.await?
			.json::<Spreadsheet>()?;
		Self::rows_in(&found, table).xok()
	}

	/// The row a write of this mark began from, `None` where it was not done.
	async fn marked(&self, mark: &WriteMark) -> Result<Option<usize>> {
		let path = self.path(&format!("/developerMetadata/{}", mark.id));
		match self
			.api
			.send("get write", Request::get(path), Resend::Safe)
			.await
		{
			Ok(found) => mark.row_of(&found.json::<DeveloperMetadata>()?),
			Err(_) => None,
		}
		.xok()
	}

	/// Take away the oldest marks where there are many. The write they are
	/// after is done whether or not this is.
	async fn tidy(&self) {
		let tidied = async {
			let request = Request::get(self.path(""))
				.with_param("fields", Spreadsheet::MARKS);
			let mut marks = self
				.api
				.send("list writes", request, Resend::Safe)
				.await?
				.json::<Spreadsheet>()?
				.developer_metadata;
			marks.retain(|mark| mark.metadata_key == WriteMark::KEY);
			if marks.len() <= WriteMark::KEPT {
				return OK;
			}
			marks.sort_by_key(|mark| {
				WriteMark::parts(&mark.metadata_value)
					.map(|(made, ..)| made)
					.unwrap_or_default()
			});
			// by half, so that few writes have it to do
			let most = marks.len() - WriteMark::KEPT / 2;
			let requests = marks[..most]
				.iter()
				.map(|mark| {
					json!({ "deleteDeveloperMetadata": { "dataFilter": {
						"developerMetadataLookup": {
							"metadataId": mark.metadata_id,
						},
					}}})
				})
				.collect::<Vec<_>>();
			let request = Request::post(self.path(":batchUpdate"))
				.with_json_body(&json!({ "requests": requests }))?;
			self.api
				.send("forget writes", request, Resend::Safe)
				.await?;
			OK
		};
		if let Err(err) = tidied.await {
			warn!("a spreadsheet keeps the marks of old writes: {err}");
		}
	}
}
