//! What Gmail writes, as its
//! [discovery document](https://gmail.googleapis.com/$discovery/rest?version=v1)
//! has it. A list left out is empty.
use beet::prelude::*;

/// A mail, or in a list no more than its id.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailMessage {
	pub id: SmolStr,
	pub thread_id: Option<SmolStr>,
	/// Left out both where there are none and where a list does not say.
	pub label_ids: Option<Vec<SmolStr>>,
	pub snippet: Option<String>,
	/// Epoch milliseconds, as text.
	pub internal_date: Option<SmolStr>,
	/// The whole mail in base64url, for the format `raw`.
	pub raw: Option<String>,
	/// For the format `metadata`.
	pub payload: Option<GmailPayload>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct GmailPayload {
	#[serde(default)]
	pub headers: Vec<GmailHeader>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct GmailHeader {
	pub name: SmolStr,
	pub value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailMessagePage {
	#[serde(default)]
	pub messages: Vec<GmailMessage>,
	pub next_page_token: Option<SmolStr>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GmailThread {
	#[serde(default)]
	pub messages: Vec<GmailMessage>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GmailDraft {
	pub id: SmolStr,
	pub message: Option<GmailMessage>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GmailLabels {
	#[serde(default)]
	pub labels: Vec<GmailLabel>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GmailLabel {
	pub id: SmolStr,
	/// A nested one's holds its parents', ie `Projects/Garden`.
	pub name: SmolStr,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailProfile {
	pub email_address: SmolStr,
	pub history_id: SmolStr,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailHistoryPage {
	/// Each a [`GmailHistory`], read apart so that one which does not read
	/// stops no other.
	#[serde(default)]
	pub history: Vec<serde_json::Value>,
	/// Where the mailbox now stands.
	pub history_id: SmolStr,
	pub next_page_token: Option<SmolStr>,
}

/// What happened at once, by kind.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailHistory {
	pub id: SmolStr,
	#[serde(default)]
	pub messages_added: Vec<GmailHistoryMessage>,
	#[serde(default)]
	pub messages_deleted: Vec<GmailHistoryMessage>,
	#[serde(default)]
	pub labels_added: Vec<GmailHistoryLabels>,
	#[serde(default)]
	pub labels_removed: Vec<GmailHistoryLabels>,
}

#[derive(Debug, Deserialize)]
pub(super) struct GmailHistoryMessage {
	pub message: GmailMessage,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailHistoryLabels {
	pub message: GmailMessage,
	/// Those added or removed.
	#[serde(default)]
	pub label_ids: Vec<SmolStr>,
}

/// Labels to put on a mail and to take off it.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailModify {
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub add_label_ids: Vec<SmolStr>,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub remove_label_ids: Vec<SmolStr>,
}

/// What is said of a mail beside its MIME.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GmailNewMessage {
	/// The thread it joins, where its headers agree.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub thread_id: Option<SmolStr>,
}
