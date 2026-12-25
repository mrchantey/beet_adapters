//! What Graph writes of mail, as its
//! [message](https://learn.microsoft.com/en-us/graph/api/resources/message) and
//! [mailFolder](https://learn.microsoft.com/en-us/graph/api/resources/mailfolder)
//! have it. Only what `$select` names is answered.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailAddress;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookMessage {
	pub id: SmolStr,
	pub conversation_id: Option<SmolStr>,
	pub parent_folder_id: Option<SmolStr>,
	pub received_date_time: Option<SmolStr>,
	pub is_read: Option<bool>,
	pub flag: Option<OutlookFlag>,
	/// The `Message-ID`, its angle brackets included.
	pub internet_message_id: Option<SmolStr>,
	/// Absent on a draft that names none.
	pub from: Option<OutlookRecipient>,
	pub to_recipients: Option<Vec<OutlookRecipient>>,
	pub subject: Option<String>,
	pub body_preview: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookFlag {
	/// `notFlagged`, `flagged` or `complete`.
	pub flag_status: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookRecipient {
	pub email_address: OutlookAddress,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct OutlookAddress {
	/// The address again where its writer gave none.
	pub name: Option<SmolStr>,
	pub address: Option<SmolStr>,
}

/// A draft as it is about to be sent.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookDraft {
	pub is_draft: bool,
	pub internet_message_id: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookFolderEntry {
	pub id: SmolStr,
	#[serde(default)]
	pub display_name: SmolStr,
	#[serde(default)]
	pub child_folder_count: u32,
}

/// One entry of a delta query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutlookChange {
	pub id: SmolStr,
	/// Asked for, and so absent only where the entry is of a mark alone.
	pub received_date_time: Option<SmolStr>,
	/// Why it is gone, `None` for one that is there.
	#[serde(rename = "@removed")]
	pub removed: Option<serde::de::IgnoredAny>,
}

impl OutlookMessage {
	/// What [`state`](Self::state) reads.
	pub const STATE: &'static str =
		"id,conversationId,parentFolderId,receivedDateTime,isRead,flag";
	/// What [`summary`](Self::summary) reads beside its state.
	pub const HEADERS: &'static str =
		"internetMessageId,from,toRecipients,subject,bodyPreview";

	pub fn state(&self) -> Result<MailState> {
		let received = self
			.received_date_time
			.as_deref()
			.and_then(Timestamp::parse_rfc3339)
			.ok_or_else(|| {
				bevyhow!("Outlook says no time for the mail `{}`", self.id)
			})?;
		MailState {
			id: MailId::parse(&self.id)?,
			// no page says it is safe in a path, as other ids are, and a mail
			// is worth having without it
			thread: self
				.conversation_id
				.as_deref()
				.and_then(|id| MailThreadId::parse(id).ok()),
			folders: self
				.parent_folder_id
				.as_deref()
				.map(FolderId::parse)
				.transpose()?
				.into_iter()
				.collect(),
			received,
			read: self.is_read.unwrap_or_default(),
			flagged: self
				.flag
				.as_ref()
				.and_then(|flag| flag.flag_status.as_deref())
				== Some("flagged"),
		}
		.xok()
	}

	pub fn summary(self) -> Result<MailSummary> {
		MailSummary {
			state: self.state()?,
			message_id: self
				.internet_message_id
				.and_then(|id| MailMessageId::parse(&id).ok()),
			from: self
				.from
				.into_iter()
				.filter_map(OutlookRecipient::address)
				.collect(),
			to: self
				.to_recipients
				.into_iter()
				.flatten()
				.filter_map(OutlookRecipient::address)
				.collect(),
			subject: self.subject.unwrap_or_default(),
			preview: self
				.body_preview
				.filter(|preview| !preview.trim().is_empty()),
		}
		.xok()
	}
}

impl OutlookRecipient {
	/// `None` for one with no address.
	fn address(self) -> Option<MailAddress> {
		let OutlookAddress { name, address } = self.email_address;
		let address = address.filter(|address| !address.is_empty())?;
		MailAddress {
			name: name.filter(|name| {
				!name.is_empty() && !name.eq_ignore_ascii_case(&address)
			}),
			address,
		}
		.xsome()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// As the example of
	/// <https://learn.microsoft.com/en-us/graph/api/message-get> has them.
	#[beet::test]
	fn reads_a_message() {
		let mail =
			serde_json::from_value::<OutlookMessage>(serde_json::json!({
				"@odata.etag": "W/\"CQAA\"",
				"id": "AAMkAGI1", "conversationId": "AAQkAGI1",
				"parentFolderId": "AQMkAGI1",
				"receivedDateTime": "2018-09-12T21:38:20Z",
				"isRead": false, "flag": {"flagStatus": "complete"},
				"internetMessageId": "<a@contoso.example>",
				"subject": "Tea", "bodyPreview": "",
				"from": {"emailAddress": {
					"name": "ann@example.com", "address": "Ann@example.com",
				}},
				"toRecipients": [
					{"emailAddress": {"name": "Robin", "address": "r@example.com"}},
					{"emailAddress": {"name": "Undisclosed"}},
				],
			}))
			.unwrap()
			.summary()
			.unwrap();
		mail.state
			.received
			.format_iso8601_secs()
			.as_str()
			.xpect_eq("2018-09-12T21:38:20Z");
		// done with is no longer flagged
		mail.state.flagged.xpect_false();
		mail.message_id
			.unwrap()
			.as_str()
			.xpect_eq("a@contoso.example");
		mail.from
			.xpect_eq(vec![MailAddress::new("Ann@example.com")]);
		mail.to.len().xpect_eq(1);
		mail.preview.xpect_none();
	}
}
