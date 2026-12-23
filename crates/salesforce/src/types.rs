//! What the API sends, by its
//! [guide](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/resources_query.htm)
//! and the [fields](https://developer.salesforce.com/docs/atlas.en-us.object_reference.meta/object_reference/sforce_api_objects_contact.htm)
//! of a contact. A field asked for is always there, so a reply that is not one
//! is an error and never an empty record.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;

/// A time, whose offset Salesforce writes `+0000`.
fn time<'de, D: serde::Deserializer<'de>>(
	deserializer: D,
) -> core::result::Result<Timestamp, D::Error> {
	let text = SmolStr::deserialize(deserializer)?;
	let text = match text.strip_suffix("+0000") {
		Some(utc) => format!("{utc}Z"),
		None => text.to_string(),
	};
	Timestamp::parse_rfc3339(&text)
		.ok_or_else(|| serde::de::Error::custom("a time is no time"))
}

/// What the API holds, of which only who asks is read.
#[derive(Deserialize)]
pub(crate) struct WireResources {
	pub identity: SmolStr,
}

/// What a query answers.
#[derive(Deserialize)]
pub(crate) struct WireRecords<T> {
	pub records: Vec<T>,
	/// Whether these are all it found.
	pub done: bool,
}

/// A record that any query answers.
pub(crate) trait WireRecord: DeserializeOwned {
	fn id(&self) -> &SmolStr;
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireContact {
	pub id: SmolStr,
	first_name: Option<SmolStr>,
	last_name: Option<SmolStr>,
	email: Option<SmolStr>,
	phone: Option<SmolStr>,
	account: Option<WireNamed>,
	is_deleted: bool,
	/// The one it was merged into.
	pub master_record_id: Option<SmolStr>,
	#[serde(deserialize_with = "time")]
	system_modstamp: Timestamp,
	/// Its custom fields, and what kind of record it is.
	#[serde(flatten)]
	rest: BTreeMap<SmolStr, Value>,
}

/// A record by its name.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireNamed {
	/// Absent where it was not asked for.
	#[serde(default)]
	pub id: SmolStr,
	pub name: Option<SmolStr>,
}

/// When a contact last changed.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct WireChanged {
	pub id: SmolStr,
	#[serde(deserialize_with = "time")]
	pub system_modstamp: Timestamp,
}

/// What was deleted in a span of time, by
/// [its page](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/dome_get_deleted.htm).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDeletions {
	pub deleted_records: Vec<WireDeleted>,
	/// How far the answer is whole.
	#[serde(deserialize_with = "time")]
	pub latest_date_covered: Timestamp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDeleted {
	pub id: SmolStr,
	#[serde(deserialize_with = "time")]
	pub deleted_date: Timestamp,
}

/// The answer to a create.
#[derive(Deserialize)]
pub(crate) struct WireCreated {
	pub id: SmolStr,
}

impl WireRecord for WireContact {
	fn id(&self) -> &SmolStr { &self.id }
}
impl WireRecord for WireNamed {
	fn id(&self) -> &SmolStr { &self.id }
}
impl WireRecord for WireChanged {
	fn id(&self) -> &SmolStr { &self.id }
}

impl WireContact {
	/// Whether `name` is a field of the org's own, by the
	/// [suffix](https://developer.salesforce.com/docs/atlas.en-us.object_reference.meta/object_reference/sforce_api_objects_custom_objects.htm)
	/// each has, and nothing more than a name.
	pub fn is_custom(name: &str) -> bool {
		name.ends_with("__c")
			&& name
				.bytes()
				.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
	}

	/// In the contract's words, whatever is empty left out.
	pub fn read(self) -> Result<Contact> {
		Contact {
			id: ContactId::parse(&self.id)?,
			archived: self.is_deleted,
			updated: Some(self.system_modstamp),
			details: ContactDetails {
				given_name: self.first_name,
				family_name: self.last_name,
				display_name: None,
				email: self.email,
				phone: self.phone,
				company_name: self.account.and_then(|account| account.name),
				custom_fields: self
					.rest
					.into_iter()
					.filter(|(name, value)| {
						Self::is_custom(name) && *value != Value::Null
					})
					.collect(),
			},
		}
		.xok()
	}
}
