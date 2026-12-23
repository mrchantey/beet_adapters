//! [`GmailApi`], the requests more than one part of the adapter makes.
use super::folder::*;
use super::search::*;
use super::types::*;
use crate::prelude::*;
use crate::upload::*;
use base64::Engine;
use base64::engine::DecodePaddingMode;
use base64::engine::GeneralPurpose;
use base64::engine::GeneralPurposeConfig;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One mailbox's own.
#[derive(Clone)]
pub(super) struct GmailApi {
	api: ApiClient,
}

impl GmailApi {
	/// How many requests may be waiting together, each mail listed being one.
	pub const AT_ONCE: usize = 10;
	/// The largest mail an upload takes, by the discovery document's `maxSize`
	/// for each `mediaUpload`.
	const LARGEST: usize = 36_700_160;

	pub fn new(api: ApiClient) -> Self {
		Self {
			api: api.with_pace(Pace {
				at_once: Self::AT_ONCE as u32,
				per_minute: 0,
				..Pace::UNLIMITED
			}),
		}
	}

	/// The path of a method, each of `segments` encoded as one.
	pub fn path<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments
			.into_iter()
			.fold(Url::coerce("gmail/v1/users/me"), Url::push)
	}

	/// What `request` reads.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<T>()
	}

	/// What `request` leaves, being a write that ends the same however often it
	/// is sent.
	pub async fn change<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api
			.send(action, request, GoogleReader::repeatable())
			.await?
			.json::<T>()
	}

	/// What `request` reads, `None` where it is not found.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.read(action, request).await {
			Ok(found) => Some(found).xok(),
			Err(err) if Self::is_missing(&err) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// Do what would happen twice were it sent again, `look` saying where it
	/// shows.
	pub async fn act<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		look: &'static str,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Once { look })
			.await?
			.json::<T>()
	}

	/// Whether the vendor has no such thing.
	pub fn is_missing(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
	}

	/// One page of the ids `search` finds, the newest first
	/// ([List messages](https://developers.google.com/workspace/gmail/api/guides/list-messages)).
	pub async fn list(
		&self,
		search: &GmailSearch,
		page: Option<&PageCursor>,
		most: usize,
	) -> Result<GmailMessagePage> {
		let mut request = Request::get(Self::path(["messages"]))
			.with_param("maxResults", &most.to_string());
		for label in &search.labels {
			request = request.with_param("labelIds", label);
		}
		if !search.query.is_empty() {
			request = request.with_param("q", &search.query.join(" "));
		}
		if search.bins {
			request = request.with_param("includeSpamTrash", "true");
		}
		if let Some(page) = page {
			request = request.with_param("pageToken", page.as_str());
		}
		self.read("list mail", request).await
	}

	/// Each mail of `ids` that is still there, in their order.
	pub async fn summaries(
		&self,
		ids: Vec<SmolStr>,
	) -> Result<Vec<MailSummary>> {
		let reads = ids.into_iter().map(|id| async move {
			let request = Self::with_headers(Request::get(Self::path([
				"messages",
				id.as_str(),
			])));
			self.find::<GmailMessage>("get mail", request)
				.await?
				.map(GmailMessage::summary)
				.transpose()
		});
		async_ext::try_join_all_bounded(Self::AT_ONCE, reads)
			.await?
			.into_iter()
			.flatten()
			.collect::<Vec<_>>()
			.xok()
	}

	/// Ask for a mail's state and the headers of a [`MailSummary`], and none of
	/// its body.
	pub fn with_headers(request: Request) -> Request {
		["From", "To", "Subject", "Message-ID"].into_iter().fold(
			request.with_param("format", "metadata"),
			|request, header| request.with_param("metadataHeaders", header),
		)
	}

	/// An upload of `mime` to the method at `path`, which has it join `thread`.
	///
	/// # Errors
	/// Errors with [`MailError::TooLarge`] past what Gmail takes.
	pub fn upload<T: Serialize>(
		path: &str,
		about: &T,
		mime: &Bytes,
	) -> Result<Request> {
		if mime.len() > Self::LARGEST {
			return Err(MailError::TooLarge {
				limit: Self::LARGEST,
				found: mime.len(),
			}
			.into());
		}
		GoogleUpload::whole(
			HttpMethod::Post,
			Url::coerce(format!("upload/gmail/v1/users/me/{path}")),
			about,
			"message/rfc822",
			mime,
		)
	}
}

