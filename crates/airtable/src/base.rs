//! [`AirtableBase`], one base's part of the API.
use crate::field::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The base a tag names, which is each of its contracts.
#[derive(Clone)]
pub(crate) struct AirtableBase {
	pub api: ApiClient,
	pub tenant: TenantRef,
}

/// A table as it is now.
#[derive(Debug, Clone)]
pub(crate) struct AirtableTable {
	pub id: SmolStr,
	pub name: SmolStr,
	/// Its first column, which every table has.
	pub primary: SmolStr,
	pub fields: Vec<AirtableField>,
}

/// Which rows to list, and how much of each.
#[derive(Default)]
pub(crate) struct RowQuery<'a> {
	pub page: Option<&'a str>,
	/// Those it is true of alone.
	pub formula: Option<&'a str>,
	/// One column alone, by its id.
	pub field: Option<&'a str>,
}

impl ProductProvider for AirtableBase {
	fn id(&self) -> &'static str { Airtable::ID }
	fn describe(&self) -> String { format!("airtable {:?}", self.tenant) }
}

impl AirtableBase {
	/// The most rows a page holds.
	const PAGE: usize = 100;

	/// An error of Airtable's own kind for what it was never asked.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Airtable::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Airtable refused as, `None` where it was no refusal.
	pub fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// The base's id, which may be part of a path.
	pub async fn base_id(&self) -> Result<SmolStr> {
		let id = self.tenant.get().await?.id;
		match WireId::is_of(WireId::BASE, &id) {
			true => id.xok(),
			false => bevybail!("Airtable has no base `{id}`"),
		}
	}

	/// The path of `rest` in `table`.
	pub async fn path(&self, table: &str, rest: &str) -> Result<String> {
		format!("{}/{table}{rest}", self.base_id().await?).xok()
	}

	/// Every table, by
	/// [Get base schema](https://airtable.com/developers/web/api/get-base-schema).
	pub async fn all_tables(
		&self,
		action: &'static str,
	) -> Result<Vec<AirtableTable>> {
		let path = format!("meta/bases/{}/tables", self.base_id().await?);
		self.api
			.send(action, Request::get(path), Resend::Safe)
			.await?
			.json::<WireTables>()?
			.tables
			.into_iter()
			.filter(|table| WireId::is_of(WireId::TABLE, &table.id))
			.map(|table| AirtableTable {
				fields: table.fields.iter().map(AirtableField::new).collect(),
				primary: table.primary_field_id,
				id: table.id,
				name: table.name,
			})
			.collect::<Vec<_>>()
			.xok()
	}

	pub async fn table(
		&self,
		action: &'static str,
		id: &SharedTableId,
	) -> Result<AirtableTable> {
		self.all_tables(action)
			.await?
			.into_iter()
			.find(|table| table.id == id.as_str())
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("there is no table `{id}`"),
				)
			})
	}

	/// A page of the rows of `table`, by
	/// [List records](https://airtable.com/developers/web/api/list-records),
	/// asked for in a body, a cell looked for being in no address.
	pub async fn records(
		&self,
		action: &'static str,
		table: &str,
		query: RowQuery<'_>,
	) -> Result<WireRecords> {
		let mut asked = json!({
			"pageSize": Self::PAGE,
			"returnFieldsByFieldId": true,
		});
		if let Some(offset) = query.page {
			asked["offset"] = json!(offset);
		}
		if let Some(formula) = query.formula {
			asked["filterByFormula"] = json!(formula);
		}
		if let Some(field) = query.field {
			asked["fields"] = json!([field]);
		}
		let path = self.path(table, "/listRecords").await?;
		self.api
			.send(
				action,
				Request::post(path).with_json_body(&asked)?,
				Resend::Safe,
			)
			.await?
			.json()
	}
}

impl AirtableTable {
	/// The column named `name`, an error listing those there are.
	pub fn field(&self, name: &str) -> Result<&AirtableField> {
		self.fields
			.iter()
			.find(|field| field.name == name)
			.ok_or_else(|| {
				let names = self
					.fields
					.iter()
					.map(|field| format!("`{}`", field.name))
					.collect::<Vec<_>>()
					.join(", ");
				bevyhow!("`{}` has no column `{name}`, only {names}", self.name)
			})
	}

	pub fn row(&self, record: WireRecord) -> Result<SharedRow> {
		SharedRow {
			reference: RowRef::parse(&record.id)?,
			cells: Map::new(self.fields.iter().map(|field| {
				let cell = record.fields.get(&field.id).ok();
				(field.name.clone(), field.read(cell))
			})),
		}
		.xok()
	}

	/// Whether nobody has written in it, whatever Airtable works out.
	pub fn is_blank(&self, record: &WireRecord) -> bool {
		self.fields
			.iter()
			.filter(|field| field.writable)
			.all(|field| record.fields.get(&field.id).is_err())
	}

	/// `cells` as they are written, by each column's id.
	pub fn write(&self, cells: &Map) -> Result<Map> {
		cells
			.iter()
			.map(|(name, value)| {
				let field = self.field(name)?;
				(field.id.clone(), field.write(value)?).xok()
			})
			.collect::<Result<Vec<_>>>()?
			.xmap(Map::new)
			.xok()
	}
}
