//! What Airtable answers, by its
//! [reference](https://airtable.com/developers/web/api/introduction), only the
//! fields read here.
use beet::prelude::*;
use serde::de::IgnoredAny;
use serde_json::Value as Json;

/// An id, whose first letters say what it is of.
pub(crate) struct WireId;

impl WireId {
	pub const BASE: &'static str = "app";
	pub const TABLE: &'static str = "tbl";
	pub const RECORD: &'static str = "rec";
	pub const WEBHOOK: &'static str = "ach";

	/// Whether `id` is one of `kind`, and so may be part of a path, which it
	/// cannot leave.
	pub fn is_of(kind: &str, id: &str) -> bool {
		id.strip_prefix(kind).is_some_and(|rest| {
			!rest.is_empty()
				&& rest.chars().all(|char| char.is_ascii_alphanumeric())
		})
	}
}

#[derive(Deserialize)]
pub(crate) struct WireUser {
	pub id: SmolStr,
	#[serde(default)]
	pub email: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireBases {
	pub bases: Vec<WireBase>,
	#[serde(default)]
	pub offset: Option<SmolStr>,
}

#[derive(Deserialize)]
pub(crate) struct WireBase {
	pub id: SmolStr,
	pub name: SmolStr,
}

// ---- tables ----

#[derive(Deserialize)]
pub(crate) struct WireTables {
	pub tables: Vec<WireTable>,
}

/// A [table](https://airtable.com/developers/web/api/model/table-model).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTable {
	pub id: SmolStr,
	pub name: SmolStr,
	pub primary_field_id: SmolStr,
	pub fields: Vec<WireField>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireField {
	pub id: SmolStr,
	pub name: SmolStr,
	/// Empty where Airtable names none.
	#[serde(rename = "type", default)]
	pub kind: SmolStr,
	/// Another shape for each type.
	#[serde(default)]
	pub options: Json,
}

#[derive(Deserialize)]
pub(crate) struct WireRecords {
	pub records: Vec<WireRecord>,
	#[serde(default)]
	pub offset: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireRecord {
	pub id: SmolStr,
	/// By each field's id, one with nothing in it left out.
	#[serde(default)]
	pub fields: Map,
}

// ---- webhooks ----

#[derive(Deserialize)]
pub(crate) struct WireWebhooks {
	pub webhooks: Vec<WireWebhook>,
}

/// A [webhook](https://airtable.com/developers/web/api/list-webhooks), one with
/// no address being a log to read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	#[serde(default)]
	pub notification_url: Option<String>,
	/// The number its next payload will have.
	pub cursor_for_next_payload: u64,
	#[serde(default)]
	pub are_notifications_enabled: bool,
	#[serde(default)]
	pub is_hook_enabled: bool,
	#[serde(default)]
	pub specification: Json,
}

/// What making a webhook answers, the one time its key is told.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireNewWebhook {
	pub id: SmolStr,
	pub mac_secret_base64: String,
	#[serde(default)]
	pub expiration_time: Option<SmolStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireRefreshed {
	#[serde(default)]
	pub expiration_time: Option<SmolStr>,
}

/// A page of [payloads](https://airtable.com/developers/web/api/list-webhook-payloads).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePayloads {
	pub payloads: Vec<Json>,
	pub cursor: u64,
	#[serde(default)]
	pub might_have_more: bool,
}

/// What one act did to a base, by
/// [its payload](https://airtable.com/developers/web/api/model/webhooks-payload).
/// Its cells are not read, a change saying only which row it is of.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePayload {
	/// Counts up over the base, none twice.
	#[serde(default)]
	pub base_transaction_number: u64,
	/// Whether it could not be written down.
	#[serde(default)]
	pub error: bool,
	#[serde(default)]
	pub changed_tables_by_id: HashMap<SmolStr, WireTableChange>,
	#[serde(default)]
	pub created_tables_by_id: HashMap<SmolStr, WireNewTable>,
	#[serde(default)]
	pub destroyed_table_ids: Vec<SmolStr>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireTableChange {
	pub created_records_by_id: HashMap<SmolStr, IgnoredAny>,
	pub changed_records_by_id: HashMap<SmolStr, IgnoredAny>,
	pub destroyed_record_ids: Vec<SmolStr>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireNewTable {
	pub records_by_id: HashMap<SmolStr, IgnoredAny>,
}

#[cfg(test)]
mod test {
	use super::*;

	/// A field's type is optional in the
	/// [table model](https://airtable.com/developers/web/api/model/table-model).
	#[beet::test]
	fn reads_a_field_of_no_type() {
		let tables = serde_json::from_str::<WireTables>(
			r#"{"tables": [{"id": "tbl1", "name": "Orders",
			"primaryFieldId": "fld1",
			"fields": [{"id": "fld1", "name": "Name"}]}]}"#,
		)
		.unwrap();
		tables.tables[0].fields[0].kind.as_str().xpect_eq("");
	}

	#[beet::test]
	fn an_id_stays_in_its_path() {
		WireId::is_of(WireId::RECORD, "recAdw9EjV90xbZ").xpect_true();
		for id in ["rec", "tblAdw9EjV90xbZ", "rec1/../recs", "rec 1", ""] {
			WireId::is_of(WireId::RECORD, id).xpect_false();
		}
	}
}