impl GmailMessage {
	/// Base64url, padded or not.
	const BASE64: GeneralPurpose = GeneralPurpose::new(
		&base64::alphabet::URL_SAFE,
		GeneralPurposeConfig::new()
			.with_decode_padding_mode(DecodePaddingMode::Indifferent),
	);

	pub fn state(&self) -> Result<MailState> {
		let labels = self.label_ids.as_deref().unwrap_or_default();
		let has = |label| labels.iter().any(|known| known == label);
		let received = self
			.internal_date
			.as_ref()
			.and_then(|millis| millis.parse::<i64>().ok())
			.ok_or_else(|| {
				bevyhow!("Gmail says no time for the mail `{}`", self.id)
			})?;
		MailState {
			id: MailId::parse(&self.id)?,
			thread: self
				.thread_id
				.as_deref()
				.map(MailThreadId::parse)
				.transpose()?,
			folders: GmailFolder::ids(labels)?,
			received: Timestamp::from_millis(received),
			read: !has(GmailFolder::UNREAD),
			flagged: has(GmailFolder::STARRED),
		}
		.xok()
	}

	/// Of the format `metadata`.
	pub fn summary(self) -> Result<MailSummary> {
		let state = self.state()?;
		let headers = self.payload.map(|payload| payload.headers);
		let headers = headers.unwrap_or_default();
		MailSummary::from_headers(
			state,
			headers
				.iter()
				.map(|header| (header.name.as_str(), header.value.as_str())),
			self.snippet
				.as_deref()
				.filter(|snippet| !snippet.is_empty())
				.map(Self::unescape),
		)
		.xok()
	}

	/// Of the format `raw`.
	pub fn mime(self) -> Result<MimeMail> {
		let state = self.state()?;
		let mime = self
			.raw
			.and_then(|raw| Self::BASE64.decode(raw).ok())
			.ok_or_else(|| {
				bevyhow!("Gmail gives no MIME for the mail `{}`", self.id)
			})?;
		MimeMail {
			state,
			mime: mime.into(),
		}
		.xok()
	}

	/// A snippet's text, which Gmail writes for a page to show.
	fn unescape(snippet: &str) -> String {
		[
			("&lt;", "<"),
			("&gt;", ">"),
			("&quot;", "\""),
			("&#39;", "'"),
			// last, so that no other is made of it
			("&amp;", "&"),
		]
		.into_iter()
		.fold(snippet.to_string(), |text, (escaped, char)| {
			text.replace(escaped, char)
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn message(raw: Option<&str>) -> GmailMessage {
		serde_json::from_value(serde_json::json!({
			"id": "18c0", "internalDate": "1800000000500", "raw": raw,
			"labelIds": ["INBOX", "STARRED"],
			"snippet": "Tea &amp;lt; coffee &#39;today&#39;",
		}))
		.unwrap()
	}

	#[beet::test]
	fn reads_a_message() {
		let state = message(None).state().unwrap();
		state
			.received
			.xpect_eq(Timestamp::from_millis(1_800_000_000_500));
		state.read.xpect_true();
		state.flagged.xpect_true();
		message(None)
			.summary()
			.unwrap()
			.preview
			.unwrap()
			.as_str()
			.xpect_eq("Tea &lt; coffee 'today'");
		// `subject?` and what Gmail pads or does not
		for raw in ["c3ViamVjdD8_Pw==", "c3ViamVjdD8_Pw"] {
			message(Some(raw))
				.mime()
				.unwrap()
				.mime
				.xpect_eq(Bytes::from_static(b"subject???"));
		}
		message(Some("*")).mime().unwrap_err();
	}

	/// An id is one segment, whatever it holds.
	#[beet::test]
	fn an_id_stays_in_its_place() {
		GmailApi::path(["messages", "1?format", "modify"])
			.to_string()
			.as_str()
			.xpect_eq("gmail/v1/users/me/messages/1%3Fformat/modify");
	}

	#[beet::test]
	fn refuses_a_mail_too_large() {
		let mime = Bytes::from(vec![b'a'; GmailApi::LARGEST + 1]);
		GmailApi::upload("messages/send", &(), &mime)
			.map(drop)
			.unwrap_err()
			.downcast_ref::<MailError>()
			.unwrap()
			.xpect_eq(MailError::TooLarge {
				limit: GmailApi::LARGEST,
				found: GmailApi::LARGEST + 1,
			});
	}
}
