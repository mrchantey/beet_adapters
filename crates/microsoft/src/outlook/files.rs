//! [`OutlookFiles`], the files of a mail too large to be written in one
//! request.
use super::mail::*;
use crate::graph::*;
use crate::prelude::*;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Puts files on a draft, each by a request of its own.
#[derive(Clone)]
pub(super) struct OutlookFiles {
	api: GraphApi,
	/// For the addresses Graph signs itself, handed no credential.
	uploads: ApiClient,
}

/// Where a file's bytes are put
/// ([uploadSession](https://learn.microsoft.com/en-us/graph/api/resources/uploadsession)).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutlookUpload {
	upload_url: SmolStr,
}

impl OutlookFiles {
	/// The size from which a file is uploaded in parts, and below which it may
	/// not be
	/// ([Attach large files](https://learn.microsoft.com/en-us/graph/outlook-large-attachments)).
	pub const LARGE: usize = 3 * 1024 * 1024;
	/// The largest file a mail may hold.
	pub const LARGEST: usize = 150 * 1024 * 1024;
	/// The bytes of one part, by the same page less than 4 MB.
	const PART: usize = 3 * 1024 * 1024;
	/// The domain of every address a file is put at, by the same page.
	const UPLOADS: &'static str = "https://outlook.office.com/";
	const LOOK: &'static str = "look in Drafts";

	pub fn new(api: GraphApi, mount: &ProductMount) -> Result<Self> {
		Self {
			api,
			uploads: mount
				.open_api(Url::parse(Self::UPLOADS)?, MicrosoftReader)?,
		}
		.xok()
	}

	/// The MIME of `mail`, and the files left out of it where with them it is
	/// more than one request takes.
	///
	/// # Errors
	/// Errors with [`MailError::TooLarge`] where it is so without them, or
	/// where one of them is past what a mail may hold.
	pub fn split(
		mut mail: OutgoingMail,
		token: &CallToken,
	) -> Result<(Bytes, Vec<MailAttachment>)> {
		let whole = mail.to_mime(token)?;
		if whole.len() <= OutlookMail::LARGEST {
			return (whole, Vec::new()).xok();
		}
		let files = core::mem::take(&mut mail.attachments);
		for file in &files {
			OutlookMail::check_size(Self::LARGEST, file.media.bytes().len())?;
		}
		let mime = mail.to_mime(token)?;
		OutlookMail::check_size(OutlookMail::LARGEST, mime.len())?;
		(mime, files).xok()
	}

	/// Put `files` on `draft`, which is taken away again where one cannot be,
	/// so that none is ever sent without its files.
	pub async fn attach(
		&self,
		draft: &str,
		files: Vec<MailAttachment>,
	) -> Result {
		for file in files {
			let Err(err) = self.attach_one(draft, file).await else {
				continue;
			};
			let path = GraphApi::me(["messages", draft]);
			let removed =
				self.api.ask("remove draft", Request::delete(path)).await;
			let kind = match GraphApi::found(removed) {
				Ok(_) => ApiFailureKind::Unavailable,
				Err(_) => ApiFailureKind::OutcomeUnknown,
			};
			return Err(match err.downcast_ref::<ApiError>() {
				// what the refusal says holds, the draft being gone
				Some(refusal)
					if kind != ApiFailureKind::OutcomeUnknown
						&& refusal.failure.kind
							!= ApiFailureKind::OutcomeUnknown =>
				{
					err
				}
				_ => {
					let end = match kind {
						ApiFailureKind::OutcomeUnknown => {
							"a draft without it may be left: look in Drafts"
						}
						_ => "the draft was removed again",
					};
					self.api.failure(
						"attach file",
						kind,
						format!("a file could not be attached, and {end}"),
					)
				}
			});
		}
		OK
	}

	async fn attach_one(&self, draft: &str, file: MailAttachment) -> Result {
		let bytes = file.media.bytes();
		let name = file.filename.unwrap_or_else(|| "attachment".into());
		let media_type = file.media.media_type().as_str();
		// 1. a small one whole
		// (https://learn.microsoft.com/en-us/graph/api/message-post-attachments)
		if bytes.len() < Self::LARGE {
			let path = GraphApi::me(["messages", draft, "attachments"]);
			let request =
				Request::post(path).with_json_body(&serde_json::json!({
					"@odata.type": "#microsoft.graph.fileAttachment",
					"name": name,
					"contentType": media_type,
					"contentBytes": BASE64_STANDARD.encode(bytes),
					"isInline": file.content_id.is_some(),
					"contentId": file.content_id,
				}))?;
			self.api
				.act::<GraphId>("attach file", request, Self::LOOK)
				.await?;
			return OK;
		}
		// 2. a large one in parts
		let path = GraphApi::me([
			"messages",
			draft,
			"attachments",
			"createUploadSession",
		]);
		let request =
			Request::post(path).with_json_body(&serde_json::json!({
				"AttachmentItem": {
					"attachmentType": "file",
					"name": name,
					"size": bytes.len(),
					"contentType": media_type,
					"isInline": file.content_id.is_some(),
					"contentId": file.content_id,
				},
			}))?;
		// one never put to use keeps nothing, so another may be asked for
		let upload = self
			.api
			.read::<OutlookUpload>("create upload session", request)
			.await?;
		let url = Url::parse_absolute(&upload.upload_url)?;
		for (index, part) in bytes.chunks(Self::PART).enumerate() {
			let start = index * Self::PART;
			let range = format!(
				"bytes {start}-{}/{}",
				start + part.len() - 1,
				bytes.len()
			);
			let request = Request::put(url.clone())
				.with_header_raw("Content-Type", "application/octet-stream")
				.with_header_raw("Content-Range", &range)
				.with_body(Bytes::copy_from_slice(part));
			self.uploads
				.send("upload file", request, Resend::Safe)
				.await?;
		}
		OK
	}
}
