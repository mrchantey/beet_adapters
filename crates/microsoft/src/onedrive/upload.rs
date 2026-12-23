//! [`DriveUploads`], how a file's bytes are put in a drive.
use super::link::*;
use super::types::*;
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Puts bytes at a path of the drive, whole or in parts.
#[derive(Clone)]
pub(super) struct DriveUploads {
	link: DriveLink,
	/// For the addresses Graph signs itself, handed no credential.
	open: ApiClient,
}

/// Where a file's bytes are put
/// ([uploadSession](https://learn.microsoft.com/en-us/graph/api/resources/uploadsession)).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveUpload {
	upload_url: SmolStr,
}

/// What a file is put over.
pub(super) enum DriveOver {
	/// Nothing: refused where there is a file of its name.
	Nothing,
	/// The file of this id, whatever it holds.
	File,
	/// The file of this id while it is at this version.
	Version(FileId, FileVersion),
}

impl DriveUploads {
	/// The most one request takes
	/// ([Upload small files](https://learn.microsoft.com/en-us/graph/api/driveitem-put-content)).
	const LARGEST: usize = 250_000_000;
	/// The size past which a file is better uploaded in parts, and the size of
	/// each, a multiple of 320 KiB
	/// ([Best practices](https://learn.microsoft.com/en-us/graph/api/driveitem-createuploadsession#best-practices)).
	pub const PART: usize = 32 * 320 * 1024;
	/// Said in a url, as the
	/// [notes](https://learn.microsoft.com/en-us/graph/api/resources/driveitem#instance-attributes)
	/// have it.
	pub const CONFLICT: &'static str = "@microsoft.graph.conflictBehavior";
	pub const LOOK: &'static str = "look in the folder it was put in";

	pub fn new(link: DriveLink, mount: &ProductMount) -> Result<Self> {
		// each upload is at a host of its own, ie `sn3302.up.1drv.com`
		let open = mount
			.open_api(Url::parse("https://up.1drv.com/")?, MicrosoftReader)?
			.with_shaper(Arc::new(|mut shaped: ApiRequest| {
				Box::pin(async move {
					let url = shaped.request.url();
					let host = url
						.authority()
						.filter(|_| url.scheme().is_secure())
						.ok_or_else(|| {
							bevyhow!("an upload is at no secure address")
						})?;
					shaped.base = Url::parse(format!("https://{host}"))?;
					shaped.xok()
				})
			}));
		Self { link, open }.xok()
	}

	/// Put `body` at `path`, once.
	///
	/// A version is kept as one step for as large a file as one request takes.
	/// For one larger it is checked again before the last of its parts.
	pub async fn put(
		&self,
		path: Url,
		body: &MediaBytes,
		over: &DriveOver,
	) -> Result<DriveItem> {
		let largest = match over {
			DriveOver::Version(..) => Self::LARGEST,
			_ => Self::PART,
		};
		match body.len() <= largest {
			true => self.whole(path, body, over).await,
			false => self.parts(path, body, over).await,
		}
	}

	async fn whole(
		&self,
		path: Url,
		body: &MediaBytes,
		over: &DriveOver,
	) -> Result<DriveItem> {
		let request = Request::put(path.push("content"))
			.with_param(Self::CONFLICT, over.conflict())
			.with_content_type(body.media_type().clone())
			.with_body(body.bytes().clone());
		self.link
			.api
			.act("upload file", over.guarded(request), Self::LOOK)
			.await
	}

	/// ([Upload large files with an upload session](https://learn.microsoft.com/en-us/graph/api/driveitem-createuploadsession)).
	async fn parts(
		&self,
		path: Url,
		body: &MediaBytes,
		over: &DriveOver,
	) -> Result<DriveItem> {
		// 1. one never put to use keeps nothing, so another may be asked for
		let mut about = json!({});
		about[Self::CONFLICT] = over.conflict().into();
		let request = Request::post(path.push("createUploadSession"))
			.with_json_body(&json!({ "item": about }))?;
		let upload = self
			.link
			.api
			.read::<DriveUpload>("create upload session", over.guarded(request))
			.await?;
		let url = Url::parse_absolute(&upload.upload_url)?;
		// 2. each part in order, the last making the file
		let length = body.len();
		for start in (0..length).step_by(Self::PART) {
			let end = (start + Self::PART).min(length);
			let is_last = end == length;
			if let (true, DriveOver::Version(id, version)) = (is_last, over)
				&& self.link.get(id).await?.version()?.as_ref() != Some(version)
			{
				return Err(
					FileDriveError::VersionMoved { id: id.clone() }.into()
				);
			}
			let request = Request::put(url.clone())
				.with_header_raw(
					"Content-Range",
					&format!("bytes {start}-{}/{length}", end - 1),
				)
				.with_body(body.bytes().slice(start..end));
			let resend = match is_last {
				true => Resend::Once { look: Self::LOOK },
				false => Resend::Safe,
			};
			let sent = self.open.send("upload file", request, resend).await;
			match sent {
				Ok(answer) if is_last => return answer.json(),
				Ok(_) => {}
				Err(err) => {
					match GraphApi::refusal(&err).map(|err| err.status) {
						// a part it has already, its first answer lost
						Some(416) if !is_last => {}
						Some(404) => bevybail!(
							"the upload lapsed before it was done: put the \
							 file again"
						),
						_ => return Err(err),
					}
				}
			}
		}
		bevybail!("a file uploaded in parts is never empty")
	}
}

impl DriveOver {
	fn conflict(&self) -> &'static str {
		match self {
			Self::Nothing => "fail",
			Self::File | Self::Version(..) => "replace",
		}
	}

	/// `request`, refused with a `412` where the version is no longer this one.
	pub fn guarded(&self, request: Request) -> Request {
		match self {
			Self::Version(_, version) => {
				request.with_header_raw("If-Match", &DriveItem::tag(version))
			}
			_ => request,
		}
	}
}
