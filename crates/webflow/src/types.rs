//! What the Data API sends, by its
//! [reference](https://developers.webflow.com/data/reference).
use beet::prelude::*;
use serde::Deserializer;
use serde::de::MapAccess;
use serde::de::SeqAccess;
use serde::de::Visitor;
use std::collections::BTreeMap;

// ---- sites ----

#[derive(Deserialize)]
pub(crate) struct WireSites {
	pub sites: Vec<WireSite>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSite {
	pub id: SmolStr,
	pub display_name: SmolStr,
	/// The first part of its address at `webflow.io`.
	#[serde(default)]
	pub short_name: SmolStr,
	#[serde(default)]
	pub custom_domains: Option<Vec<WireDomain>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDomain {
	pub url: SmolStr,
	/// Null for one the site was never published to.
	#[serde(default)]
	pub last_published: Option<SmolStr>,
}

impl WireSite {
	/// Where its readers find it: a domain of its own it is published to, else
	/// the one Webflow gives it.
	pub fn origin(&self) -> String {
		self.custom_domains
			.iter()
			.flatten()
			.find(|domain| domain.last_published.is_some())
			.map(|domain| {
				let host = domain
					.url
					.trim_start_matches("https://")
					.trim_start_matches("http://")
					.trim_end_matches('/');
				format!("https://{host}")
			})
			.unwrap_or_else(|| {
				format!("https://{}.webflow.io", self.short_name)
			})
	}
}

/// Where a page of a listing is in the whole.
#[derive(Deserialize)]
pub(crate) struct WirePagination {
	pub offset: usize,
	pub total: usize,
}

impl WirePagination {
	/// Where the next page starts, after this one of `count`.
	pub fn next(&self, count: usize) -> Option<usize> {
		let next = self.offset + count;
		(count > 0 && next < self.total).then_some(next)
	}
}

/// A time as each is written, ie `2027-03-01T09:30:00.000Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct WireTime(pub Timestamp);

impl TryFrom<String> for WireTime {
	type Error = &'static str;
	fn try_from(text: String) -> core::result::Result<Self, Self::Error> {
		Timestamp::parse_rfc3339(&text)
			.map(Self)
			.ok_or("it is no time")
	}
}

// ---- collections and their items ----

#[derive(Deserialize)]
pub(crate) struct WireCollections {
	pub collections: Vec<WireCollection>,
}

/// A collection, its fields only where it was read alone.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireCollection {
	pub id: SmolStr,
	pub display_name: SmolStr,
	/// The part of an address before an item's own.
	pub slug: SmolStr,
	#[serde(default)]
	pub fields: Vec<WireField>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireField {
	/// What an item keeps its value under.
	pub slug: SmolStr,
	pub display_name: SmolStr,
	pub r#type: SmolStr,
	/// False for one nothing may write.
	#[serde(default = "WireField::editable")]
	pub is_editable: bool,
}

impl WireField {
	fn editable() -> bool { true }
}

#[derive(Deserialize)]
pub(crate) struct WireItems {
	pub items: Vec<WireItem>,
	pub pagination: WirePagination,
}

/// The items a create made.
#[derive(Deserialize)]
pub(crate) struct WireCreated {
	pub items: Vec<WireItem>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireItem {
	pub id: SmolStr,
	#[serde(default)]
	pub last_published: Option<WireTime>,
	pub last_updated: WireTime,
	#[serde(default)]
	pub is_archived: bool,
	#[serde(default)]
	pub is_draft: bool,
	pub field_data: WireFieldData,
}

/// The two fields every collection has.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WireFieldData {
	pub name: SmolStr,
	pub slug: SmolStr,
}

impl WireItem {
	/// When it last changed, going out being one.
	pub fn changed(&self) -> Timestamp {
		self.last_published
			.map_or(self.last_updated, |time| time.max(self.last_updated))
			.0
	}
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WirePublished {
	pub published_item_ids: Vec<SmolStr>,
	pub errors: Vec<serde_json::Value>,
}

// ---- assets ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireNewAsset {
	pub id: SmolStr,
	pub upload_url: SmolStr,
	/// The fields to send before the file, whatever they are.
	pub upload_details: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAsset {
	pub id: SmolStr,
	pub hosted_url: String,
	#[serde(default)]
	pub alt_text: Option<String>,
}

// ---- forms ----

#[derive(Deserialize)]
pub(crate) struct WireForms {
	pub forms: Vec<WireForm>,
	pub pagination: WirePagination,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireForm {
	pub id: SmolStr,
	pub display_name: String,
	#[serde(default)]
	pub fields: WireFormFields,
}

/// The fields of a form by their ids, in order. The reference's schema has one
/// object of them, and its examples a list of objects of one each.
#[derive(Default)]
pub(crate) struct WireFormFields(pub Vec<(SmolStr, WireFormField)>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireFormField {
	/// What an answer to it is under.
	pub display_name: SmolStr,
	pub r#type: SmolStr,
}

impl<'de> Deserialize<'de> for WireFormFields {
	fn deserialize<D: Deserializer<'de>>(
		deserializer: D,
	) -> core::result::Result<Self, D::Error> {
		struct Fields;
		impl<'de> Visitor<'de> for Fields {
			type Value = WireFormFields;
			fn expecting(
				&self,
				formatter: &mut core::fmt::Formatter,
			) -> core::fmt::Result {
				formatter.write_str("the fields of a form by their ids")
			}
			fn visit_map<A: MapAccess<'de>>(
				self,
				mut map: A,
			) -> core::result::Result<Self::Value, A::Error> {
				let mut fields = Vec::new();
				while let Some(field) = map.next_entry()? {
					fields.push(field);
				}
				Ok(WireFormFields(fields))
			}
			fn visit_seq<A: SeqAccess<'de>>(
				self,
				mut seq: A,
			) -> core::result::Result<Self::Value, A::Error> {
				let mut fields = Vec::new();
				while let Some(WireFormFields(some)) = seq.next_element()? {
					fields.extend(some);
				}
				Ok(WireFormFields(fields))
			}
		}
		deserializer.deserialize_any(Fields)
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSubmissions {
	pub form_submissions: Vec<WireSubmission>,
	pub pagination: WirePagination,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireSubmission {
	pub id: SmolStr,
	/// The name of its form.
	pub display_name: String,
	/// In every example of the reference, and in no schema.
	#[serde(default)]
	pub form_id: Option<SmolStr>,
	pub date_submitted: WireTime,
	/// By the name of each field.
	#[serde(default)]
	pub form_response: serde_json::Map<String, serde_json::Value>,
}

// ---- webhooks ----

#[derive(Deserialize)]
pub(crate) struct WireWebhooks {
	pub webhooks: Vec<WireWebhook>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireWebhook {
	pub id: SmolStr,
	pub trigger_type: SmolStr,
	pub url: SmolStr,
	/// Told once, as it is made by a site token.
	#[serde(default)]
	pub secret_key: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDelivery {
	pub trigger_type: SmolStr,
	#[serde(default)]
	pub payload: serde_json::Value,
}

/// A [submission](https://developers.webflow.com/data/reference/webhooks/events/form-submission)
/// as it is told.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireToldSubmission {
	pub id: SmolStr,
	pub form_id: SmolStr,
	pub submitted_at: WireTime,
}

/// An [item](https://developers.webflow.com/data/reference/webhooks/events/collection-item-changed)
/// as it is told. One unpublished or deleted is told by little but its ids.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireToldItem {
	/// Absent where a localized item is told with its locales by place.
	#[serde(default)]
	pub id: Option<SmolStr>,
	pub collection_id: SmolStr,
	#[serde(default)]
	pub last_published: Option<WireTime>,
	#[serde(default)]
	pub last_updated: Option<WireTime>,
}

impl WireToldItem {
	/// When it last changed, as [`WireItem::changed`], where that is told.
	pub fn changed(&self) -> Option<Timestamp> {
		self.last_published
			.into_iter()
			.chain(self.last_updated)
			.max()
			.map(|time| time.0)
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	/// As each of the reference's schema and its examples has them.
	#[beet::test]
	fn reads_fields_of_either_shape() {
		let field = |name| json!({ "displayName": name, "type": "Plain" });
		for fields in [
			json!({ "one": field("Name"), "two": field("Notes") }),
			json!([{ "one": field("Name") }, { "two": field("Notes") }]),
		] {
			serde_json::from_value::<WireFormFields>(fields)
				.unwrap()
				.0
				.iter()
				.map(|(id, field)| format!("{id} {}", field.display_name))
				.collect::<Vec<_>>()
				.xpect_eq(vec!["one Name".to_string(), "two Notes".into()]);
		}
	}

	#[beet::test]
	fn finds_where_readers_go() {
		let site = |domains| {
			serde_json::from_value::<WireSite>(json!({
				"id": "1",
				"displayName": "Garden",
				"shortName": "the-garden",
				"customDomains": domains,
			}))
			.unwrap()
			.origin()
		};
		site(json!(null)).xpect_eq("https://the-garden.webflow.io");
		let waiting = json!({ "id": "1", "url": "soon.example.com" });
		site(json!([waiting])).xpect_eq("https://the-garden.webflow.io");
		let published = json!({
			"id": "2", "url": "https://example.com/",
			"lastPublished": "2027-03-01T09:30:00.000Z",
		});
		site(json!([waiting, published])).xpect_eq("https://example.com");
	}
}
